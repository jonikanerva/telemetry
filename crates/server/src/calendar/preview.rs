//! Small route silhouettes and place names for a visible group of drives.
//! No map tiles, coordinates, vehicle identifiers or timestamps leave this
//! handler.
use super::{
    State,
    drive::DriveQuery,
    route::{DriveRoute, RouteSample},
};
use crate::{
    battery::{
        handler::{problem, scenario},
        source::SourceError,
    },
    problem::{Problem, ProblemCode},
};
use axum::{
    Json,
    extract::{State as Extract, rejection::JsonRejection},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use telemetry_web_domain::area::{Fix, name_of_end};
use utoipa::ToSchema;

pub(super) const MAX_DRIVES: usize = 8;

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewSelection {
    #[schema(min_items = 1, max_items = 8)]
    pub drives: Vec<DriveQuery>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RoutePreviews {
    /// Same order as the requested drives. No line if evidence is missing.
    pub shapes: Vec<RouteShape>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RouteShape {
    pub segments: Vec<Vec<RelativePoint>>,
    /// Finnish district in Helsinki, Espoo, and Vantaa, otherwise the
    /// municipality. Null without a reliable position in Finland.
    #[schema(required = true)]
    pub origin_area: Option<&'static str>,
    #[schema(required = true)]
    pub destination_area: Option<&'static str>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RelativePoint {
    #[schema(minimum = 0, maximum = 1)]
    pub x: f64,
    #[schema(minimum = 0, maximum = 1)]
    pub y: f64,
}

pub(super) fn shape(route: &DriveRoute, drive: &DriveQuery) -> RouteShape {
    RouteShape {
        segments: segments(route),
        origin_area: area(route, drive.start.timestamp(), route.samples.iter()),
        destination_area: area(route, drive.end.timestamp(), route.samples.iter().rev()),
    }
}

/// `samples` start at the named end of the drive.
fn area<'a>(
    route: &DriveRoute,
    boundary: Timestamp,
    samples: impl Iterator<Item = &'a RouteSample>,
) -> Option<&'static str> {
    if route.gaps.truncated {
        return None;
    }
    let fix = |sample: &RouteSample| {
        sample.position.as_ref().map(|p| Fix {
            at: sample.at.timestamp(),
            latitude: p.latitude,
            longitude: p.longitude,
        })
    };
    let mut known = samples.skip_while(|s| s.position.is_none());
    let (nearest, beside) = (fix(known.next()?)?, fix(known.next()?)?);
    let losses = route.gaps.items.iter();
    name_of_end(
        boundary,
        nearest,
        beside,
        losses.map(|g| (g.from.timestamp(), g.to.timestamp())),
    )
}

fn segments(route: &DriveRoute) -> Vec<Vec<RelativePoint>> {
    if route.gaps.truncated || route.truncated {
        return Vec::new();
    }
    let mut tracks: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut previous = None;
    for sample in &route.samples {
        let Some(p) = sample.position.as_ref() else {
            previous = None;
            continue;
        };
        let at = sample.at;
        let join = previous.is_some_and(|last: crate::wire::Instant| {
            at > last
                && at.timestamp().duration_since(last.timestamp()) <= SignedDuration::from_secs(30)
                && !route
                    .gaps
                    .items
                    .iter()
                    .any(|g| g.from <= at && g.to >= last)
        });
        if !join {
            tracks.push(Vec::new());
        }
        if let Some(segment) = tracks.last_mut() {
            segment.push((p.longitude, p.latitude));
        }
        previous = Some(at);
    }
    tracks.retain(|t| t.len() > 1);
    // Keep distinct pen strokes. Do not merge fragments to fit the preview.
    if tracks.is_empty() || tracks.len() > 32 {
        return Vec::new();
    }
    let (mut left, mut right, mut low, mut high) = (180_f64, -180_f64, 90_f64, -90_f64);
    for &(x, y) in tracks.iter().flatten() {
        left = left.min(x);
        right = right.max(x);
        low = low.min(y);
        high = high.max(y);
    }
    let factor = low.midpoint(high).to_radians().cos();
    let width = (right - left) * factor;
    let height = high - low;
    let scale = width.max(height * 2.7);
    if scale <= 0.0 {
        return Vec::new();
    }
    let stride = tracks.iter().map(Vec::len).sum::<usize>().div_ceil(96);
    tracks
        .iter()
        .map(|line| {
            line.iter()
                .enumerate()
                .filter(|(i, _)| i % stride == 0 || i + 1 == line.len())
                .map(|(_, &(x, y))| RelativePoint {
                    x: (0.5 + ((x - left) * factor - width * 0.5) / scale).clamp(0.0, 1.0),
                    y: (0.5 + ((high - y) - height * 0.5) * 2.7 / scale).clamp(0.0, 1.0),
                })
                .collect()
        })
        .collect()
}

/// Relative line previews and end names of up to eight completed drives.
/// Session only.
#[utoipa::path(
    post,path="/drive/previews",operation_id="getRoutePreviews",tag="calendar",request_body=PreviewSelection,
    responses(
        (status=200,description="Relative shapes and place names in request order.",body=RoutePreviews),
        (status=400,description="Invalid selection.",body=Problem,content_type="application/problem+json"),
        (status=413,description="Request too large.",body=Problem,content_type="application/problem+json"),
        (status=415,description="Expected a JSON body.",body=Problem,content_type="application/problem+json"),
        (status=500,description="Stored data or internal failure.",body=Problem,content_type="application/problem+json"),
        (status=503,description="Database unavailable, busy, or timed out.",body=Problem,content_type="application/problem+json")
    )
)]
pub async fn get_route_previews(
    Extract(state): Extract<State>,
    headers: HeaderMap,
    body: Result<Json<PreviewSelection>, JsonRejection>,
) -> Response {
    let Json(selection) = match body {
        Ok(b) => b,
        Err(e) => return Problem::from(e).into_response(),
    };
    if !(1..=MAX_DRIVES).contains(&selection.drives.len()) {
        return Problem::new(ProblemCode::InvalidRequest).into_response();
    }
    match state
        .source
        .previews(&selection.drives, scenario(&headers).as_deref())
        .await
    {
        Ok(shapes) => Json(RoutePreviews { shapes }).into_response(),
        Err(e) => {
            if e != SourceError::InvalidRequest {
                tracing::warn!(error=%e,"previews_failed");
            }
            problem(e).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::Timestamp;
    use telemetry_web_domain::battery::EventSnapshot;

    #[test]
    fn shapes_preserve_breaks_and_never_serialize_real_coordinates() {
        let start: Timestamp = "2026-10-25T01:58:00Z".parse().unwrap();
        let samples = [
            (0, Some((58.0, 13.2))),
            (5, Some((58.0, 13.21))),
            (10, None),
            (15, Some((58.01, 13.21))),
            (20, Some((58.02, 13.21))),
            (60, Some((58.03, 13.22))),
            (65, Some((58.04, 13.23))),
        ];
        let mut route = crate::calendar::route::view(
            samples
                .into_iter()
                .map(|(offset, fix)| (start + SignedDuration::from_secs(offset), fix)),
            &EventSnapshot::default(),
        )
        .unwrap();
        let drive = DriveQuery {
            start: start.to_string().parse().unwrap(),
            end: "2026-10-25T01:59:05Z".parse().unwrap(),
        };
        let preview = shape(&route, &drive);
        assert_eq!(preview.segments.len(), 3);
        assert!(
            preview
                .segments
                .iter()
                .flatten()
                .all(|p| (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y))
        );
        let json = serde_json::to_string(&preview).unwrap();
        assert!(
            !json.contains("latitude")
                && !json.contains("longitude")
                && !json.contains("2026-10-25")
        );
        route.truncated = true;
        assert!(shape(&route, &drive).segments.is_empty());
    }

    #[test]
    fn names_come_from_the_ends_and_an_invalid_neighbour_withholds_one() {
        let start: Timestamp = "2026-11-27T08:00:00Z".parse().unwrap();
        let drive = DriveQuery {
            start: start.to_string().parse().unwrap(),
            end: "2026-11-27T08:30:00Z".parse().unwrap(),
        };
        let read = |arrival: Option<(f64, f64)>| {
            let samples = [
                (1, None),
                (6, Some((60.1690, 24.9320))),
                (11, Some((60.1692, 24.9320))),
                (1790, arrival),
                (1795, Some((60.4518, 22.2666))),
            ];
            let route = crate::calendar::route::view(
                samples
                    .into_iter()
                    .map(|(offset, fix)| (start + SignedDuration::from_secs(offset), fix)),
                &EventSnapshot::default(),
            )
            .unwrap();
            let preview = shape(&route, &drive);
            (preview.origin_area, preview.destination_area)
        };
        assert_eq!(
            read(Some((60.4516, 22.2666))),
            (Some("Kamppi"), Some("Turku"))
        );
        assert_eq!(read(None), (Some("Kamppi"), None));
    }
}
