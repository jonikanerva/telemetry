//! Rebuild the journal as it stood at the selected day end. A calendar
//! journal may use later context and cannot answer this question.

mod dto;

use axum::Json;
use axum::extract::{Query, State as Extract, rejection::QueryRejection};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use jiff::{SignedDuration, Timestamp};
use sqlx::{Connection, PgConnection};
use telemetry_web_domain::battery::{
    ContractViolation, EventSnapshot, Gap, Limited, Status, VehicleCount, Window, derive_gaps,
    status,
};
use telemetry_web_domain::calendar::Period;
use telemetry_web_domain::charge::gear_from;
use telemetry_web_domain::consumption::{
    MAX_DRIVE_SAMPLES, SampleInput, Samples, ValueField, lookback_start,
};
use telemetry_web_domain::journal::{Timeline, since_charge::Report};
use telemetry_web_domain::snapshot::summary::HISTORY_RANGE;
use tracing::warn;

use self::dto::{SinceChargeQuery, SinceChargeView};
use super::{Request, State};
use crate::battery::handler::problem;
use crate::battery::postgres::{
    READ_TRANSACTION, commit, read_events, read_header, read_tiles, statement,
};
use crate::battery::source::SourceError;
use crate::consumption::postgres::{read_gears, read_samples};
use crate::problem::{Problem, ProblemCode};
use crate::snapshot::postgres::read_charges;

#[derive(Debug)]
pub struct Rows {
    pub generated_at: Timestamp,
    pub to: Timestamp,
    pub status: Option<Status>,
    pub report: Report,
    pub gaps: Limited<Gap>,
}

impl Rows {
    pub(crate) fn empty(period: &Period, vehicles: VehicleCount) -> Result<Self, SourceError> {
        if vehicles == VehicleCount::Many {
            return Err(SourceError::Contract(ContractViolation::SecondVehicle));
        }
        Ok(Self {
            generated_at: period.now,
            to: period.to,
            status: None,
            report: Report::default(),
            gaps: Limited::default(),
        })
    }

    pub(crate) fn derive(
        period: &Period,
        status: Option<Status>,
        mut timeline: Timeline,
        values: &SampleInput,
        events: &EventSnapshot,
    ) -> Result<Self, SourceError> {
        if let Some(cut) = values.cut_at {
            timeline.limit_values(cut);
        }
        let gaps = derive_gaps(&events.losses).map_err(SourceError::Contract)?;
        let report = timeline.since_charge(&Samples::new(&values.samples), &gaps);
        Ok(Self {
            generated_at: period.now,
            to: period.to,
            status,
            report,
            gaps,
        })
    }
}

pub(crate) fn window(period: &Period) -> Result<Window, SourceError> {
    Window::ending_at(HISTORY_RANGE, period.to).map_err(|_| SourceError::InvalidRequest)
}

/// Read only state and value rows before the exclusive end, in one snapshot.
///
/// # Errors
///
/// Returns the classified database error or a stored data violation.
pub async fn read_since_charge(
    conn: &mut PgConnection,
    period: &Period,
) -> Result<Rows, SourceError> {
    let window = window(period)?;
    let (from, to) = (window.from(), window.to());
    let mut tx = conn
        .begin_with(READ_TRANSACTION)
        .await
        .map_err(|error| statement(&error))?;
    let (vehicles, connectivity) = read_header(&mut tx, to).await?;
    let VehicleCount::One(vehicle_id) = vehicles else {
        commit(tx).await?;
        return Rows::empty(period, vehicles);
    };
    let status = if to == period.now {
        let (tiles, _) = read_tiles(&mut tx, vehicle_id, window).await?;
        status(&window, &tiles, connectivity)
    } else {
        None
    };
    let charges = read_charges(&mut tx, vehicle_id, from, to).await?;
    let gears = read_gears(&mut tx, vehicle_id, gear_from(charges.before, from), to).await?;
    let timeline = Timeline::new(&gears, &charges, from, to, to);
    let charge = timeline.last_charge();
    let events = read_events(&mut tx, charge.map_or(from, |s| s.start), to).await?;
    let values = if let Some(session) = charge {
        // read_samples includes its upper bound. PostgreSQL stores microseconds.
        read_samples(
            &mut tx,
            vehicle_id,
            &[(
                lookback_start(session.start),
                to - SignedDuration::from_micros(1),
            )],
            &[ValueField::EnergyRemaining, ValueField::Odometer],
            MAX_DRIVE_SAMPLES,
        )
        .await?
    } else {
        SampleInput::default()
    };
    commit(tx).await?;
    Rows::derive(period, status, timeline, &values, &events)
}

/// Battery changes since the latest charging session at the selected
/// Helsinki day end (at most now). Requires a browser session.
#[utoipa::path(
    get,
    path = "/since-charge",
    operation_id = "getSinceCharge",
    tag = "calendar",
    params(SinceChargeQuery),
    responses(
        (status = 200, description = "Signed battery changes and their supporting observations.", body = SinceChargeView),
        (status = 400, description = "Invalid query, future date, or multiple session cookies.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "The request body is larger than the limit.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Stored data breaks an assumption or an unexpected failure occurred.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The database is unavailable, the server is busy, or the request timed out.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub async fn get_since_charge(
    Extract(state): Extract<State>,
    headers: HeaderMap,
    query: Result<Query<SinceChargeQuery>, QueryRejection>,
) -> Response {
    let Query(query) = match query {
        Ok(query) => query,
        Err(rejection) => return Problem::from(rejection).into_response(),
    };
    let Some(request) = Request::parse(&query.end, 1, &headers) else {
        return Problem::new(ProblemCode::InvalidRequest).into_response();
    };
    match state.source.since_charge(&request).await.and_then(|rows| {
        dto::view(&rows).map_err(|_| SourceError::Internal("since_charge_mapping"))
    }) {
        Ok(view) => Json(view).into_response(),
        Err(error) => {
            if error != SourceError::InvalidRequest {
                warn!(error = %error, "since_charge_failed");
            }
            problem(error).into_response()
        }
    }
}
