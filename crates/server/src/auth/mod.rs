//! Web authentication. Only the listed ceremonies and session resource
//! run before authentication. Agent tokens cannot enter any of them.
//! ADR 0024 describes the transition from password to passkey sessions.

pub mod agent;
pub mod clock;
pub mod cookie;
mod ledger;
pub mod origin;
mod passkeys;
pub mod password;
pub mod recovery;
pub mod responses;
pub mod store;
#[cfg(feature = "test-server")]
pub mod test_routes;
pub mod throttle;
pub mod token;

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;

use axum::Json;
use axum::body::{Body, HttpBody as _};
use axum::extract::{FromRef, MatchedPath, Request, State as Extract};
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE, SET_COOKIE};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::Value;
use tracing::{info, warn};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use self::clock::{Clock, Now, SystemClock};
use self::ledger::{Book, Ledger};
use self::origin::PublicOrigin;
use self::password::{Argon2Verifier, StoredHash, Verification, Verifier};
use self::store::{Created, Deadlines, Removal, SessionLimits};
use self::throttle::{LoginThrottle, ThrottleLimits};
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

/// The largest login body in bytes.
pub const LOGIN_BODY_LIMIT: usize = 4 * 1024;

/// The configuration of the session API.
#[derive(Debug, Clone)]
pub struct Config {
    /// The Argon2id hash of the password, from `WEB_PASSWORD_HASH`.
    pub password_hash: Option<StoredHash>,
    /// Separate, least-privilege connection for the login records.
    pub database: Option<DatabaseOptions>,
    /// The public origin, from `WEB_PUBLIC_ORIGIN`.
    pub origin: PublicOrigin,
    /// The digest of the agent token, from the optional
    /// `WEB_AGENT_TOKEN_SHA256`. `None` turns agent access off.
    pub agent_token: Option<agent::TokenDigest>,
}

impl Config {
    /// Reads and validates `WEB_PASSWORD_HASH`, `WEB_PUBLIC_ORIGIN`, and
    /// the optional `WEB_AGENT_TOKEN_SHA256`. An error names the variable
    /// and a static reason, never the value.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] for a missing or invalid variable.
    pub fn from_vars(vars: &Vars<'_>) -> Result<Self, ConfigError> {
        let database = vars
            .get(AUTH_DATABASE_URL)
            .map(|value| {
                value
                    .to_str()
                    .and_then(|url| DatabaseOptions::with_schema(url, ledger::SCHEMA))
                    .ok_or(ConfigError::Invalid {
                        name: AUTH_DATABASE_URL,
                        reason: "expected a PostgreSQL URL",
                    })
            })
            .transpose()?;
        let hash = vars.get(password::HASH_VARIABLE);
        let password_hash = if database.is_some() && hash.is_none() {
            None
        } else {
            Some(StoredHash::from_variable(hash)?)
        };
        let origin = PublicOrigin::from_variable(vars.get(origin::ORIGIN_VARIABLE))?;
        let agent_token = agent::TokenDigest::from_variable(vars.get(agent::TOKEN_HASH_VARIABLE))?;
        Ok(Self {
            password_hash,
            database,
            origin,
            agent_token,
        })
    }
}

/// The state of the session API: one store, one throttle, and one
/// verifier for the process. Clones share them.
#[derive(Clone)]
pub struct State(Arc<Inner>);

struct Inner {
    origin: PublicOrigin,
    clock: Arc<dyn Clock>,
    ledger: Ledger,
    passkeys: Option<passkeys::Service>,
    throttle: LoginThrottle,
    verifier: Option<Arc<dyn Verifier>>,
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

/// The parts of a [`State`].
pub struct Parts {
    /// The public origin.
    pub origin: PublicOrigin,
    /// The clock of the rules.
    pub clock: Arc<dyn Clock>,
    /// The password check.
    pub verifier: Arc<dyn Verifier>,
    /// The session limits.
    pub sessions: SessionLimits,
    /// The throttle limits.
    pub throttle: ThrottleLimits,
    /// The digest of the agent token, or `None` for no agent access.
    pub agent: Option<agent::TokenDigest>,
}

impl State {
    /// The state of `serve`: the system clock, the Argon2id verifier, and
    /// the limits of the owner decision.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        Self::configured(config, Arc::new(SystemClock), false)
    }

    fn configured(config: &Config, clock: Arc<dyn Clock>, testing: bool) -> Self {
        let now = clock.now();
        let enabled = config.database.is_some() || testing;
        Self(Arc::new(Inner {
            origin: config.origin.clone(),
            // Never attach the test-only recovery endpoint to a real login store.
            ledger: Ledger::new(
                if testing {
                    None
                } else {
                    config.database.clone()
                },
                SessionLimits::OWNER,
            ),
            passkeys: enabled.then(|| passkeys::Service::new(&config.origin, now)),
            clock,
            throttle: LoginThrottle::new(ThrottleLimits::DEFAULT, now.mono),
            verifier: config
                .password_hash
                .clone()
                .map(|hash| Arc::new(Argon2Verifier::new(hash)) as Arc<dyn Verifier>),
            agent: config.agent_token.clone(),
            #[cfg(feature = "test-server")]
            test_clock: None,
            #[cfg(feature = "test-server")]
            test_stats: test_routes::Stats::default(),
        }))
    }

    /// The test adapters use the same paths with in-memory storage.
    #[must_use]
    pub fn from_parts(parts: Parts) -> Self {
        let now = parts.clock.now();
        Self(Arc::new(Inner {
            passkeys: Some(passkeys::Service::new(&parts.origin, now)),
            origin: parts.origin,
            ledger: Ledger::new(None, parts.sessions),
            throttle: LoginThrottle::new(parts.throttle, now.mono),
            clock: parts.clock,
            verifier: Some(parts.verifier),
            agent: parts.agent,
            #[cfg(feature = "test-server")]
            test_clock: None,
            #[cfg(feature = "test-server")]
            test_stats: test_routes::Stats::default(),
        }))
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
        let presented = cookie::presented(headers);
        let Some(token) = presented.token() else {
            return Ok(None);
        };
        self.0.ledger.touch(self.0.clock.as_ref(), token).await
    }
}

impl FromRef<AppState> for State {
    fn from_ref(state: &AppState) -> Self {
        state.auth.clone()
    }
}

/// The state of `serve-test` (feature `test-server`): the real verifier
/// with the hash of the configuration, the owner limits, and a clock that
/// the test-only route `POST /test-only/auth/advance` moves forward.
#[cfg(feature = "test-server")]
#[must_use]
pub fn test_state(config: &Config) -> State {
    let test_clock = Arc::new(clock::ShiftableClock::new(jiff::Timestamp::now()));
    let mut state = State::configured(config, test_clock.clone(), true);
    if let Some(inner) = Arc::get_mut(&mut state.0) {
        inner.test_clock = Some(test_clock);
    }
    state
}

/// The state of the unit tests of the router (`crate::app`).
#[cfg(test)]
pub(crate) fn unit_test_state() -> State {
    tests::state_with(Arc::new(tests::FakeVerifier::default()))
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

/// The body of `POST /api/v1/session`.
#[derive(Debug, ToSchema)]
#[expect(
    dead_code,
    reason = "the type documents the body; the handler parses the JSON value"
)]
pub struct LoginRequest {
    /// The password: 1 to 1024 bytes of UTF-8.
    #[schema(min_length = 1, max_length = 1024, format = Password)]
    password: String,
}

/// A password from a login body. It never reaches a log.
struct Password(String);

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password([redacted])")
    }
}

/// The routes of the session API.
#[must_use]
pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_session, login, logout))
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

/// Logs in with the password and starts a new session.
///
/// The response sets the session cookie. A session cookie of the request
/// ends first, so a login never keeps a token that the client chose.
#[utoipa::path(
    post,
    path = "/session",
    operation_id = "login",
    tag = "session",
    request_body(content = LoginRequest, content_type = "application/json"),
    responses(
        (status = 200, description = "The password is correct. The response sets the session cookie.", body = Session,
            headers(("Set-Cookie" = String, description = "The session cookie."))),
        (status = 400, description = "The body is not a valid login request, or the request carries more than one session cookie.", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Password sign-in is disabled.", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "The password is not correct, or the request carries an agent token, which this route does not accept.", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "The request did not come from the application origin.", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "The request body is larger than the limit.", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "The body is not JSON.", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "Too many login attempts. Retry-After tells when to try again.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "An unexpected error occurred.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "The request took too long.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn login(Extract(auth): Extract<State>, request: Request) -> Response {
    let Some(verifier) = auth.0.verifier.clone() else {
        return Problem::new(ProblemCode::NotFound).into_response();
    };
    let (parts, body) = request.into_parts();
    let headers = parts.headers;
    let password = match read_login(&headers, body).await {
        Ok(password) => password,
        Err(code) => {
            info!(reason = code.as_str(), "login_rejected");
            return Problem::new(code).into_response();
        }
    };
    let permit = match auth.0.throttle.admit(auth.now().mono) {
        Ok(permit) => permit,
        Err(refusal) => {
            info!(reason = refusal.reason(), "login_throttled");
            let problem = Problem::new(ProblemCode::LoginThrottled);
            let problem = match refusal.retry_after() {
                Some(retry) => problem.with_retry_after(retry),
                None => problem,
            };
            return problem.into_response();
        }
    };
    #[cfg(feature = "test-server")]
    auth.0.test_stats.count_verification();
    // The task owns the permit until the verification ends, also when the
    // client leaves and this future is dropped (web profile §9).
    let verification = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        verifier.verify(password.0.as_bytes())
    })
    .await;
    match verification {
        Ok(Verification::Match) => {
            let result = auth
                .0
                .ledger
                .change(auth.0.clock.as_ref(), |book, now| {
                    issue(book, &headers, now)
                })
                .await;
            match result {
                Ok((created, now)) => signed_in(&created, now),
                Err(code) => Problem::new(code).into_response(),
            }
        }
        Ok(Verification::Mismatch) => {
            info!(reason = "invalid_credentials", "login_failed");
            Problem::new(ProblemCode::InvalidCredentials).into_response()
        }
        Err(_) => {
            warn!(reason = "verification_task", "login_failed_internal");
            Problem::new(ProblemCode::InternalError).into_response()
        }
    }
}

fn issue(book: &mut Book, headers: &HeaderMap, now: Now) -> ledger::Result<(Created, Now)> {
    if let Some(token) = cookie::presented(headers).token() {
        book.sessions.remove(token);
    }
    book.sessions
        .create(now)
        .map(|created| (created, now))
        .map_err(|_| ProblemCode::InternalError)
}

fn signed_in(created: &Created, now: Now) -> Response {
    for removal in &created.removed {
        if *removal == Removal::Evicted {
            info!(reason = "limit", "session_evicted");
        }
    }
    info!("login_succeeded");
    let mut response = Json(Session::from_deadlines(created.deadlines, now)).into_response();
    response.headers_mut().insert(
        SET_COOKIE,
        cookie::set_cookie(&created.token, created.deadlines.max_age_seconds(now.mono)),
    );
    response
}

/// Checks the login request in this order: content type (before any read
/// of the body), declared length, the read of at most
/// [`LOGIN_BODY_LIMIT`] bytes (also for a body without `Content-Length`),
/// JSON form, password length. A failure costs no throttle token.
async fn read_login(headers: &HeaderMap, body: Body) -> Result<Password, ProblemCode> {
    if !is_json(headers) {
        return Err(ProblemCode::UnsupportedMediaType);
    }
    let declared_too_large = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|length| {
            usize::try_from(length).map_or(true, |length| length > LOGIN_BODY_LIMIT)
        });
    if declared_too_large {
        return Err(ProblemCode::PayloadTooLarge);
    }
    let body = read_limited(body, LOGIN_BODY_LIMIT).await?;
    // Decode through `Value`: a derived `Deserialize` would also accept a
    // JSON array in field order (web profile §2.3).
    let value: Value = serde_json::from_slice(&body).map_err(|_| ProblemCode::InvalidRequest)?;
    let Value::Object(object) = value else {
        return Err(ProblemCode::InvalidRequest);
    };
    if object.len() != 1 {
        return Err(ProblemCode::InvalidRequest);
    }
    match object.get("password") {
        Some(Value::String(password)) if password::PASSWORD_BYTES.contains(&password.len()) => {
            Ok(Password(password.clone()))
        }
        _ => Err(ProblemCode::InvalidRequest),
    }
}

/// Reads the body frame by frame and stops at the first byte above
/// `limit`, so the server never holds more than `limit` bytes of it. A
/// body above the limit is 413; a failed read is 400.
async fn read_limited(mut body: Body, limit: usize) -> Result<Vec<u8>, ProblemCode> {
    let mut bytes = Vec::new();
    loop {
        let frame = std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await;
        match frame {
            None => return Ok(bytes),
            Some(Err(_)) => return Err(ProblemCode::InvalidRequest),
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    if data.len() > limit.saturating_sub(bytes.len()) {
                        return Err(ProblemCode::PayloadTooLarge);
                    }
                    bytes.extend_from_slice(&data);
                }
            }
        }
    }
}

/// One `Content-Type` of `application/json`, with optional parameters.
fn is_json(headers: &HeaderMap) -> bool {
    let mut values = headers.get_all(CONTENT_TYPE).iter();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().is_ok_and(|text| {
            text.split(';')
                .next()
                .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
        }),
        _ => false,
    }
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
    let presented = cookie::presented(&headers);
    // The guard has refused a request with more than one session cookie,
    // so the request presents at most one token, and it ends here.
    let ended = if let Some(token) = presented.token() {
        let result = auth
            .0
            .ledger
            .change(auth.0.clock.as_ref(), |book, _| {
                if book.sessions.remove(token) {
                    Ok(())
                } else {
                    Err(ProblemCode::Unauthenticated)
                }
            })
            .await;
        match result {
            Ok(()) => true,
            Err(ProblemCode::Unauthenticated) => false,
            Err(code) => return Problem::new(code).into_response(),
        }
    } else {
        false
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
