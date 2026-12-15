//! Session-only read of one completed drive identified by the journal bounds.
use super::dto::EventReading;
use crate::{
    battery::{
        dto::Gaps,
        handler::{problem, scenario},
        map::{MapError, gaps, instant},
        source::SourceError,
    },
    problem::Problem,
    wire::Instant,
};
use axum::{
    Json,
    extract::{
        Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use telemetry_web_domain::{
    battery::{EventSnapshot, Sample, derive_gaps},
    inspection::{Detail, Point, Signals, Window},
    journal::Readings,
    snapshot::summary::HISTORY_RANGE,
};
use utoipa::{IntoParams, ToSchema};

#[derive(Debug, Deserialize, IntoParams, ToSchema)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct DriveQuery {
    /// Whole drive start as returned by the journal, UTC.
    pub start: Instant,
    /// Whole drive end, inclusive. The server verifies both gear changes.
    pub end: Instant,
}

impl DriveQuery {
    pub(crate) fn bounds(&self, now: Timestamp) -> Result<(Timestamp, Timestamp), SourceError> {
        let start = self.start.timestamp();
        let end = self.end.timestamp();
        if start >= end
            || end >= now
            || end.duration_since(start) > SignedDuration::from_hours(HISTORY_RANGE.hours())
        {
            return Err(SourceError::InvalidRequest);
        }
        let to = end
            .checked_add(SignedDuration::from_micros(1))
            .map_err(|_| SourceError::InvalidRequest)?;
        Ok((telemetry_web_domain::consumption::lookback_start(start), to))
    }
}

pub type DriveFuture<'a> = super::CalendarFuture<'a, DriveView>;

#[derive(Debug, Serialize, ToSchema)]
pub struct DriveView {
    /// Start of the pre-departure observations. The drive starts at `start`.
    pub from: Instant,
    pub start: Instant,
    pub end: Instant,
    pub before: DriveSignals,
    pub during: DriveSignals,
    pub soc_percent: DrivePair,
    /// Stored miles converted to kilometres.
    pub odometer_km: DrivePair,
    pub energy_kwh: DrivePair,
    /// Elapsed time between the confirmed gear transitions, including fractional seconds.
    pub duration_seconds: f64,
    #[schema(required = true)]
    pub distance_km: Option<f64>,
    /// Energy used is positive when the stored battery estimate falls.
    #[schema(required = true)]
    pub energy_used_kwh: Option<f64>,
    #[schema(required = true)]
    pub soc_change_points: Option<f64>,
    #[schema(required = true)]
    pub wh_per_km: Option<f64>,
    #[schema(required = true)]
    pub mean_speed_kmh: Option<f64>,
    #[schema(required = true)]
    pub peak_speed_kmh: Option<f64>,
    #[schema(required = true)]
    pub mean_outside_c: Option<f64>,
    pub includes_pre_departure: bool,
    pub before_cabin_c: DrivePair,
    pub before_energy_kwh: DrivePair,
    /// Last minus first, null without two usable pre-departure readings.
    #[schema(required = true)]
    pub before_energy_change_kwh: Option<f64>,
    /// First observed active states in [from, start). Null means no evidence.
    #[schema(required = true)]
    pub heater_at: Option<Instant>,
    #[schema(required = true)]
    pub defrost_at: Option<Instant>,
    #[schema(required = true)]
    pub hvac_at: Option<Instant>,
    pub charging_observed: bool,
    pub truncated: bool,
    pub gaps: Gaps,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DrivePair {
    #[schema(required = true)]
    pub start: Option<EventReading>,
    #[schema(required = true)]
    pub end: Option<EventReading>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DrivePoint {
    pub at: Instant,
    /// Null marks an invalid or unusable observation.
    #[schema(required = true)]
    pub value: Option<f64>,
}

/// Individual observations in vehicle time, oldest first. Speed is only
/// available during the drive. Temperatures outside and on modules assume °C.
#[derive(Debug, Serialize, ToSchema)]
pub struct DriveSignals {
    pub speed_kmh: Vec<DrivePoint>,
    pub soc_percent: Vec<DrivePoint>,
    pub energy_kwh: Vec<DrivePoint>,
    pub inside_c: Vec<DrivePoint>,
    pub outside_c: Vec<DrivePoint>,
    pub module_max_c: Vec<DrivePoint>,
    pub module_min_c: Vec<DrivePoint>,
}

fn signals(rows: &Signals) -> Result<DriveSignals, MapError> {
    fn points(rows: &[Point]) -> Result<Vec<DrivePoint>, MapError> {
        rows.iter()
            .map(|p| {
                Ok(DrivePoint {
                    at: instant(p.at)?,
                    value: p.value,
                })
            })
            .collect()
    }
    Ok(DriveSignals {
        speed_kmh: points(&rows.speed_kmh)?,
        soc_percent: points(&rows.soc_percent)?,
        energy_kwh: points(&rows.energy_kwh)?,
        inside_c: points(&rows.inside_c)?,
        outside_c: points(&rows.outside_c)?,
        module_max_c: points(&rows.module_max_c)?,
        module_min_c: points(&rows.module_min_c)?,
    })
}

fn pair(values: Readings, scale: f64) -> Result<DrivePair, MapError> {
    let point = |s: Sample| {
        let value = s.value * scale;
        if !value.is_finite() {
            return Err(MapError);
        }
        Ok(EventReading {
            at: instant(s.at)?,
            value,
        })
    };
    Ok(DrivePair {
        start: values.start.map(point).transpose()?,
        end: values.end.map(point).transpose()?,
    })
}

pub(crate) fn view(
    window: Window,
    detail: &Detail,
    charging_observed: bool,
    events: &EventSnapshot,
) -> Result<DriveView, SourceError> {
    let losses = derive_gaps(&events.losses).map_err(SourceError::Contract)?;
    let build = || -> Result<DriveView, MapError> {
        let summary = detail.summary(window);
        let finite = |value: Option<f64>| {
            if value.is_some_and(|v| !v.is_finite()) {
                Err(MapError)
            } else {
                Ok(value)
            }
        };
        Ok(DriveView {
            from: instant(window.from)?,
            start: instant(window.start)?,
            end: instant(window.end)?,
            before: signals(&detail.before)?,
            during: signals(&detail.during)?,
            soc_percent: pair(detail.soc, 1.0)?,
            odometer_km: pair(
                detail.odometer,
                telemetry_web_domain::consumption::MILE_IN_KM,
            )?,
            energy_kwh: pair(detail.energy, 1.0)?,
            duration_seconds: summary.duration.as_secs_f64(),
            distance_km: finite(summary.distance_km)?,
            energy_used_kwh: finite(summary.energy_used_kwh)?,
            soc_change_points: finite(summary.soc_change_points)?,
            wh_per_km: finite(detail.wh_per_km())?,
            mean_speed_kmh: finite(summary.mean_speed_kmh)?,
            peak_speed_kmh: finite(summary.peak_speed_kmh)?,
            mean_outside_c: finite(summary.mean_outside_c)?,
            includes_pre_departure: summary.includes_pre_departure,
            before_cabin_c: pair(summary.before_cabin, 1.0)?,
            before_energy_kwh: pair(summary.before_energy, 1.0)?,
            before_energy_change_kwh: finite(summary.before_energy.change())?,
            heater_at: detail.heater_at.map(instant).transpose()?,
            defrost_at: detail.defrost_at.map(instant).transpose()?,
            hvac_at: detail.hvac_at.map(instant).transpose()?,
            charging_observed,
            truncated: detail.truncated,
            gaps: gaps(&losses)?,
        })
    };
    build().map_err(|_| SourceError::Internal("drive_mapping"))
}

/// Inspect a completed journal drive. Requires an owner session.
#[utoipa::path(
    get, path = "/drive", operation_id = "getDrive", tag = "calendar", params(DriveQuery),
    responses(
        (status = 200, description = "Observations for one drive and up to 30 minutes before departure.", body = DriveView),
        (status = 400, description = "Invalid bounds or no matching completed drive.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Data contract or internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Database unavailable, busy, or timed out.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub async fn get_drive(
    State(state): State<super::State>,
    headers: HeaderMap,
    query: Result<Query<DriveQuery>, QueryRejection>,
) -> Response {
    let Query(query) = match query {
        Ok(query) => query,
        Err(rejection) => return Problem::from(rejection).into_response(),
    };
    respond(&state, &headers, &query).await
}

/// Read measurements without putting the journal bounds in a URL.
#[utoipa::path(
    post, path = "/drive", operation_id = "inspectDrive", tag = "calendar", request_body = DriveQuery,
    responses(
        (status = 200, description = "Observations for one drive and up to 30 minutes before departure.", body = DriveView),
        (status = 400, description = "Invalid bounds or no matching completed drive.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "Expected a JSON body.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Data contract or internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Database unavailable, busy, or timed out.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub async fn inspect_drive(
    State(state): State<super::State>,
    headers: HeaderMap,
    body: Result<Json<DriveQuery>, JsonRejection>,
) -> Response {
    match body {
        Ok(Json(query)) => respond(&state, &headers, &query).await,
        Err(rejection) => Problem::from(rejection).into_response(),
    }
}

async fn respond(state: &super::State, headers: &HeaderMap, query: &DriveQuery) -> Response {
    match state
        .source
        .drive(query, scenario(headers).as_deref())
        .await
    {
        Ok(data) => Json(data).into_response(),
        Err(error) => {
            if error != SourceError::InvalidRequest {
                tracing::warn!(error = %error, "drive_read_failed");
            }
            problem(error).into_response()
        }
    }
}
