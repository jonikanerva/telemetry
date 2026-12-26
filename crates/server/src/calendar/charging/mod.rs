//! Bounded, session-only charging history. The optional pair of journal
//! starts selects a DC comparison within the same database snapshot.
mod dto;

use super::{Request, State, journal, postgres::read_history, since_charge};
use crate::battery::{
    handler::problem,
    postgres::{READ_TRANSACTION, commit, read_events, read_header, read_tiles, statement},
    source::SourceError,
};
use crate::{
    consumption::postgres::read_gears,
    problem::{Problem, ProblemCode},
    snapshot::postgres::read_charges,
};
use axum::{
    Json,
    extract::{Query, State as Extract, rejection::QueryRejection},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use dto::{ChargesQuery, ChargesView};
use jiff::{SignedDuration, Timestamp};
use sqlx::{Connection, PgConnection};
use telemetry_web_domain::{
    battery::{ContractViolation, Gap, Limited, Status, VehicleCount, derive_gaps, status},
    calendar::Period,
    charge::gear_from,
    journal::{
        Timeline,
        charging::{FIELDS, HOME, History, prior_home},
    },
};

#[derive(Debug)]
pub struct Rows {
    pub generated_at: Timestamp,
    pub status: Option<Status>,
    pub history: History,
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
            history: History::default(),
            gaps: Limited::default(),
        })
    }
}

// Include losses anywhere in the selection and through both endpoints of
// an overlapping session. No sample at or beyond the observation cut.
pub(crate) fn bounds(
    period: &Period,
    timeline: &Timeline,
    home: Option<Timestamp>,
) -> (Timestamp, Timestamp) {
    let (a, b) = window(timeline, period).unwrap_or((period.from, period.to));
    (home.unwrap_or(a).min(a).min(period.from), b.max(period.to))
}

// Both reads have an exclusive upper bound. Include the last instant.
fn window(timeline: &Timeline, period: &Period) -> Option<(Timestamp, Timestamp)> {
    let (from, end) = timeline.charge_window()?;
    let to = end
        .checked_add(SignedDuration::from_micros(1))
        .unwrap_or(period.now)
        .min(period.now);
    Some((from, to))
}

/// Read the journal state, losses, and measurements in one transaction.
///
/// # Errors
///
/// Returns a classified database or stored data failure.
pub async fn read(conn: &mut PgConnection, period: &Period) -> Result<Rows, SourceError> {
    let mut tx = conn
        .begin_with(READ_TRANSACTION)
        .await
        .map_err(|e| statement(&e))?;
    let rows = read_in(&mut tx, period).await?;
    commit(tx).await?;
    Ok(rows)
}

pub(super) async fn read_in(conn: &mut PgConnection, period: &Period) -> Result<Rows, SourceError> {
    let (vehicles, connectivity) = read_header(conn, period.now).await?;
    let VehicleCount::One(id) = vehicles else {
        return Rows::empty(period, vehicles);
    };
    let current = if period.to == period.now {
        let window = since_charge::window(period)?;
        let (tiles, _) = read_tiles(conn, id, window).await?;
        status(&window, &tiles, connectivity)
    } else {
        None
    };
    let (from, to) = journal::context(period);
    let states = read_charges(conn, id, from, to).await?;
    let gears = read_gears(conn, id, gear_from(states.before, from), to).await?;
    let timeline = Timeline::charges(&gears, &states, period, to);
    // Only the home flag needs the longer stay context. Keep high-rate
    // measurements within their own per-field limits.
    let home = if let Some((a, _)) = timeline.sample_window().filter(|(a, _)| from < *a) {
        read_history(conn, id, &[HOME], from, a, |rows| prior_home(rows, from, a)).await?
    } else {
        None
    };
    let (start, stop) = bounds(period, &timeline, home);
    let events = read_events(conn, start, stop).await?;
    let gaps = derive_gaps(&events.losses).map_err(SourceError::Contract)?;
    let history = if let Some((a, b)) = window(&timeline, period) {
        read_history(conn, id, &FIELDS, a, b, |rows| {
            timeline.charging(period, &states, &gears, home, rows, &gaps)
        })
        .await?
    } else {
        timeline.charging(period, &states, &gears, home, &[], &gaps)
    };
    Ok(Rows {
        generated_at: period.now,
        status: current,
        history,
        gaps,
    })
}

/// Inspect whole charges overlapping the selected Helsinki days. Requires a browser session.
#[utoipa::path(
    get, path = "/charges", operation_id = "getCharges", tag = "calendar", params(ChargesQuery),
    responses(
        (status = 200, description = "Charging observations and any selected DC comparison.", body = ChargesView),
        (status = 400, description = "Invalid query, date or incomplete comparison selection.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Data contract or internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Database unavailable, busy, or timed out.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn get_charges(
    Extract(spot): Extract<crate::spot::Spot>,
    Extract(state): Extract<State>,
    headers: HeaderMap,
    query: Result<Query<ChargesQuery>, QueryRejection>,
) -> Response {
    let Query(query) = match query {
        Ok(query) => query,
        Err(rejection) => return Problem::from(rejection).into_response(),
    };
    let Some(request) = Request::parse(&query.end, query.days as u8, &headers) else {
        return Problem::new(ProblemCode::InvalidRequest).into_response();
    };
    if query.first.is_some() != query.second.is_some() {
        return Problem::new(ProblemCode::InvalidRequest).into_response();
    }
    let started = tokio::time::Instant::now();
    let answer = async {
        let zone = super::helsinki()?;
        let rows = state.source.charging(&request).await?;
        let prices = spot
            .history(started, &rows.history, &zone, request.scenario.as_deref())
            .await;
        dto::view(&rows, &query, &prices).map_err(|_| SourceError::Internal("charges_mapping"))
    }
    .await;
    match answer {
        Ok(view) => Json(view).into_response(),
        Err(error) => {
            if error != SourceError::InvalidRequest {
                tracing::warn!(error = %error, "charges_read_failed");
            }
            problem(error).into_response()
        }
    }
}
