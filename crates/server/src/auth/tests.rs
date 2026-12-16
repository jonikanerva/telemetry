//! HTTP tests of the session API and the guard: real requests through the
//! real router and middleware (`crate::app`), with `oneshot` and no
//! socket.
//!
//! Session limits and one-owner access follow ADR 0024. The router uses
//! the same signed login fixture as the PostgreSQL tests.

#[path = "../../tests/support/passkey.rs"]
pub(crate) mod passkey;
use passkey::ORIGIN;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, Request as HttpRequest, StatusCode};
use axum::routing::get;
use jiff::Timestamp;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::app::{AppState, build_with_api};
use crate::config::{StaticFiles, Version};
use crate::logging::capture;
use crate::problem::PROBLEM_CONTENT_TYPE;
use crate::test_support::TempDir;

const START: &str = "2026-11-27T10:00:00Z";
const DAY: Duration = Duration::from_hours(24);

fn start() -> Timestamp {
    START.parse().unwrap()
}

pub(crate) fn state() -> State {
    State::from_parts(Parts {
        origin: PublicOrigin::parse(ORIGIN).unwrap(),
        clock: Arc::new(clock::ShiftableClock::new(start())),
        sessions: SessionLimits::OWNER,
        agent: None,
    })
}

#[derive(Debug)]
struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    fn problem(&self, code: ProblemCode) -> Value {
        assert_eq!(
            self.status,
            code.status(),
            "{}",
            String::from_utf8_lossy(&self.body)
        );
        assert_eq!(self.headers[CONTENT_TYPE], PROBLEM_CONTENT_TYPE);
        assert_eq!(self.headers[CACHE_CONTROL], "no-store");
        let body = self.json();
        assert_eq!(body["code"], code.as_str());
        body
    }

    fn set_cookie(&self) -> Option<&str> {
        self.headers
            .get(SET_COOKIE)
            .map(|value| value.to_str().unwrap())
    }

    /// The `name=value` pair of the new session cookie.
    fn session_pair(&self) -> String {
        let cookie = self.set_cookie().expect("a session cookie");
        cookie.split(';').next().unwrap().to_owned()
    }
}

struct App {
    _dir: TempDir,
    router: Router,
    battery_calls: Arc<AtomicUsize>,
}

impl App {
    fn new() -> Self {
        let state = state();
        let dir = TempDir::new();
        dir.write(
            "index.html",
            b"<meta name=\"telemetry-version\" content=\"__TELEMETRY_VERSION__\">",
        );
        dir.write("assets/app.js", b"x");
        let static_files = StaticFiles::load(dir.path()).unwrap();
        let (battery, consumption, snapshot, calendar) = crate::battery::unit_test_state();
        let app_state = AppState::new(
            Version::unknown(),
            state,
            battery,
            consumption,
            snapshot,
            calendar,
        );
        // The production assembly (`app::build_with_api` with the routes of
        // the contract), with a counting route at the mount point of the
        // battery API, where slice S3 mounts `battery::router()`.
        let battery_calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&battery_calls);
        let slice = utoipa_axum::router::OpenApiRouter::new().route(
            "/battery",
            get(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                async { "data" }
            })
            .post(|| async { "changed" }),
        );
        let api = crate::openapi::documented_router_with(slice);
        let router = build_with_api(app_state, &static_files, Router::new(), api);
        Self {
            _dir: dir,
            router,
            battery_calls,
        }
    }

    async fn call(&self, request: HttpRequest<Body>) -> Reply {
        Self::reply(self.router.clone().oneshot(request).await.unwrap()).await
    }

    async fn reply(response: Response) -> Reply {
        let status = response.status();
        let headers = response.headers().clone();
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        Reply {
            status,
            headers,
            body,
        }
    }

    async fn login_with(&self, cookie: Option<&str>) -> Reply {
        Self::reply(passkey::login(&self.router, cookie.unwrap_or_default()).await).await
    }

    async fn login(&self) -> String {
        passkey::login_cookie(&self.router, "").await
    }

    async fn session(&self, cookie: Option<&str>) -> Reply {
        self.call(with_cookie(get_request("/api/v1/session"), cookie))
            .await
    }

    async fn logout(&self, cookie: Option<&str>) -> Reply {
        let mut request = HttpRequest::builder()
            .method("DELETE")
            .uri("/api/v1/session")
            .header("origin", ORIGIN)
            .body(Body::empty())
            .unwrap();
        if let Some(cookie) = cookie {
            request
                .headers_mut()
                .insert(COOKIE, cookie.parse().unwrap());
        }
        self.call(request).await
    }
}

fn get_request(uri: &str) -> HttpRequest<Body> {
    HttpRequest::builder().uri(uri).body(Body::empty()).unwrap()
}

fn with_cookie(mut request: HttpRequest<Body>, cookie: Option<&str>) -> HttpRequest<Body> {
    if let Some(cookie) = cookie {
        request
            .headers_mut()
            .insert(COOKIE, cookie.parse().unwrap());
    }
    request
}

fn start_request() -> HttpRequest<Body> {
    HttpRequest::builder()
        .method("POST")
        .uri("/api/v1/passkey/start")
        .header("origin", ORIGIN)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap()
}

fn instant(value: &Value) -> Timestamp {
    value.as_str().unwrap().parse().unwrap()
}

// ---- Login, session, and the cookie ----------------------------------

#[tokio::test(start_paused = true)]
async fn a_request_without_a_session_gets_401_unauthenticated() {
    let app = App::new();
    let reply = app.session(None).await;
    reply.problem(ProblemCode::Unauthenticated);
    // Without a presented cookie the response sets none.
    assert_eq!(reply.set_cookie(), None);
}

#[tokio::test(start_paused = true)]
async fn a_correct_login_sets_the_host_cookie_and_returns_the_deadlines() {
    let app = App::new();
    let reply = app.login_with(None).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.headers[CONTENT_TYPE], "application/json");
    assert_eq!(reply.headers[CACHE_CONTROL], "no-store");
    let cookie = reply.set_cookie().unwrap();
    let (pair, attributes) = cookie.split_once("; ").unwrap();
    let (name, value) = pair.split_once('=').unwrap();
    assert_eq!(name, "__Host-telemetry_session");
    assert_eq!(value.len(), 64);
    assert!(
        value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    );
    assert_eq!(
        attributes,
        "Max-Age=7776000; Path=/; Secure; HttpOnly; SameSite=Strict"
    );
    let result = reply.json();
    assert_eq!(result["outcome"], "signed_in");
    let body = &result["session"];
    assert_eq!(
        instant(&body["expires_at"]),
        start().checked_add(90 * DAY).unwrap()
    );
    assert_eq!(
        instant(&body["idle_expires_at"]),
        start().checked_add(30 * DAY).unwrap()
    );
    assert_eq!(body.as_object().unwrap().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_session_cookie_gives_the_session_and_slides_the_idle_time() {
    let app = App::new();
    let cookie = app.login().await;
    tokio::time::advance(DAY).await;
    let reply = app.session(Some(&cookie)).await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = reply.json();
    // The absolute end stays; the idle end moves with the use.
    assert_eq!(
        instant(&body["expires_at"]),
        start().checked_add(90 * DAY).unwrap()
    );
    assert_eq!(
        instant(&body["idle_expires_at"]),
        start().checked_add(31 * DAY).unwrap()
    );
    // Reading the session sets no new cookie.
    assert_eq!(reply.set_cookie(), None);
}

#[tokio::test(start_paused = true)]
async fn password_login_is_gone_and_cannot_replace_a_live_session() {
    let app = App::new();
    let cookie = app.login().await;
    let request = HttpRequest::post("/api/v1/session")
        .header("origin", ORIGIN)
        .header(CONTENT_TYPE, "application/json")
        .header(COOKIE, &cookie)
        .body(Body::from(r#"{"password":"retired"}"#))
        .unwrap();
    let reply = app.call(request).await;
    reply.problem(ProblemCode::MethodNotAllowed);
    assert_eq!(reply.set_cookie(), None);
    assert_eq!(app.session(Some(&cookie)).await.status, StatusCode::OK);
}

#[tokio::test(start_paused = true)]
async fn a_login_ends_the_presented_session_and_never_reuses_its_token() {
    let app = App::new();
    let first = app.login().await;
    let second_reply = app.login_with(Some(&first)).await;
    let second = second_reply.session_pair();
    assert_ne!(first, second);
    app.session(Some(&first))
        .await
        .problem(ProblemCode::Unauthenticated);
    assert_eq!(app.session(Some(&second)).await.status, StatusCode::OK);
}

#[tokio::test(start_paused = true)]
async fn a_login_never_takes_a_token_that_the_client_chose() {
    let app = App::new();
    let chosen = format!("__Host-telemetry_session={}", "ab".repeat(32));
    let reply = app.login_with(Some(&chosen)).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_ne!(reply.session_pair(), chosen);
    app.session(Some(&chosen))
        .await
        .problem(ProblemCode::Unauthenticated);
}

#[tokio::test(start_paused = true)]
async fn a_failed_login_keeps_the_presented_session() {
    let app = App::new();
    let cookie = app.login().await;
    let request = HttpRequest::post("/api/v1/passkey/finish")
        .header("origin", ORIGIN)
        .header(CONTENT_TYPE, "application/json")
        .header(COOKIE, &cookie)
        .body(Body::from(
            json!({"ticket":"00".repeat(32),"credential":"{}"}).to_string(),
        ))
        .unwrap();
    let reply = app.call(request).await;
    reply.problem(ProblemCode::InvalidCredentials);
    assert_eq!(reply.set_cookie(), None);
    assert_eq!(app.session(Some(&cookie)).await.status, StatusCode::OK);
}

// ---- Logout, expiry, restart, and the bound ----------------------------

#[tokio::test(start_paused = true)]
async fn logout_ends_the_session_and_removes_the_cookie() {
    let app = App::new();
    let cookie = app.login().await;
    let reply = app.logout(Some(&cookie)).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(
        reply.set_cookie(),
        Some("__Host-telemetry_session=; Max-Age=0; Path=/; Secure; HttpOnly; SameSite=Strict")
    );
    // A stolen copy of the cookie stops working.
    let after = app.session(Some(&cookie)).await;
    after.problem(ProblemCode::Unauthenticated);
    // A 401 changes no cookie (see `a_late_401_never_removes_a_new_cookie`).
    assert_eq!(after.set_cookie(), None);
}

#[tokio::test(start_paused = true)]
async fn logout_without_a_session_is_204_too() {
    let app = App::new();
    let reply = app.logout(None).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert!(reply.set_cookie().unwrap().contains("Max-Age=0"));
}

#[tokio::test(start_paused = true)]
async fn logout_ends_only_its_own_session() {
    let app = App::new();
    let phone = app.login().await;
    let desktop = app.login().await;
    app.logout(Some(&phone)).await;
    assert_eq!(app.session(Some(&desktop)).await.status, StatusCode::OK);
}

#[tokio::test(start_paused = true)]
async fn an_unused_session_ends_after_thirty_days() {
    let app = App::new();
    let cookie = app.login().await;
    tokio::time::advance((30 * DAY).checked_sub(Duration::from_secs(1)).unwrap()).await;
    assert_eq!(app.session(Some(&cookie)).await.status, StatusCode::OK);
    tokio::time::advance(30 * DAY).await;
    let reply = app.session(Some(&cookie)).await;
    reply.problem(ProblemCode::Unauthenticated);
    assert_eq!(reply.set_cookie(), None);
}

/// Two tabs share one cookie store. Tab A sends a request with the old
/// cookie; before its answer arrives, tab B logs in and the browser stores
/// the new cookie. The late 401 of tab A must not remove the new cookie,
/// so a 401 sets no cookie at all; only a login and a logout do.
#[tokio::test(start_paused = true)]
async fn a_late_401_never_removes_a_new_cookie() {
    let app = App::new();
    let old = app.login().await;
    app.logout(Some(&old)).await;
    // Tab B logs in (it presents the old cookie, which is dead).
    let new = app.login_with(Some(&old)).await.session_pair();
    // The late answers to tab A, for the session read and for a protected
    // route, carry no Set-Cookie.
    let late_session = app.session(Some(&old)).await;
    late_session.problem(ProblemCode::Unauthenticated);
    assert_eq!(late_session.set_cookie(), None);
    let late_route = app
        .call(with_cookie(get_request("/api/v1/battery"), Some(&old)))
        .await;
    late_route.problem(ProblemCode::Unauthenticated);
    assert_eq!(late_route.set_cookie(), None);
    assert_eq!(app.session(Some(&new)).await.status, StatusCode::OK);
}

#[tokio::test(start_paused = true)]
async fn every_session_endpoint_refuses_two_session_cookies() {
    let app = App::new();
    let live = app.login().await;
    let other = format!("__Host-telemetry_session={}", "ef".repeat(32));
    let malformed = "__Host-telemetry_session=x".to_owned();
    for second in [&other, &malformed, &live] {
        let two = format!("{live}; {second}");
        app.session(Some(&two))
            .await
            .problem(ProblemCode::InvalidRequest);
        let reply = app.logout(Some(&two)).await;
        reply.problem(ProblemCode::InvalidRequest);
        assert_eq!(reply.set_cookie(), None);
        let mut login = start_request();
        login.headers_mut().insert(COOKIE, two.parse().unwrap());
        app.call(login).await.problem(ProblemCode::InvalidRequest);
    }
    assert_eq!(app.session(Some(&live)).await.status, StatusCode::OK);
    // In two Cookie headers too.
    let request = HttpRequest::builder()
        .uri("/api/v1/session")
        .header(COOKIE, &live)
        .header(COOKIE, &other)
        .body(Body::empty())
        .unwrap();
    app.call(request).await.problem(ProblemCode::InvalidRequest);
}

#[tokio::test(start_paused = true)]
async fn a_session_in_use_ends_ninety_days_after_the_login() {
    let app = App::new();
    let cookie = app.login().await;
    for day in 1..=5 {
        tokio::time::advance(18 * DAY).await;
        let reply = app.session(Some(&cookie)).await;
        if day == 5 {
            reply.problem(ProblemCode::Unauthenticated);
        } else {
            assert_eq!(reply.status, StatusCode::OK);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn independent_memory_stores_share_no_sessions() {
    let before = App::new();
    let cookie = before.login().await;
    let after = App::new();
    after
        .session(Some(&cookie))
        .await
        .problem(ProblemCode::Unauthenticated);
}

#[tokio::test(start_paused = true)]
async fn the_ninth_login_ends_the_oldest_of_eight_sessions() {
    let app = App::new();
    let mut cookies = Vec::new();
    for _ in 0..9 {
        cookies.push(app.login().await);
        tokio::time::advance(Duration::from_secs(1)).await;
    }
    app.session(Some(&cookies[0]))
        .await
        .problem(ProblemCode::Unauthenticated);
    for cookie in &cookies[1..] {
        assert_eq!(app.session(Some(cookie)).await.status, StatusCode::OK);
    }
}

// ---- CSRF ---------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_cross_origin_login_is_refused_before_any_verification() {
    let app = App::new();
    for origin in [Some("https://evil.example"), Some("null"), None] {
        let mut request = start_request();
        request.headers_mut().remove("origin");
        if let Some(origin) = origin {
            request
                .headers_mut()
                .insert("origin", origin.parse().unwrap());
        }
        let reply = app.call(request).await;
        reply.problem(ProblemCode::ForbiddenOrigin);
        assert_eq!(reply.set_cookie(), None, "{origin:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_same_origin_login_without_origin_passes_on_fetch_metadata() {
    let app = App::new();
    let mut request = start_request();
    request.headers_mut().remove("origin");
    request
        .headers_mut()
        .insert("sec-fetch-site", "same-origin".parse().unwrap());
    assert_eq!(app.call(request).await.status, StatusCode::OK);
    let mut cross = start_request();
    cross.headers_mut().remove("origin");
    cross
        .headers_mut()
        .insert("sec-fetch-site", "cross-site".parse().unwrap());
    app.call(cross).await.problem(ProblemCode::ForbiddenOrigin);
}

#[tokio::test(start_paused = true)]
async fn a_cross_origin_logout_keeps_the_session() {
    let app = App::new();
    let cookie = app.login().await;
    let request = HttpRequest::builder()
        .method("DELETE")
        .uri("/api/v1/session")
        .header("origin", "https://evil.example")
        .header(COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    let reply = app.call(request).await;
    reply.problem(ProblemCode::ForbiddenOrigin);
    assert_eq!(reply.set_cookie(), None);
    assert_eq!(app.session(Some(&cookie)).await.status, StatusCode::OK);
}

// ---- Request shape --------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn malformed_and_oversized_passkey_requests_do_not_issue_a_session() {
    let app = App::new();
    for (body, expected) in [
        ("{".to_owned(), ProblemCode::InvalidRequest),
        (
            "x".repeat(crate::app::BODY_LIMIT_BYTES + 1),
            ProblemCode::PayloadTooLarge,
        ),
    ] {
        let mut request = start_request();
        *request.body_mut() = Body::from(body);
        let reply = app.call(request).await;
        reply.problem(expected);
        assert!(reply.set_cookie().is_none());
    }
    let mut request = start_request();
    request.headers_mut().remove(CONTENT_TYPE);
    app.call(request)
        .await
        .problem(ProblemCode::UnsupportedMediaType);
}

#[tokio::test(start_paused = true)]
async fn the_guard_runs_before_a_handler_at_the_battery_mount_point() {
    // `App` is the production router assembly with a counting route where
    // the battery API mounts; this test does not install the guard itself.
    let app = App::new();
    let calls = || app.battery_calls.load(Ordering::SeqCst);

    app.call(get_request("/api/v1/battery"))
        .await
        .problem(ProblemCode::Unauthenticated);
    let unknown = format!("__Host-telemetry_session={}", "cd".repeat(32));
    let reply = app
        .call(with_cookie(get_request("/api/v1/battery"), Some(&unknown)))
        .await;
    reply.problem(ProblemCode::Unauthenticated);
    assert_eq!(reply.set_cookie(), None);
    assert_eq!(calls(), 0);

    let cookie = app.login().await;
    let reply = app
        .call(with_cookie(get_request("/api/v1/battery"), Some(&cookie)))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(calls(), 1);

    // A state-changing request needs the origin also with a session.
    let post = HttpRequest::builder()
        .method("POST")
        .uri("/api/v1/battery")
        .header(COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    app.call(post).await.problem(ProblemCode::ForbiddenOrigin);

    // Two session cookies are refused before any lookup, also when one of
    // them is valid.
    let two = format!("{cookie}; {unknown}");
    app.call(with_cookie(get_request("/api/v1/battery"), Some(&two)))
        .await
        .problem(ProblemCode::InvalidRequest);
    assert_eq!(calls(), 1);

    // After logout the same cookie is refused again.
    app.logout(Some(&cookie)).await;
    app.call(with_cookie(get_request("/api/v1/battery"), Some(&cookie)))
        .await
        .problem(ProblemCode::Unauthenticated);
    assert_eq!(calls(), 1);
}

#[tokio::test(start_paused = true)]
async fn every_documented_api_route_outside_the_public_list_needs_a_session() {
    let app = App::new();
    let document = crate::openapi::documented_router().into_openapi();
    let mut public = Vec::new();
    let mut protected = 0_usize;
    for (path, item) in &document.paths.paths {
        let methods = [
            ("GET", item.get.is_some()),
            ("POST", item.post.is_some()),
            ("PUT", item.put.is_some()),
            ("PATCH", item.patch.is_some()),
            ("DELETE", item.delete.is_some()),
        ];
        if PUBLIC_ROUTES.contains(&path.as_str()) {
            public.push(path.clone());
            continue;
        }
        protected += 1;
        for (method, present) in methods {
            if !present {
                continue;
            }
            let request = HttpRequest::builder()
                .method(method)
                .uri(path.as_str())
                .header("origin", ORIGIN)
                .body(Body::empty())
                .unwrap();
            app.call(request)
                .await
                .problem(ProblemCode::Unauthenticated);
        }
    }
    public.sort();
    assert_eq!(
        public,
        [
            "/api/v1/pair",
            "/api/v1/pair/poll",
            "/api/v1/passkey/finish",
            "/api/v1/passkey/recover",
            "/api/v1/passkey/register",
            "/api/v1/passkey/start",
            "/api/v1/session",
            "/health"
        ]
    );
    // The loop above checks each private route of the contract, also
    // `/api/v1/battery`. The requests go to the counting route at the
    // battery mount point of the production assembly (`App`). Each route
    // of the battery API is private, so the walk must check at least as
    // many protected routes as the battery router has.
    let battery_routes = crate::battery::router().into_openapi().paths.paths.len();
    assert!(
        protected >= battery_routes,
        "{protected} protected routes, {battery_routes} battery routes"
    );
}

#[tokio::test(start_paused = true)]
async fn health_and_unknown_api_paths_keep_their_responses() {
    let app = App::new();
    assert_eq!(
        app.call(get_request("/health")).await.status,
        StatusCode::OK
    );
    app.call(get_request("/api/v1/no-such-route"))
        .await
        .problem(ProblemCode::NotFound);
}

// ---- Logs and error bodies ------------------------------------------------

#[tokio::test(start_paused = true)]
async fn no_cookie_or_token_reaches_a_log_or_a_body() {
    let (capture, _guard) = capture::install();
    let app = App::new();
    let cookie = app.login().await;
    let token = cookie.split_once('=').unwrap().1.to_owned();
    app.session(Some(&cookie)).await;
    app.logout(Some(&cookie)).await;
    let mut request = with_cookie(start_request(), Some(&cookie));
    request
        .headers_mut()
        .insert("origin", "https://evil.example".parse().unwrap());
    let refused = app.call(request).await;

    let logs = capture.text();
    assert!(!logs.contains(&token));
    assert!(!String::from_utf8_lossy(&refused.body).contains(&token));
    let events: Vec<String> = capture
        .objects()
        .iter()
        .filter_map(|event| event["message"].as_str().map(str::to_owned))
        .collect();
    for expected in ["login_succeeded", "logout", "request_refused"] {
        assert!(
            events.iter().any(|event| event == expected),
            "{expected}: {events:?}"
        );
    }
    for object in capture.objects() {
        for (key, _) in object.as_object().unwrap() {
            assert!(
                crate::logging::ALLOWED_FIELDS.contains(&key.as_str())
                    || crate::logging::RESERVED_KEYS.contains(&key.as_str()),
                "unexpected log field {key}"
            );
        }
    }
}

#[test]
fn debug_of_the_state_and_the_config_shows_no_secret() {
    let config = Config {
        database: DatabaseOptions::with_schema(
            "postgres://user:fixture@localhost/db",
            ledger::SCHEMA,
        )
        .unwrap(),
        origin: PublicOrigin::parse(ORIGIN).unwrap(),
        // The digest of 32 zero bytes starts with `66687aad`
        // (`head -c 32 /dev/zero | shasum -a 256`).
        agent_token: Some(crate::auth::agent::digest_of_hex(&"00".repeat(32))),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let state = runtime.block_on(async { State::new(&config) });
    for text in [format!("{config:?}"), format!("{state:?}")] {
        assert!(!text.contains("fixture"), "{text}");
        assert!(!text.contains("66687aad"), "{text}");
        assert!(text.contains("TokenDigest([redacted])"), "{text}");
    }
}

// ---- Configuration -----------------------------------------------------------

#[test]
fn the_configuration_reads_and_checks_both_variables() {
    use std::collections::HashMap;
    use std::ffi::OsString;

    let url = "postgresql://test@localhost/test";
    let read = |pairs: &[(&str, &str)]| {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(*value)))
            .collect();
        let lookup = move |name: &str| map.get(name).cloned();
        crate::config::with_vars(&lookup, Config::from_vars)
    };
    assert!(
        read(&[
            ("WEB_AUTH_DATABASE_URL", url),
            ("WEB_PUBLIC_ORIGIN", ORIGIN)
        ])
        .is_ok()
    );
    assert_eq!(
        read(&[("WEB_PUBLIC_ORIGIN", ORIGIN)]).unwrap_err(),
        ConfigError::Missing {
            name: "WEB_AUTH_DATABASE_URL"
        }
    );
    assert_eq!(
        read(&[("WEB_AUTH_DATABASE_URL", url)]).unwrap_err(),
        ConfigError::Missing {
            name: "WEB_PUBLIC_ORIGIN"
        }
    );
    assert_eq!(
        read(&[
            ("WEB_AUTH_DATABASE_URL", "invalid url"),
            ("WEB_PUBLIC_ORIGIN", ORIGIN)
        ])
        .unwrap_err()
        .name(),
        "WEB_AUTH_DATABASE_URL"
    );
    assert_eq!(
        read(&[
            ("WEB_AUTH_DATABASE_URL", url),
            ("WEB_PUBLIC_ORIGIN", "https://x.example/")
        ])
        .unwrap_err()
        .name(),
        "WEB_PUBLIC_ORIGIN"
    );
}

// ---- The contract -------------------------------------------------------------

fn committed_contract() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../contract/openapi.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Checks a body against a component schema: required keys, no other
/// keys, and each string against the pattern of its `$ref` schema.
fn assert_session_schema(contract: &Value, body: &Value) {
    let schemas = &contract["components"]["schemas"];
    let schema = &schemas["Session"];
    let object = body.as_object().unwrap();
    let mut required: Vec<&str> = schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    required.sort_unstable();
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, required);
    for (key, value) in object {
        let property = &schema["properties"][key];
        let target = property["$ref"].as_str().map_or(property, |reference| {
            &schemas[reference.trim_start_matches("#/components/schemas/")]
        });
        assert_eq!(target["type"], "string", "{key}");
        assert_eq!(target["format"], "date-time", "{key}");
        let text = value.as_str().unwrap();
        // The pattern of `wire::Instant`: digits, `T`, and `Z`.
        assert!(text.ends_with('Z') && text.len() >= 20, "{key}: {text}");
    }
}

#[tokio::test(start_paused = true)]
async fn session_responses_match_the_contract() {
    let contract = committed_contract();
    let operations = &contract["paths"]["/api/v1/session"];
    let app = App::new();

    let login = app.login_with(None).await;
    assert!(operations.get("post").is_none());
    assert!(
        contract["components"]["schemas"]
            .get("LoginRequest")
            .is_none()
    );
    assert_session_schema(&contract, &login.json()["session"]);
    let cookie = login.session_pair();
    let read = app.session(Some(&cookie)).await;
    assert!(operations["get"]["responses"]["200"].is_object());
    assert_session_schema(&contract, &read.json());

    let mut problems = vec![("get", app.session(None).await)];
    // The guard answers of each session operation: two session cookies
    // (400) and, for DELETE, another origin (403).
    let two = format!("{cookie}; __Host-telemetry_session={}", "ef".repeat(32));
    let two_cookie_get = app.session(Some(&two)).await;
    let two_cookie_delete = app.logout(Some(&two)).await;
    for reply in [&two_cookie_get, &two_cookie_delete] {
        reply.problem(ProblemCode::InvalidRequest);
    }
    problems.push(("get", two_cookie_get));
    problems.push(("delete", two_cookie_delete));
    problems.push(("delete", {
        let request = HttpRequest::builder()
            .method("DELETE")
            .uri("/api/v1/session")
            .header("origin", "https://evil.example")
            .body(Body::empty())
            .unwrap();
        app.call(request).await
    }));
    let mut seen = std::collections::BTreeSet::new();
    for (method, reply) in &problems {
        let status = reply.status.as_u16().to_string();
        let declared = &operations[*method]["responses"][&status];
        assert_eq!(
            declared["content"][PROBLEM_CONTENT_TYPE]["schema"]["$ref"],
            "#/components/schemas/Problem",
            "{method} {status}"
        );
        assert_eq!(reply.headers[CONTENT_TYPE], PROBLEM_CONTENT_TYPE);
        seen.insert(format!("{method} {status}"));
    }
    for expected in ["get 400", "get 401", "delete 400", "delete 403"] {
        assert!(seen.contains(expected), "{expected}: {seen:?}");
    }

    let logout = app.logout(Some(&cookie)).await;
    assert_eq!(logout.status, StatusCode::NO_CONTENT);
    assert!(operations["delete"]["responses"]["204"].is_object());
    assert!(logout.body.is_empty());
}

mod agent;

#[tokio::test]
async fn passkey_requests_enforce_origin_and_keep_errors_private() {
    let app = App::new();
    for route in [
        "pair",
        "pair/poll",
        "passkey/start",
        "passkey/finish",
        "passkey/recover",
        "passkey/register",
        "security/start",
    ] {
        let request = HttpRequest::builder()
            .method("POST")
            .uri(format!("/api/v1/{route}"))
            .header("origin", "https://elsewhere.test")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap();
        app.call(request)
            .await
            .problem(ProblemCode::ForbiddenOrigin);
    }
    let marker = "df".repeat(32);
    let request = HttpRequest::builder()
        .method("POST")
        .uri("/api/v1/passkey/recover")
        .header("origin", ORIGIN)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"code": marker, "name":"untrusted label"}).to_string(),
        ))
        .unwrap();
    let (capture, guard) = capture::install();
    let reply = app.call(request).await;
    drop(guard);
    reply.problem(ProblemCode::InvalidCredentials);
    assert!(reply.set_cookie().is_none());
    let log = capture.text();
    for text in [log.as_str(), std::str::from_utf8(&reply.body).unwrap()] {
        assert!(!text.contains(&marker));
        assert!(!text.contains("untrusted label"));
    }
}

#[tokio::test(start_paused = true)]
async fn login_challenges_are_user_verified_private_single_use_and_bounded() {
    let app = App::new();
    let send = |path: &'static str, body: Value| {
        let request = HttpRequest::builder()
            .method("POST")
            .uri(path)
            .header("origin", ORIGIN)
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        app.call(request)
    };
    let challenge = send("/api/v1/passkey/start", json!({})).await;
    assert_eq!(challenge.headers[CACHE_CONTROL], "no-store");
    let body = challenge.json();
    let options: Value = serde_json::from_str(body["options"].as_str().unwrap()).unwrap();
    assert_eq!(options["rpId"], "telemetry.test");
    assert_eq!(options["userVerification"], "required");
    assert!(options["allowCredentials"].is_null() || options["allowCredentials"] == json!([]));
    let answer = json!({"ticket":body["ticket"],"credential":"{}"});
    send("/api/v1/passkey/finish", answer.clone())
        .await
        .problem(ProblemCode::InvalidRequest);
    send("/api/v1/passkey/finish", answer)
        .await
        .problem(ProblemCode::InvalidCredentials);
    for _ in 1..16 {
        let reply = send("/api/v1/passkey/start", json!({})).await;
        assert_eq!(reply.status, StatusCode::OK);
    }
    send("/api/v1/passkey/start", json!({}))
        .await
        .problem(ProblemCode::LoginThrottled);
    tokio::time::advance(Duration::from_mins(2)).await;
    let fresh = send("/api/v1/passkey/start", json!({})).await.json();
    tokio::time::advance(Duration::from_mins(2)).await;
    send(
        "/api/v1/passkey/finish",
        json!({"ticket":fresh["ticket"],"credential":"{}"}),
    )
    .await
    .problem(ProblemCode::InvalidCredentials);
}
