//! One calendar snapshot for the selected drives. No per-drive detail
//! reads until the owner opens an inspection.
use std::collections::BTreeSet;

use axum::{
    Json,
    extract::{
        Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use telemetry_web_domain::journal::comparison::{self, Report};
use utoipa::{IntoParams, ToSchema};

use super::{Request, dto::CalendarDays};
use crate::{
    battery::{
        handler::problem,
        map::{MapError, instant},
        source::SourceError,
    },
    problem::Problem,
    wire::Instant,
};

#[derive(Debug, Deserialize, IntoParams, ToSchema)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct ComparisonQuery {
    /// Last Helsinki date, inclusive.
    #[param(format = Date)]
    #[schema(format = Date)]
    pub end: String,
    #[param(inline)]
    pub days: CalendarDays,
    /// Comma-separated UTC journal start instants. Each drive counts once.
    pub starts: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DriveComparison {
    pub generated_at: Instant,
    pub truncated: bool,
    /// Selected completed drives, including exclusions, in journal order.
    pub drives: Vec<ComparedDrive>,
    pub included: u32,
    #[schema(required = true)]
    pub covered_km: Option<f64>,
    #[schema(required = true)]
    pub energy_kwh: Option<f64>,
    /// Total Wh over covered km. Null with fewer than two usable drives.
    #[schema(required = true)]
    pub wh_per_km: Option<f64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ComparedDrive {
    pub start: Instant,
    pub end: Instant,
    #[schema(required = true)]
    pub distance_km: Option<f64>,
    #[schema(required = true)]
    pub mean_speed_kmh: Option<f64>,
    /// Mean of usable observations within the whole drive, inclusive.
    #[schema(required = true)]
    pub mean_outside_c: Option<f64>,
    pub outside_samples: u32,
    #[schema(required = true)]
    pub energy_kwh: Option<f64>,
    #[schema(required = true)]
    pub wh_per_km: Option<f64>,
    /// Energy start reading when it predates departure.
    #[schema(required = true)]
    pub earlier_energy_at: Option<Instant>,
    pub data_loss: bool,
    pub short: bool,
    /// Energy pair, at least one measured kilometre, and no recorded loss.
    pub included: bool,
}

fn finite(value: Option<f64>) -> Result<Option<f64>, MapError> {
    if value.is_some_and(|v| !v.is_finite()) {
        Err(MapError)
    } else {
        Ok(value)
    }
}

fn view(rows: &super::Rows, report: &Report) -> Result<DriveComparison, MapError> {
    let count = |n| u32::try_from(n).map_err(|_| MapError);
    Ok(DriveComparison {
        generated_at: instant(rows.period.now)?,
        truncated: rows.journal.truncated,
        included: count(report.included)?,
        covered_km: finite(report.covered_km)?,
        energy_kwh: finite(report.energy_kwh)?,
        wh_per_km: finite(report.wh_per_km)?,
        drives: report
            .drives
            .iter()
            .map(|d| {
                Ok(ComparedDrive {
                    start: instant(d.start)?,
                    end: instant(d.end)?,
                    distance_km: finite(d.distance_km)?,
                    mean_speed_kmh: finite(d.mean_speed_kmh)?,
                    mean_outside_c: finite(d.context.mean_outside_c)?,
                    outside_samples: count(d.context.outside_samples)?,
                    energy_kwh: finite(d.energy_kwh)?,
                    wh_per_km: finite(d.wh_per_km)?,
                    earlier_energy_at: d.context.earlier_energy_at.map(instant).transpose()?,
                    data_loss: d.data_loss,
                    short: d.short,
                    included: d.included,
                })
            })
            .collect::<Result<_, MapError>>()?,
    })
}

async fn read(
    state: &super::State,
    headers: &HeaderMap,
    query: &ComparisonQuery,
) -> Result<DriveComparison, SourceError> {
    let request =
        Request::parse(&query.end, query.days as u8, headers).ok_or(SourceError::InvalidRequest)?;
    let starts = query
        .starts
        .split(',')
        .map(|value| value.parse::<Instant>().map(Instant::timestamp))
        .collect::<Result<BTreeSet<_>, _>>()
        .map_err(|_| SourceError::InvalidRequest)?;
    let rows = state.source.calendar(&request).await?;
    let report =
        comparison::compare(&rows.journal.items, &starts).ok_or(SourceError::InvalidRequest)?;
    view(&rows, &report).map_err(|_| SourceError::Internal("comparison_mapping"))
}

/// Compare whole completed drives overlapping the selected dates. Owner session only.
#[utoipa::path(
    get, path = "/drive-comparison", operation_id = "getDriveComparison", tag = "calendar", params(ComparisonQuery),
    responses(
        (status = 200, description = "Selected drives, eligibility and distance-weighted consumption.", body = DriveComparison),
        (status = 400, description = "Invalid dates, selection or unmatched drive.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Data contract or internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Database unavailable, busy, or timed out.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub async fn get_drive_comparison(
    State(state): State<super::State>,
    headers: HeaderMap,
    query: Result<Query<ComparisonQuery>, QueryRejection>,
) -> Response {
    let Query(query) = match query {
        Ok(query) => query,
        Err(rejection) => return Problem::from(rejection).into_response(),
    };
    respond(&state, &headers, &query).await
}

/// Compare drives without putting their start instants in a URL.
#[utoipa::path(
    post, path = "/drive-comparison", operation_id = "compareDrives", tag = "calendar", request_body = ComparisonQuery,
    responses(
        (status = 200, description = "Selected drives, eligibility and distance-weighted consumption.", body = DriveComparison),
        (status = 400, description = "Invalid dates, selection or unmatched drive.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "Expected a JSON body.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Data contract or internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Database unavailable, busy, or timed out.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub async fn compare_drives(
    State(state): State<super::State>,
    headers: HeaderMap,
    body: Result<Json<ComparisonQuery>, JsonRejection>,
) -> Response {
    match body {
        Ok(Json(query)) => respond(&state, &headers, &query).await,
        Err(rejection) => Problem::from(rejection).into_response(),
    }
}

async fn respond(state: &super::State, headers: &HeaderMap, query: &ComparisonQuery) -> Response {
    match read(state, headers, query).await {
        Ok(data) => Json(data).into_response(),
        Err(error) => {
            if error != SourceError::InvalidRequest {
                tracing::warn!(error = %error, "comparison_read_failed");
            }
            problem(error).into_response()
        }
    }
}
