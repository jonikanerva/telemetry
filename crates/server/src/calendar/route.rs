//! An owner may inspect one whole drive. Selection goes in the body and
//! coordinates never appear on the summary, calendar, or agent endpoints.
use super::drive::DriveQuery;
use crate::{
    battery::{
        dto::Gaps,
        handler::{problem, scenario},
        map::{gaps, instant},
        source::SourceError,
    },
    problem::Problem,
    wire::Instant,
};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use jiff::Timestamp;
use serde::Serialize;
use telemetry_web_domain::{
    battery::{EventSnapshot, derive_gaps},
    calendar::MAX_HISTORY,
};
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct DriveRoute {
    /// Oldest first. Null positions are breaks, not estimated fixes.
    pub samples: Vec<RouteSample>,
    pub truncated: bool,
    pub gaps: Gaps,
}

#[derive(Serialize, ToSchema)]
pub struct RouteSample {
    pub at: Instant,
    #[schema(required = true)]
    pub position: Option<Position>,
}

#[derive(Serialize, ToSchema)]
pub struct Position {
    #[schema(minimum=-90,maximum=90)]
    pub latitude: f64,
    #[schema(minimum=-180,maximum=180)]
    pub longitude: f64,
}

pub(crate) fn view(
    rows: impl Iterator<Item = (Timestamp, Option<(f64, f64)>)>,
    events: &EventSnapshot,
) -> Result<DriveRoute, SourceError> {
    let losses = derive_gaps(&events.losses).map_err(SourceError::Contract)?;
    let mapping = SourceError::Internal("route_mapping");
    let mut samples = rows
        .take(MAX_HISTORY + 1)
        .map(|(at, fix)| {
            let position = fix
                .filter(|(lat, lon)| (-90.0..=90.0).contains(lat) && (-180.0..=180.0).contains(lon))
                .map(|(latitude, longitude)| Position {
                    latitude,
                    longitude,
                });
            Ok(RouteSample {
                at: instant(at).map_err(|_| mapping)?,
                position,
            })
        })
        .collect::<Result<Vec<_>, SourceError>>()?;
    let truncated = samples.len() > MAX_HISTORY;
    samples.truncate(MAX_HISTORY);
    Ok(DriveRoute {
        samples,
        truncated,
        gaps: gaps(&losses).map_err(|_| mapping)?,
    })
}

/// Read positions for one completed drive. Browser session and same origin only.
#[utoipa::path(
    post, path="/drive/route",operation_id="getDriveRoute", tag="calendar",request_body=DriveQuery,
    responses(
        (status=200,description="Drive positions and recorded losses. Empty if there are no matching positions.",body=DriveRoute),
        (status=400,description="Invalid selection.",body=Problem,content_type="application/problem+json"),
        (status=413,description="Request too large.",body=Problem,content_type="application/problem+json"),
        (status=415,description="Expected a JSON body.",body=Problem,content_type="application/problem+json"),
        (status=500,description="Stored data or internal failure.",body=Problem,content_type="application/problem+json"),
        (status=503,description="Database unavailable, busy, or timed out.",body=Problem,content_type="application/problem+json"),
    ),
)]
pub async fn get_drive_route(
    State(state): State<super::State>,
    headers: HeaderMap,
    body: Result<Json<DriveQuery>, JsonRejection>,
) -> Response {
    let Json(query) = match body {
        Ok(json) => json,
        Err(rejection) => return Problem::from(rejection).into_response(),
    };
    match state
        .source
        .route(&query, scenario(&headers).as_deref())
        .await
    {
        Ok(data) => Json(data).into_response(),
        Err(error) => {
            if error != SourceError::InvalidRequest {
                tracing::warn!(error=%error,"route_read_failed");
            }
            problem(error).into_response()
        }
    }
}
