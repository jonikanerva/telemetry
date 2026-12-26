//! Session-only calendar history. The data source takes one observation
//! time for the calendar cut and the latest vehicle status.

pub mod activity;
pub mod charging;
pub mod comparison;
pub mod drive;
pub mod dto;
pub(crate) mod journal;
pub mod postgres;
pub mod preview;
pub mod route;
pub mod since_charge;
pub mod tad;

use std::{fmt, future::Future, pin::Pin, sync::Arc};

use axum::Json;
use axum::extract::{FromRef, Query, State as Extract, rejection::QueryRejection};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use telemetry_web_domain::battery::{
    ConnectivityRow, ContractViolation, EventSnapshot, VehicleCount,
};
use telemetry_web_domain::calendar::{Period, Signals};
use tracing::warn;
use utoipa_axum::{router::OpenApiRouter, routes};

use self::dto::{CalendarQuery, CalendarView};
use crate::app::AppState;
use crate::battery::handler::{problem, scenario};
use crate::battery::source::SourceError;
use crate::problem::{Problem, ProblemCode};

#[derive(Debug)]
pub struct Request {
    pub end: Date,
    pub days: u8,
    pub scenario: Option<String>,
}

impl Request {
    fn parse(value: &str, days: u8, headers: &HeaderMap) -> Option<Self> {
        // Jiff also parses datetimes and compact dates. Accept only YYYY-MM-DD.
        let end = value.parse::<Date>().ok()?;
        (value.len() == 10 && end.to_string() == value).then(|| Self {
            end,
            days,
            scenario: scenario(headers),
        })
    }

    /// Resolves the local dates before opening a database connection.
    ///
    /// # Errors
    ///
    /// An invalid selection gives 400. A broken time zone gives 500.
    pub fn period(&self, now: Timestamp) -> Result<Period, SourceError> {
        Period::ending_on(self.end, self.days, now, &helsinki()?).ok_or(SourceError::InvalidRequest)
    }
}

pub(crate) fn helsinki() -> Result<TimeZone, SourceError> {
    TimeZone::tzif(
        "Europe/Helsinki",
        include_bytes!("/usr/share/zoneinfo/Europe/Helsinki"),
    )
    .map_err(|_| SourceError::Internal("calendar_time_zone"))
}

/// One snapshot, including the latest connection at `period.now`.
#[derive(Debug)]
pub struct Rows {
    pub period: Period,
    pub signals: Signals,
    pub connectivity: Option<ConnectivityRow>,
    pub events: EventSnapshot,
    pub journal: telemetry_web_domain::battery::Limited<telemetry_web_domain::journal::Entry>,
}

impl Rows {
    pub(crate) fn empty(period: Period, vehicles: VehicleCount) -> Result<Self, SourceError> {
        if vehicles == VehicleCount::Many {
            return Err(SourceError::Contract(ContractViolation::SecondVehicle));
        }
        Ok(Self {
            period,
            signals: Signals::default(),
            connectivity: None,
            events: EventSnapshot::default(),
            journal: telemetry_web_domain::battery::Limited::default(),
        })
    }
}

pub type CalendarFuture<'a, T = Rows> =
    Pin<Box<dyn Future<Output = Result<T, SourceError>> + Send + 'a>>;

pub trait CalendarSource: Send + Sync + fmt::Debug {
    fn activity<'a>(
        &'a self,
        request: &'a Request,
        prices: bool,
    ) -> CalendarFuture<'a, activity::Rows> {
        Box::pin(async move {
            let calendar = self.calendar(request).await?;
            let charges = if prices {
                Some(self.charging(request).await?)
            } else {
                None
            };
            Ok(activity::Rows { calendar, charges })
        })
    }

    fn previews<'a>(
        &'a self,
        queries: &'a [drive::DriveQuery],
        scenario: Option<&'a str>,
    ) -> CalendarFuture<'a, Vec<preview::RouteShape>> {
        Box::pin(async move {
            let mut out = Vec::with_capacity(queries.len());
            for query in queries {
                out.push(preview::shape(&self.route(query, scenario).await?, query));
            }
            Ok(out)
        })
    }

    fn route<'a>(
        &'a self,
        query: &'a drive::DriveQuery,
        scenario: Option<&'a str>,
    ) -> CalendarFuture<'a, route::DriveRoute>;
    fn charging<'a>(&'a self, request: &'a Request) -> CalendarFuture<'a, charging::Rows>;
    fn tad<'a>(&'a self, request: &'a Request) -> CalendarFuture<'a, tad::Rows>;
    fn since_charge<'a>(&'a self, request: &'a Request) -> CalendarFuture<'a, since_charge::Rows>;
    fn drive<'a>(
        &'a self,
        query: &'a drive::DriveQuery,
        scenario: Option<&'a str>,
    ) -> drive::DriveFuture<'a>;
    fn calendar<'a>(&'a self, request: &'a Request) -> CalendarFuture<'a>;
}

#[derive(Debug, Clone)]
pub struct State {
    source: Arc<dyn CalendarSource>,
}

impl State {
    #[must_use]
    pub fn with_source(source: Arc<dyn CalendarSource>) -> Self {
        Self { source }
    }
}

impl FromRef<AppState> for State {
    fn from_ref(state: &AppState) -> Self {
        state.calendar.clone()
    }
}

#[must_use]
pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_calendar))
        .routes(routes!(activity::get_activity))
        .routes(routes!(tad::get_tad))
        .routes(routes!(charging::get_charges))
        .routes(routes!(crate::spot::plan::get_next_charge))
        .routes(routes!(since_charge::get_since_charge))
        .routes(routes!(drive::get_drive, drive::inspect_drive))
        .routes(routes!(route::get_drive_route))
        .routes(routes!(preview::get_route_previews))
        .routes(routes!(
            comparison::get_drive_comparison,
            comparison::compare_drives
        ))
}

/// Read Helsinki calendar days ending on the selected date. Requires a
/// browser session. An agent token cannot read this route.
#[utoipa::path(
    get,
    path = "/calendar",
    operation_id = "getCalendar",
    tag = "calendar",
    params(CalendarQuery),
    responses(
        (status = 200, description = "Calendar observations, including empty days, and current vehicle status.", body = CalendarView),
        (status = 400, description = "Invalid query, future date, start before year 0001, or multiple session cookies (invalid_request).", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "The request body is larger than the limit.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Stored data breaks an assumption or an unexpected failure occurred.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The database is unavailable, the server is busy, or the request timed out.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub async fn get_calendar(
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
    let rows = match state.source.calendar(&request).await {
        Ok(rows) => rows,
        Err(error) => {
            if error != SourceError::InvalidRequest {
                warn!(error = %error, "calendar_read_failed");
            }
            return problem(error).into_response();
        }
    };
    match dto::view(&rows) {
        Ok(view) => Json(view).into_response(),
        Err(error) => {
            warn!(error = %error, "calendar_view_failed");
            problem(error).into_response()
        }
    }
}
