//! The vehicle snapshot under `/api/v1` (ADR 0020).
//!
//! `GET /api/v1/snapshot` returns the newest stored value of each field of
//! the allowlist of `telemetry_web_domain::snapshot`, each with its times,
//! the connection and freshness of the vehicle, and the summaries of the
//! last drive and the last charge session ([`dto::VehicleSnapshot`]).
//! The route is behind the guard of `crate::auth`: a session cookie or the
//! agent token opens it.
//!
//! The sources are the sources of the battery API: the PostgreSQL source
//! (the same read slots, deadlines, and error mapping, ADR 0013) and the
//! fake source of the test server (the same scenario files). The server
//! keeps no copy of a snapshot between requests.

pub mod dto;
pub mod postgres;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::Json;
use axum::extract::{FromRef, State as Extract};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use jiff::Timestamp;
use telemetry_web_domain::battery::{ConnectivityRow, VehicleCount};
use telemetry_web_domain::snapshot::summary::History;
use telemetry_web_domain::snapshot::{StoredRow, derive_view};
use tracing::warn;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use self::dto::VehicleSnapshot;
use crate::app::AppState;
use crate::battery::handler::{problem, scenario};
use crate::battery::source::SourceError;
use crate::problem::{Problem, ProblemCode};

/// The stored rows of one snapshot read.
#[derive(Debug, Clone, PartialEq)]
pub struct Rows {
    /// The time of the read (server clock).
    pub now: Timestamp,
    /// How many vehicles exist.
    pub vehicles: VehicleCount,
    /// The newest connectivity row before `now`.
    pub connectivity: Option<ConnectivityRow>,
    /// The newest row of each allowlisted field before `now`.
    pub signals: Vec<StoredRow>,
    /// The rows of the summaries.
    pub history: History,
}

/// A boxed future of a source.
pub type RowsFuture<'a> = Pin<Box<dyn Future<Output = Result<Rows, SourceError>> + Send + 'a>>;

/// A source of the rows of one snapshot for each request.
pub trait SnapshotSource: Send + Sync + fmt::Debug {
    /// Reads the rows at the time of the read. `scenario` is the scenario
    /// of the test server; the PostgreSQL source ignores it.
    fn snapshot_rows<'a>(&'a self, scenario: Option<&'a str>) -> RowsFuture<'a>;
}

/// The state of the handler: the data source.
#[derive(Debug, Clone)]
pub struct State {
    pub(crate) source: Arc<dyn SnapshotSource>,
}

impl State {
    /// A state with a given source.
    #[must_use]
    pub fn with_source(source: Arc<dyn SnapshotSource>) -> Self {
        Self { source }
    }
}

impl FromRef<AppState> for State {
    fn from_ref(state: &AppState) -> Self {
        state.snapshot.clone()
    }
}

/// The routes: `GET /snapshot` under `/api/v1`.
#[must_use]
pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(get_snapshot))
}

/// Returns the newest stored value of each snapshot field.
///
/// The guard (`crate::auth`) runs first: without a valid session or agent
/// token the answer is 401 `unauthenticated`, and no read starts. A
/// database that cannot be reached gives 503 `database_unavailable`, never
/// an empty snapshot.
#[utoipa::path(
    get,
    path = "/snapshot",
    operation_id = "getSnapshot",
    tag = "snapshot",
    responses(
        (status = 200, description = "The newest stored value of each field.", body = VehicleSnapshot),
        (status = 413, description = "The request body is larger than the limit.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Stored data breaks an assumption (`data_contract_violation`), or an unexpected failure (`internal_error`).", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The database is not available (`database_unavailable`), the server is busy (`service_busy`), or the request took too long (`timeout`).", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub async fn get_snapshot(Extract(state): Extract<State>, headers: HeaderMap) -> Response {
    let scenario = scenario(&headers);
    let rows = match state.source.snapshot_rows(scenario.as_deref()).await {
        Ok(rows) => rows,
        Err(error) => {
            warn!(error = %error, "snapshot_read_failed");
            return problem(error).into_response();
        }
    };
    let view = match derive_view(
        rows.now,
        rows.vehicles,
        rows.connectivity,
        &rows.signals,
        &rows.history,
    ) {
        Ok(view) => view,
        Err(violation) => {
            warn!(error = %violation, "snapshot_contract_violation");
            return Problem::new(ProblemCode::DataContractViolation).into_response();
        }
    };
    match dto::snapshot(&view) {
        Ok(body) => Json::<VehicleSnapshot>(body).into_response(),
        Err(error) => {
            warn!(error = %error, "snapshot_map_failed");
            Problem::new(ProblemCode::InternalError).into_response()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
