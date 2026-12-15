//! The session-only companion to the agent's rolling battery report.
use axum::{
    Json,
    extract::{Query, State, rejection::QueryRejection},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx;
use serde::Serialize;
use sqlx::PgConnection;
use telemetry_web_domain::{
    battery::{
        Field, Limited, RawValue, RowTimes, SeriesSnapshot, SignalRow, Snapshot, Unit, derive_gaps,
        derive_with_modules, series_with_unit,
    },
    charge::gear_from,
    consumption::MAX_DRIVE_SAMPLES,
    journal::parking::{self, Stay},
    snapshot::summary::HISTORY_RANGE,
};
use utoipa::ToSchema;

use super::{
    dto::{BatteryQuery, BatteryView, Series},
    handler::{problem, scenario},
    map::{self, MapError, instant},
    postgres::statement,
    source::{SourceError, SourceRequest},
};
use crate::{
    calendar::dto::EventReading, consumption::postgres::read_gears, problem::Problem,
    snapshot::postgres::read_charges, wire::Instant,
};

// Field numbers in Tesla's vehicle_data.proto. The two thermistors are
// independent observations, never a pair or a brick voltage spread.
pub(super) const MODULE_MIN: i32 = 31;
pub(super) const MODULE_MAX: i32 = 29;

#[derive(Debug, Default)]
pub struct ExtraSeries {
    pub energy: SeriesSnapshot,
    pub cold: SeriesSnapshot,
    pub hot: SeriesSnapshot,
    pub module_rows: Vec<RowTimes>,
}

#[derive(Debug)]
pub struct Rows {
    pub report: Snapshot,
    pub extra: ExtraSeries,
    pub parking: Limited<Stay>,
}

/// Like the journal, read earlier state transitions to resolve a session
/// that crosses the start. Only whole stays inside the report qualify.
pub(super) fn context_start(report: &Snapshot) -> Timestamp {
    report.window.from() - SignedDuration::from_hours(HISTORY_RANGE.hours())
}

pub(super) async fn read_parking(
    conn: &mut PgConnection,
    id: i16,
    report: &Snapshot,
) -> Result<Limited<Stay>, SourceError> {
    let from = context_start(report);
    let to = report.window.to();
    let charges = read_charges(conn, id, from, to).await?;
    let gears = read_gears(conn, id, gear_from(charges.before, from), to).await?;
    let gaps = derive_gaps(&report.events.losses).map_err(SourceError::Contract)?;
    let periods = parking::spans(report.window, &gears, &charges, &gaps);
    if periods.items.is_empty() {
        return Ok(Limited {
            items: Vec::new(),
            truncated: periods.truncated,
        });
    }
    let starts: Vec<_> = periods
        .items
        .iter()
        .map(|(start, _)| start.to_sqlx())
        .collect();
    let ends: Vec<_> = periods.items.iter().map(|(_, end)| end.to_sqlx()).collect();
    let rows = sqlx::query!(
        r#"
        SELECT s.field AS "field!", s.created_at AS "at!: jiff_sqlx::Timestamp",
               s.received_at AS "receipt!: jiff_sqlx::Timestamp",
               s.value_type AS "value_type!", s.int_value, s.float_value,
               left(s.text_value, 33) AS "text_value", s.bool_value
        FROM unnest($2::timestamptz[], $3::timestamptz[]) AS p (start_at, end_at)
        JOIN vehicle_signal AS s
          ON s.vehicle_id = $1 AND s.field = ANY ($4::integer[])
         AND s.created_at >= p.start_at AND s.created_at <= p.end_at
        ORDER BY s.created_at DESC, s.field
        LIMIT $5
        "#,
        id,
        starts as _,
        ends as _,
        &parking::FIELDS,
        i64::try_from(MAX_DRIVE_SAMPLES + 1).map_err(|_| SourceError::Internal("parking_limit"))?,
    )
    .fetch_all(conn)
    .await
    .map_err(|e| statement(&e))?;
    let values = rows
        .iter()
        .map(|r| {
            (
                r.field,
                SignalRow {
                    times: RowTimes {
                        created_at: r.at.to_jiff(),
                        received_at: r.receipt.to_jiff(),
                    },
                    value: RawValue {
                        value_type: r.value_type,
                        int_value: r.int_value,
                        float_value: r.float_value,
                        text_value: r.text_value.as_deref(),
                        bool_value: r.bool_value,
                    },
                },
            )
        })
        .collect();
    parking::observe(periods, values).map_err(SourceError::Contract)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BatteryHistory {
    /// The rolling report. Freshness also includes the two module fields.
    pub report: BatteryView,
    pub energy_remaining: Series,
    /// Module thermistor observations. Celsius is assumed.
    pub module_min: Series,
    pub module_max: Series,
    /// Usable readings in this range, excluding any earlier baseline.
    pub capacity_samples: u32,
    #[schema(required = true)]
    pub first_capacity_at: Option<Instant>,
    /// Complete, loss-free stays in this range, newest first.
    pub parking: Vec<ParkingObservation>,
    pub parking_truncated: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ParkingObservation {
    pub start: Instant,
    pub end: Instant,
    /// First and last distinct usable charge observations, percent.
    #[schema(required = true)]
    pub first: Option<EventReading>,
    #[schema(required = true)]
    pub last: Option<EventReading>,
    pub samples: u32,
    /// Last minus first, in percentage points.
    #[schema(required = true)]
    pub change_points: Option<f64>,
    /// Independent outside temperature observations. Celsius is assumed.
    #[schema(required = true)]
    pub outside_first: Option<EventReading>,
    #[schema(required = true)]
    pub outside_last: Option<EventReading>,
    /// First active reports during the stay. Null does not mean off.
    #[schema(required = true)]
    pub heater_at: Option<Instant>,
    #[schema(required = true)]
    pub climate_at: Option<Instant>,
    #[schema(required = true)]
    pub sentry_at: Option<Instant>,
}

fn observation(stay: &Stay) -> Result<ParkingObservation, MapError> {
    let point = |s: telemetry_web_domain::battery::Sample| -> Result<_, MapError> {
        Ok(EventReading {
            at: instant(s.at)?,
            value: s.value,
        })
    };
    let change_points = stay.soc.change();
    if change_points.is_some_and(|n| !n.is_finite()) {
        return Err(MapError);
    }
    Ok(ParkingObservation {
        start: instant(stay.start)?,
        end: instant(stay.end)?,
        first: stay.soc.start.map(point).transpose()?,
        last: stay.soc.end.map(point).transpose()?,
        samples: stay.count,
        change_points,
        outside_first: stay.outside.start.map(point).transpose()?,
        outside_last: stay.outside.end.map(point).transpose()?,
        heater_at: stay.heater_at.map(instant).transpose()?,
        climate_at: stay.climate_at.map(instant).transpose()?,
        sentry_at: stay.sentry_at.map(instant).transpose()?,
    })
}

fn view(rows: &Rows) -> Result<BatteryHistory, SourceError> {
    let report = derive_with_modules(&rows.report, &rows.extra.module_rows)
        .map_err(SourceError::Contract)?;
    let gaps = match &report {
        telemetry_web_domain::battery::View::Available(v) => v.gaps.items.as_slice(),
        telemetry_web_domain::battery::View::NoDataYet { .. } => &[],
    };
    let series =
        |unit: Unit, data: &SeriesSnapshot| map::series(&series_with_unit(unit, data, gaps));
    let capacity = &rows.report.series.nominal_full_pack_energy;
    let capacity_samples = capacity.sample_count().map_err(SourceError::Contract)?;
    let build = || -> Result<_, MapError> {
        Ok(BatteryHistory {
            report: map::view(&report)?,
            energy_remaining: series(Field::EnergyRemaining.unit(), &rows.extra.energy)?,
            module_min: series(Unit::ASSUMED_CELSIUS, &rows.extra.cold)?,
            module_max: series(Unit::ASSUMED_CELSIUS, &rows.extra.hot)?,
            capacity_samples,
            first_capacity_at: capacity.first_in_range.map(|s| instant(s.at)).transpose()?,
            parking: rows
                .parking
                .items
                .iter()
                .map(observation)
                .collect::<Result<_, _>>()?,
            parking_truncated: rows.parking.truncated,
        })
    };
    build().map_err(|_| SourceError::Internal("battery_history_mapping"))
}

/// Rolling battery history. Requires a browser session.
#[utoipa::path(
    get, path = "/battery/history", operation_id = "getBatteryHistory", tag = "battery", params(BatteryQuery),
    responses(
        (status = 200, description = "Battery observations and complete parked periods.", body = BatteryHistory),
        (status = 400, description = "Invalid range.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "Request body too large.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Stored data violation or internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Unavailable, busy or timed out.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub async fn get_history(
    State(state): State<super::State>,
    headers: HeaderMap,
    query: Result<Query<BatteryQuery>, QueryRejection>,
) -> Response {
    let Query(query) = match query {
        Ok(q) => q,
        Err(e) => return Problem::from(e).into_response(),
    };
    let request = SourceRequest {
        key: map::domain_key(query.range),
        scenario: scenario(&headers),
    };
    match state
        .source()
        .history(&request)
        .await
        .and_then(|rows| view(&rows))
    {
        Ok(body) => Json(body).into_response(),
        Err(error) => {
            tracing::warn!(error = %error, "battery_history_read_failed");
            problem(error).into_response()
        }
    }
}
