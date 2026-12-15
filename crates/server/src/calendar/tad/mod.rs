//! Independent current counters and selected drives, read in one snapshot.
mod dto;

use self::dto::TadView;
use super::{Request, State, dto::CalendarQuery, journal, postgres::read_history};
use crate::{
    battery::{
        handler::problem,
        postgres::{READ_TRANSACTION, commit, read_events, read_header, read_tiles, statement},
        source::SourceError,
    },
    consumption::postgres::read_gears,
    problem::{Problem, ProblemCode},
};
use axum::{
    Json,
    extract::{Query, State as Extract, rejection::QueryRejection},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx;
use sqlx::{Connection, PgConnection};
use telemetry_web_domain::{
    battery::{
        ContractViolation, Gap, Limited, RawValue, Status, VehicleCount, Window, derive_gaps,
        status,
    },
    calendar::{MAX_HISTORY, Period},
    consumption::lookback_start,
    snapshot::summary::HISTORY_RANGE,
    tad::{self, Counters, Drive, Span},
};

#[derive(Debug)]
pub struct Rows {
    pub generated_at: Timestamp,
    pub status: Option<Status>,
    pub latest: Option<Counters>,
    pub drives: Limited<Drive>,
    pub gaps: Limited<Gap>,
}

impl Rows {
    pub(crate) fn empty(period: &Period, vehicles: VehicleCount) -> Result<Self, SourceError> {
        if vehicles == VehicleCount::Many {
            return Err(SourceError::Contract(ContractViolation::SecondVehicle));
        }
        Ok(Self {
            generated_at: period.now,
            status: None,
            latest: None,
            drives: Limited::default(),
            gaps: Limited::default(),
        })
    }
}

/// Keep loss evidence for the entire selection, including both boundaries
/// of a drive crossing midnight. The odometer alone uses a lookback.
pub(crate) fn bounds(period: &Period, spans: &[Span]) -> (Timestamp, Timestamp) {
    let from = spans
        .first()
        .map_or(period.from, |s| s.start.min(period.from));
    let to = spans.last().map_or(period.to, |s| {
        (s.end + SignedDuration::from_micros(1))
            .max(period.to)
            .min(period.now)
    });
    (from, to)
}

async fn latest(
    conn: &mut PgConnection,
    id: i16,
    now: Timestamp,
) -> Result<Option<Counters>, SourceError> {
    // Limit the sparse assisted stream before looking up its exact peers.
    // The primary key is (vehicle_id, field, created_at).
    let pairs = sqlx::query!(
        r#"
        SELECT a.created_at AS "at!: jiff_sqlx::Timestamp",
               a.value_type AS "assisted_type!", a.int_value AS assisted_int,
               a.float_value AS assisted_float, left(a.text_value, 33) AS assisted_text,
               t.value_type AS "total_type!", t.int_value AS total_int,
               t.float_value AS total_float, left(t.text_value, 33) AS total_text
        FROM (
            SELECT created_at, value_type, int_value, float_value, text_value
            FROM vehicle_signal
            WHERE vehicle_id = $1 AND field = $2 AND created_at < $4
            ORDER BY created_at DESC LIMIT $5
        ) a
        JOIN vehicle_signal t ON t.vehicle_id = $1 AND t.field = $3 AND t.created_at = a.created_at
        ORDER BY a.created_at DESC
        "#,
        id,
        tad::ASSISTED,
        tad::TOTAL,
        now.to_sqlx() as _,
        i64::try_from(MAX_HISTORY).map_err(|_| SourceError::Internal("history_limit"))?,
    )
    .fetch_all(conn)
    .await
    .map_err(|error| statement(&error))?;
    Ok(pairs.iter().find_map(|p| {
        tad::counters(
            p.at.to_jiff(),
            &RawValue {
                value_type: p.assisted_type,
                int_value: p.assisted_int,
                float_value: p.assisted_float,
                text_value: p.assisted_text.as_deref(),
                bool_value: None,
            },
            &RawValue {
                value_type: p.total_type,
                int_value: p.total_int,
                float_value: p.total_float,
                text_value: p.total_text.as_deref(),
                bool_value: None,
            },
        )
    }))
}

/// Read the newest counter pair and complete drives in the calendar selection.
///
/// # Errors
///
/// Returns a classified database or stored data failure.
pub async fn read(conn: &mut PgConnection, period: &Period) -> Result<Rows, SourceError> {
    let mut tx = conn
        .begin_with(READ_TRANSACTION)
        .await
        .map_err(|e| statement(&e))?;
    let (vehicles, connectivity) = read_header(&mut tx, period.now).await?;
    let VehicleCount::One(id) = vehicles else {
        commit(tx).await?;
        return Rows::empty(period, vehicles);
    };
    let window =
        Window::ending_at(HISTORY_RANGE, period.now).map_err(|_| SourceError::InvalidRequest)?;
    let (tiles, _) = read_tiles(&mut tx, id, window).await?;
    let latest = latest(&mut tx, id, period.now).await?;
    let (from, to) = journal::context(period);
    let gears = read_gears(&mut tx, id, from, to).await?;
    let spans = tad::completed(period, &gears);
    let (start, stop) = bounds(period, &spans);
    let events = read_events(&mut tx, start, stop).await?;
    let gaps = derive_gaps(&events.losses).map_err(SourceError::Contract)?;
    let mut drives = if spans.is_empty() {
        Limited::default()
    } else {
        read_history(
            &mut tx,
            id,
            &tad::FIELDS,
            lookback_start(start),
            stop,
            |rows| tad::drives(&spans, rows, &gaps),
        )
        .await?
    };
    commit(tx).await?;
    drives.truncated |= gears.truncated || gaps.truncated;
    Ok(Rows {
        generated_at: period.now,
        status: status(&window, &tiles, connectivity),
        latest,
        drives,
        gaps,
    })
}

/// Current Tesla Assisted Driving counters and completed drives in the
/// selected Helsinki days. Requires a browser session.
#[utoipa::path(
    get, path = "/tad", operation_id = "getTad", tag = "calendar", params(CalendarQuery),
    responses(
        (status = 200, description = "Latest synchronized counters and per-drive evidence.", body = TadView),
        (status = 400, description = "Invalid calendar selection.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Stored data or internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Database unavailable, busy, or timed out.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn get_tad(
    Extract(state): Extract<State>,
    headers: HeaderMap,
    query: Result<Query<CalendarQuery>, QueryRejection>,
) -> Response {
    let Query(query) = match query {
        Ok(query) => query,
        Err(rejection) => return Problem::from(rejection).into_response(),
    };
    let Some(request) = Request::parse(&query.end, query.days as u8, &headers) else {
        return Problem::new(ProblemCode::InvalidRequest).into_response();
    };
    match state
        .source
        .tad(&request)
        .await
        .and_then(|rows| dto::view(&rows).map_err(|_| SourceError::Internal("tad_mapping")))
    {
        Ok(view) => Json(view).into_response(),
        Err(error) => {
            if error != SourceError::InvalidRequest {
                tracing::warn!(error = %error, "tad_read_failed");
            }
            problem(error).into_response()
        }
    }
}
