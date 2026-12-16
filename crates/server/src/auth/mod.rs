//! Web authentication. Only the listed ceremonies and session resource
//! run before authentication. Agent tokens cannot enter any of them.
//! Only a verified passkey can start or approve a session (ADR 0024).

pub mod agent;
pub mod clock;
pub mod cookie;
mod ledger;
pub mod origin;
mod passkeys;
pub mod recovery;
pub mod responses;
pub mod store;
#[cfg(feature = "test-server")]
pub mod test_routes;
mod throttle;
pub mod token;

use std::fmt;
use std::sync::Arc;

use axum::Json;
use axum::extract::{FromRef, MatchedPath, Request, State as Extract};
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use tracing::info;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use self::clock::{Clock, Now, SystemClock};
use self::ledger::{Book, Ledger};
use self::origin::PublicOrigin;
use self::store::{Deadlines, Removal, SessionLimits};
use crate::app::AppState;
use crate::battery::postgres::DatabaseOptions;
use crate::config::{ConfigError, Vars};
use crate::problem::{Problem, ProblemCode};
use crate::wire::Instant;

/// Only these endpoints can run without a session. Each public finish
/// operation checks the server-side purpose and its one-use proof.
pub const PUBLIC_ROUTES: [&str; 8] = [
    "/health",
    "/api/v1/session",
    "/api/v1/pair",
    "/api/v1/pair/poll",
    "/api/v1/passkey/start",
    "/api/v1/passkey/finish",
    "/api/v1/passkey/register",
    "/api/v1/passkey/recover",
];

/// Connection of the isolated login role. Never used for vehicle data.
pub const AUTH_DATABASE_URL: &str = "WEB_AUTH_DATABASE_URL";

/// The configuration of the session API.
#[derive(Debug, Clone)]
pub struct Config {
    /// Separate, least-privilege connection for the login records.
    pub database: DatabaseOptions,
    /// The public origin, from `WEB_PUBLIC_ORIGIN`.
    pub origin: PublicOrigin,
    /// The digest of the agent token, from the optional
    /// `WEB_AGENT_TOKEN_SHA256`. `None` turns agent access off.
    pub agent_token: Option<agent::TokenDigest>,
}

impl Config {
    /// Validate the isolated login store, public origin, and optional agent digest.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] for a missing or invalid variable.
    pub fn from_vars(vars: &Vars<'_>) -> Result<Self, ConfigError> {
        let database = vars
            .get(AUTH_DATABASE_URL)
            .ok_or(ConfigError::Missing {
                name: AUTH_DATABASE_URL,
            })?
            .to_str()
            .and_then(|url| DatabaseOptions::with_schema(url, ledger::SCHEMA))
            .ok_or(ConfigError::Invalid {
                name: AUTH_DATABASE_URL,
                reason: "expected a PostgreSQL URL",
            })?;
        let origin = PublicOrigin::from_variable(vars.get(origin::ORIGIN_VARIABLE))?;
        let agent_token = agent::TokenDigest::from_variable(vars.get(agent::TOKEN_HASH_VARIABLE))?;
        Ok(Self {
            database,
            origin,
            agent_token,
        })
    }
}

/// One login store and passkey service shared across requests.
#[derive(Clone)]
pub struct State(Arc<Inner>);

struct Inner {
    origin: PublicOrigin,
    clock: Arc<dyn Clock>,
    ledger: Ledger,
    passkeys: passkeys::Service,
    agent: Option<agent::TokenDigest>,
    #[cfg(feature = "test-server")]
    test_clock: Option<Arc<clock::ShiftableClock>>,
    /// Counts of the test server, read by `GET /test-only/auth/stats`.
    #[cfg(feature = "test-server")]
    test_stats: test_routes::Stats,
}

impl fmt::Debug for State {
    // The store holds the tokens; print only the shape.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("auth::State")
            .field("origin", &self.0.origin)
            .field("agent", &self.0.agent)
            .finish_non_exhaustive()
    }
}

/// In-memory session fixtures for router tests.
#[cfg(test)]
pub(crate) struct Parts {
    /// The public origin.
    pub origin: PublicOrigin,
    /// The clock of the rules.
    pub clock: Arc<dyn Clock>,
    /// The session limits.
    pub sessions: SessionLimits,
    /// The digest of the agent token, or `None` for no agent access.
    pub agent: Option<agent::TokenDigest>,
}

impl State {
    /// Production always uses the dedicated login store.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        Self::configured(
            config.origin.clone(),
            Arc::new(SystemClock),
            Ledger::new(Some(config.database.clone()), SessionLimits::OWNER),
            config.agent_token.clone(),
        )
    }

    fn configured(
        origin: PublicOrigin,
        clock: Arc<dyn Clock>,
        ledger: Ledger,
        agent: Option<agent::TokenDigest>,
    ) -> Self {
        Self(Arc::new(Inner {
            passkeys: passkeys::Service::new(&origin, clock.now()),
            origin,
            clock,
            ledger,
            agent,
            #[cfg(feature = "test-server")]
            test_clock: None,
            #[cfg(feature = "test-server")]
            test_stats: test_routes::Stats::default(),
        }))
    }

    #[cfg(test)]
    pub(crate) fn from_parts(parts: Parts) -> Self {
        Self::configured(
            parts.origin,
            parts.clock,
            Ledger::fixture(
                parts.sessions,
                serde_json::from_value(tests::passkey::record()).unwrap(),
            ),
            parts.agent,
        )
    }

    /// Load the bounded session and credential set before serving traffic.
    ///
    /// # Errors
    /// Fails closed if a configured store is unavailable or invalid.
    pub async fn prepare(&self) -> Result<(), ProblemCode> {
        self.0.ledger.read(self.0.clock.as_ref(), |_| ()).await
    }

    fn now(&self) -> Now {
        self.0.clock.now()
    }

    async fn session_of(
        &self,
        headers: &HeaderMap,
    ) -> Result<Option<(Deadlines, Now)>, ProblemCode> {
        self.0.ledger.touch(self.0.clock.as_ref(), headers).await
    }
}

impl FromRef<AppState> for State {
    fn from_ref(state: &AppState) -> Self {
        state.auth.clone()
    }
}

/// The test server uses an isolated memory store and a controllable clock.
/// Never attach the test-only recovery endpoint to the persistent store.
#[cfg(feature = "test-server")]
#[must_use]
pub fn test_state(config: &Config) -> State {
    let test_clock = Arc::new(clock::ShiftableClock::new(jiff::Timestamp::now()));
    let mut state = State::configured(
        config.origin.clone(),
        test_clock.clone(),
        Ledger::new(None, SessionLimits::OWNER),
        config.agent_token.clone(),
    );
    if let Some(inner) = Arc::get_mut(&mut state.0) {
        inner.test_clock = Some(test_clock);
    }
    state
}

/// The state of the unit tests of the router (`crate::app`).
#[cfg(test)]
pub(crate) fn unit_test_state() -> State {
    tests::state()
}

/// The response body of a valid session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Session {
    /// The absolute end of the session: 90 days after the login.
    pub expires_at: Instant,
    /// The end of the session without another request: 30 days after the
    /// last request, never later than `expires_at`.
    pub idle_expires_at: Instant,
}

impl Session {
    fn from_deadlines(deadlines: Deadlines, now: Now) -> Self {
        Self {
            expires_at: Instant::truncated(now.wall_at(deadlines.absolute)),
            idle_expires_at: Instant::truncated(now.wall_at(deadlines.idle)),
        }
    }
}

/// The routes of the session API.
#[must_use]
pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_session, logout))
        .merge(passkeys::router())
}

/// Puts the guard in front of every route of `api` (design §3): the agent
/// rules for a request with an `Authorization` header, the origin rule
/// for state-changing methods, and the session rule for every route
/// outside [`PUBLIC_ROUTES`]. `crate::app` calls it with the documented
/// routes, so the rule needs no list of protected routes.
pub fn protect(api: axum::Router<AppState>, state: State) -> axum::Router<AppState> {
    api.route_layer(from_fn_with_state(state, guard))
}

async fn guard(Extract(auth): Extract<State>, request: Request, next: Next) -> Response {
    // A request without a matched route never reaches this layer
    // (`route_layer`); a missing value counts as a protected route.
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|path| path.as_str().to_owned());
    let Some(route) = route else {
        return unauthenticated();
    };
    if !route.starts_with("/api/") {
        return next.run(request).await;
    }
    // An agent request is judged only by the agent rules, before the
    // origin rule and the public routes: the token never reaches the
    // session routes, and a cookie of the request is never read.
    match agent::presented(request.headers()) {
        agent::Presented::None => {}
        agent::Presented::Malformed => {
            info!(reason = "agent_header", "request_refused");
            return unauthenticated();
        }
        agent::Presented::Token(token) => {
            return match agent::check(auth.0.agent.as_ref(), request.method(), &route, &token) {
                Ok(()) => {
                    info!("agent_request");
                    next.run(request).await
                }
                Err(reason) => {
                    info!(reason, "request_refused");
                    unauthenticated()
                }
            };
        }
    }
    if origin::changes_state(request.method())
        && !origin::is_allowed(request.headers(), &auth.0.origin)
    {
        info!(reason = "origin", "request_refused");
        #[cfg(feature = "test-server")]
        auth.0.test_stats.count_refused_origin();
        return Problem::new(ProblemCode::ForbiddenOrigin).into_response();
    }
    // A browser sends at most one cookie of a `__Host-` name. A request
    // with more is refused on every API route before any session lookup,
    // so no endpoint chooses between two tokens.
    if cookie::presented(request.headers()) == cookie::Presented::Many {
        info!(reason = "cookies", "request_refused");
        return Problem::new(ProblemCode::InvalidRequest).into_response();
    }
    if PUBLIC_ROUTES.contains(&route.as_str()) {
        return next.run(request).await;
    }
    match auth.session_of(request.headers()).await {
        Ok(Some(_)) => next.run(request).await,
        Ok(None) => unauthenticated(),
        Err(code) => Problem::new(code).into_response(),
    }
}

/// The 401 problem `unauthenticated`.
///
/// It sets no cookie. Only a successful login and a logout change the
/// session cookie: a late 401 for an old cookie can arrive after another
/// tab has logged in and set a new cookie, and a clearing cookie would
/// then remove the new, valid one. A dead cookie does no harm: the server
/// refuses it, the next login replaces it, and its `Max-Age` ends at the
/// absolute deadline of its session.
fn unauthenticated() -> Response {
    Problem::new(ProblemCode::Unauthenticated).into_response()
}

/// Returns the session of the request.
#[utoipa::path(
    get,
    path = "/session",
    operation_id = "getSession",
    tag = "session",
    responses(
        (status = 200, description = "The request has a valid session.", body = Session),
        (status = 401, description = "The request has no valid session, or it carries an agent token, which this route does not accept.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "The request body is larger than the limit.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "An unexpected error occurred.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The request took too long.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn get_session(Extract(auth): Extract<State>, headers: HeaderMap) -> Response {
    match auth.session_of(&headers).await {
        Ok(Some((deadlines, now))) => Json(Session::from_deadlines(deadlines, now)).into_response(),
        Ok(None) => unauthenticated(),
        Err(code) => Problem::new(code).into_response(),
    }
}

struct Issued {
    session: Session,
    header: axum::http::HeaderValue,
    evicted: bool,
}

fn issue(book: &mut Book, headers: &HeaderMap, now: Now) -> ledger::Result<Issued> {
    let created = book.issue(headers, now)?;
    let seconds = created.deadlines.max_age_seconds(now.mono);
    let header = match &book.cookie_key {
        Some(key) => key.set(&created.token, seconds),
        None => cookie::set_cookie(&created.token, seconds),
    };
    Ok(Issued {
        session: Session::from_deadlines(created.deadlines, now),
        header,
        evicted: created.removed.contains(&Removal::Evicted),
    })
}

/// Logs out: ends the session of the request and removes the cookie.
///
/// The response is 204 also without a session, so a repeated logout and a
/// logout after an expiry give the same result.
#[utoipa::path(
    delete,
    path = "/session",
    operation_id = "logout",
    tag = "session",
    responses(
        (status = 204, description = "The session ended. The response removes the session cookie.",
            headers(("Set-Cookie" = String, description = "A cookie that removes the session cookie."))),
        (status = 403, description = "The request did not come from the application origin.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "The request body is larger than the limit.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "An unexpected error occurred.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The request took too long.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn logout(Extract(auth): Extract<State>, headers: HeaderMap) -> Response {
    let ended = match auth.0.ledger.revoke(auth.0.clock.as_ref(), &headers).await {
        Ok(ended) => ended,
        Err(code) => return Problem::new(code).into_response(),
    };
    info!(
        reason = if ended { "session" } else { "no_session" },
        "logout"
    );
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(SET_COOKIE, cookie::clear_cookie());
    response
}

#[cfg(test)]
pub(crate) mod tests;
