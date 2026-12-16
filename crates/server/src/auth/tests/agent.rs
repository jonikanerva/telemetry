//! HTTP tests of the agent token (ADR 0020): real requests through the
//! production router assembly, with sources that count their calls.
//!
//! The expected results come from the criteria of issue #69: a valid
//! token reads the three allowlisted `GET` routes; no token, a wrong
//! token, or a rotated token gets 401 in the problem format; the token
//! cannot start a session, call another method, or reach another route,
//! also a route that a later change adds; the token never reaches a log;
//! and the browser login does not change.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::super::agent::{TokenDigest, digest_of_hex};
use super::super::clock::ShiftableClock;
use super::super::origin::PublicOrigin;
use super::super::store::SessionLimits;
use super::super::throttle::ThrottleLimits;
use super::super::{Parts, State};
use super::{FakeVerifier, ORIGIN, PASSWORD, start};
use crate::app::{AppState, build_with_api};
use crate::battery::source::{BatterySource, SnapshotFuture, SourceRequest};
use crate::config::{StaticFiles, Version};
use crate::consumption::{ConsumptionFuture, ConsumptionSource};
use crate::logging::capture;
use crate::problem::PROBLEM_CONTENT_TYPE;
use crate::snapshot::{RowsFuture, SnapshotSource};
use crate::test_support::TempDir;

/// The token of the tests. Not a real token.
const TOKEN: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
/// A second token: the token before a rotation, or a wrong token.
const OTHER: &str = "a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5";

/// The three routes of the allowlist, with a valid query.
const ROUTES: [&str; 3] = [
    "/api/v1/snapshot",
    "/api/v1/battery?range=24h",
    "/api/v1/consumption?range=7d",
];

/// A source that answers with data and counts calls.
#[derive(Debug, Default)]
struct Counting {
    calls: AtomicUsize,
}

impl BatterySource for Counting {
    fn history<'a>(
        &'a self,
        request: &'a SourceRequest,
    ) -> SnapshotFuture<'a, crate::battery::history::Rows> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let report = crate::battery::tests::one_vehicle_snapshot(request.key);
        Box::pin(async move {
            Ok(crate::battery::history::Rows {
                report,
                extra: crate::battery::history::ExtraSeries::default(),
                parking: telemetry_web_domain::battery::Limited::default(),
            })
        })
    }

    fn snapshot<'a>(&'a self, request: &'a SourceRequest) -> SnapshotFuture<'a> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let snapshot = crate::battery::tests::one_vehicle_snapshot(request.key);
        Box::pin(async move { Ok(snapshot) })
    }
}

impl ConsumptionSource for Counting {
    fn consumption<'a>(&'a self, request: &'a SourceRequest) -> ConsumptionFuture<'a> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let snapshot = crate::consumption::tests::snapshot(request.key);
        Box::pin(async move { Ok(snapshot) })
    }
}

impl crate::calendar::CalendarSource for Counting {
    fn route<'a>(
        &'a self,
        query: &'a crate::calendar::drive::DriveQuery,
        _: Option<&'a str>,
    ) -> crate::calendar::CalendarFuture<'a, crate::calendar::route::DriveRoute> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            crate::calendar::route::view(
                std::iter::once((query.start.timestamp(), Some((10.0, 20.0)))),
                &telemetry_web_domain::battery::EventSnapshot::default(),
            )
        })
    }

    fn tad<'a>(
        &'a self,
        request: &'a crate::calendar::Request,
    ) -> crate::calendar::CalendarFuture<'a, crate::calendar::tad::Rows> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let period = request.period("2026-03-30T12:00:00Z".parse().unwrap())?;
            crate::calendar::tad::Rows::empty(
                &period,
                telemetry_web_domain::battery::VehicleCount::None,
            )
        })
    }

    fn charging<'a>(
        &'a self,
        request: &'a crate::calendar::Request,
    ) -> crate::calendar::CalendarFuture<'a, crate::calendar::charging::Rows> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let period = request.period("2026-03-30T12:00:00Z".parse().unwrap())?;
            crate::calendar::charging::Rows::empty(
                &period,
                telemetry_web_domain::battery::VehicleCount::None,
            )
        })
    }

    fn since_charge<'a>(
        &'a self,
        request: &'a crate::calendar::Request,
    ) -> crate::calendar::CalendarFuture<'a, crate::calendar::since_charge::Rows> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let period = request.period("2026-03-30T12:00:00Z".parse().unwrap())?;
            crate::calendar::since_charge::Rows::empty(
                &period,
                telemetry_web_domain::battery::VehicleCount::None,
            )
        })
    }

    fn drive<'a>(
        &'a self,
        query: &'a crate::calendar::drive::DriveQuery,
        _: Option<&'a str>,
    ) -> crate::calendar::drive::DriveFuture<'a> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            use telemetry_web_domain::inspection::{Detail, Window};
            let (from, _) = query.bounds("2026-03-30T12:00:00Z".parse().unwrap())?;
            let window = Window {
                from: from + jiff::SignedDuration::from_secs(1800),
                start: query.start.timestamp(),
                end: query.end.timestamp(),
            };
            crate::calendar::drive::view(
                window,
                &Detail::default(),
                false,
                &telemetry_web_domain::battery::EventSnapshot::default(),
            )
        })
    }

    fn calendar<'a>(
        &'a self,
        request: &'a crate::calendar::Request,
    ) -> crate::calendar::CalendarFuture<'a> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            use telemetry_web_domain::battery::{RawValue, RowTimes, SignalRow};
            let now = "2026-03-30T12:00:00Z".parse().unwrap();
            let period = request.period(now)?;
            let sample = |date: &str, value| {
                let at = date.parse().unwrap();
                (
                    8,
                    SignalRow {
                        times: RowTimes {
                            created_at: at,
                            received_at: at,
                        },
                        value: RawValue {
                            value_type: 5,
                            float_value: Some(value),
                            int_value: None,
                            text_value: None,
                            bool_value: None,
                        },
                    },
                )
            };
            let signals = telemetry_web_domain::calendar::Signals::from_rows(
                &period,
                &[
                    sample("2026-03-29T20:59:59Z", 50.0),
                    sample("2026-03-29T21:00:00Z", 75.0),
                ],
            );
            Ok(crate::calendar::Rows {
                period,
                signals,
                connectivity: None,
                events: telemetry_web_domain::battery::EventSnapshot::default(),
                journal: telemetry_web_domain::battery::Limited::default(),
            })
        })
    }
}

impl SnapshotSource for Counting {
    fn snapshot_rows<'a>(&'a self, _scenario: Option<&'a str>) -> RowsFuture<'a> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let rows = crate::snapshot::tests::one_vehicle(crate::snapshot::tests::full_rows());
        Box::pin(async move { Ok(rows) })
    }
}

struct App {
    _dir: TempDir,
    router: Router,
    source: Arc<Counting>,
}

struct Reply {
    status: StatusCode,
    set_cookie: Option<String>,
    content_type: String,
    cache_control: String,
    body: Value,
}

impl App {
    /// The production assembly with the agent digest `agent`. With
    /// `probe`, a documented `GET /api/v1/probe` route that is not in the
    /// allowlist is added, as a later change can add one.
    fn new(agent: Option<TokenDigest>, probe: bool) -> Self {
        let dir = TempDir::new();
        dir.write("index.html", b"<meta content=\"__TELEMETRY_VERSION__\">");
        let files = StaticFiles::load(dir.path()).unwrap();
        let auth = State::from_parts(Parts {
            origin: PublicOrigin::parse(ORIGIN).unwrap(),
            clock: Arc::new(ShiftableClock::new(start())),
            verifier: Arc::new(FakeVerifier::default()),
            sessions: SessionLimits::OWNER,
            throttle: ThrottleLimits::DEFAULT,
            agent,
        });
        let source = Arc::new(Counting::default());
        let state = AppState::new(
            Version::unknown(),
            auth,
            crate::battery::State::with_source(source.clone()),
            crate::consumption::State::with_source(source.clone()),
            crate::snapshot::State::with_source(source.clone()),
            crate::calendar::State::with_source(source.clone()),
        );
        let mut slice = crate::battery::router();
        if probe {
            slice = slice.merge(probe_router());
        }
        let api = crate::openapi::documented_router_with(slice);
        let router = build_with_api(state, &files, Router::new(), api);
        Self {
            _dir: dir,
            router,
            source,
        }
    }

    fn with_token() -> Self {
        Self::new(Some(digest_of_hex(TOKEN)), false)
    }

    fn calls(&self) -> usize {
        self.source.calls.load(Ordering::SeqCst)
    }

    async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let header = |name| {
            response
                .headers()
                .get(name)
                .map(|value: &axum::http::HeaderValue| value.to_str().unwrap().to_owned())
        };
        let status = response.status();
        let set_cookie = header(SET_COOKIE);
        let content_type = header(CONTENT_TYPE).unwrap_or_default();
        let cache_control = header(CACHE_CONTROL).unwrap_or_default();
        let bytes = to_bytes(response.into_body(), 1 << 22).await.unwrap();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
        };
        Reply {
            status,
            set_cookie,
            content_type,
            cache_control,
            body,
        }
    }

    /// The session cookie of a browser login.
    async fn login(&self) -> String {
        let reply = self.send(login_request(&[])).await;
        assert_eq!(reply.status, StatusCode::OK);
        reply
            .set_cookie
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    }
}

/// A documented route outside the allowlist, behind the same guard.
fn probe_router() -> utoipa_axum::router::OpenApiRouter<AppState> {
    /// A probe.
    #[utoipa::path(get, path = "/probe", operation_id = "probe", responses((status = 200, description = "Probe.")))]
    async fn probe() -> &'static str {
        "probe"
    }
    utoipa_axum::router::OpenApiRouter::new().routes(utoipa_axum::routes!(probe))
}

fn request(method: &str, uri: &str, headers: &[(&str, &str)]) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder.body(Body::empty()).unwrap()
}

fn login_request(headers: &[(&str, &str)]) -> Request<Body> {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/api/v1/session")
        .header("origin", ORIGIN)
        .header(CONTENT_TYPE, "application/json");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder
        .body(Body::from(json!({ "password": PASSWORD }).to_string()))
        .unwrap()
}

fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

fn assert_unauthenticated(reply: &Reply, case: &str) {
    assert_eq!(
        reply.status,
        StatusCode::UNAUTHORIZED,
        "{case}: {}",
        reply.body
    );
    assert_eq!(reply.content_type, PROBLEM_CONTENT_TYPE, "{case}");
    assert_eq!(reply.cache_control, "no-store", "{case}");
    assert_eq!(reply.body["code"], "unauthenticated", "{case}");
    assert_eq!(reply.set_cookie, None, "{case}");
}

#[tokio::test]
async fn a_valid_token_reads_the_three_allowlisted_routes() {
    let app = App::with_token();
    let token = bearer(TOKEN);
    for (index, uri) in ROUTES.into_iter().enumerate() {
        let reply = app
            .send(request("GET", uri, &[(AUTHORIZATION.as_str(), &token)]))
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{uri}: {}", reply.body);
        assert_eq!(reply.content_type, "application/json", "{uri}");
        assert_eq!(reply.set_cookie, None, "{uri}: the token starts no session");
        assert_eq!(app.calls(), index + 1, "{uri}");
    }
    let snapshot = app
        .send(request(
            "GET",
            "/api/v1/snapshot",
            &[(AUTHORIZATION.as_str(), &token)],
        ))
        .await;
    assert!(snapshot.body["signals"]["Version"]["created_at"].is_string());
}

#[tokio::test]
async fn a_missing_wrong_or_malformed_token_gets_401_and_never_reads() {
    let app = App::with_token();
    let hex_upper = bearer(&TOKEN.to_uppercase());
    let short = bearer(&TOKEN[2..]);
    let other = bearer(OTHER);
    let lowercase_scheme = format!("bearer {TOKEN}");
    let basic = format!("Basic {TOKEN}");
    let cases: [(&str, Vec<(&str, &str)>); 8] = [
        ("no header", vec![]),
        ("wrong token", vec![("authorization", &other)]),
        ("uppercase hex", vec![("authorization", &hex_upper)]),
        ("short token", vec![("authorization", &short)]),
        (
            "lowercase scheme",
            vec![("authorization", &lowercase_scheme)],
        ),
        ("basic scheme", vec![("authorization", &basic)]),
        ("bare token", vec![("authorization", TOKEN)]),
        ("empty header", vec![("authorization", "")]),
    ];
    for (case, headers) in &cases {
        for uri in ROUTES {
            assert_unauthenticated(&app.send(request("GET", uri, headers)).await, case);
        }
    }
    let token = bearer(TOKEN);
    let twice = request(
        "GET",
        "/api/v1/snapshot",
        &[("authorization", &token), ("authorization", &token)],
    );
    assert_unauthenticated(&app.send(twice).await, "two headers");
    for uri in [
        format!("/api/v1/snapshot?access_token={TOKEN}"),
        format!("/api/v1/snapshot?token={TOKEN}"),
        format!("/api/v1/battery?range=24h&access_token={TOKEN}"),
    ] {
        assert_unauthenticated(&app.send(request("GET", &uri, &[])).await, &uri);
    }
    assert_eq!(app.calls(), 0);
}

#[tokio::test]
async fn without_the_variable_every_token_gets_401() {
    let app = App::new(None, false);
    let token = bearer(TOKEN);
    for uri in ROUTES {
        let reply = app
            .send(request("GET", uri, &[("authorization", &token)]))
            .await;
        assert_unauthenticated(&reply, uri);
    }
    assert_eq!(app.calls(), 0);
}

#[tokio::test]
async fn a_rotated_token_gets_401_and_the_new_token_reads() {
    // The variable now holds the digest of TOKEN; OTHER was the old token.
    let app = App::with_token();
    let old = app
        .send(request(
            "GET",
            "/api/v1/snapshot",
            &[("authorization", &bearer(OTHER))],
        ))
        .await;
    assert_unauthenticated(&old, "old token");
    let new = app
        .send(request(
            "GET",
            "/api/v1/snapshot",
            &[("authorization", &bearer(TOKEN))],
        ))
        .await;
    assert_eq!(new.status, StatusCode::OK);
    assert_eq!(app.calls(), 1);
}

#[tokio::test]
async fn the_token_cannot_use_the_session_routes_or_start_a_session() {
    let app = App::with_token();
    let token = bearer(TOKEN);
    let auth = [("authorization", token.as_str()), ("origin", ORIGIN)];
    for method in ["GET", "DELETE"] {
        let reply = app.send(request(method, "/api/v1/session", &auth)).await;
        assert_unauthenticated(&reply, method);
    }
    for (method, path) in [
        ("POST", "/api/v1/pair"),
        ("POST", "/api/v1/pair/poll"),
        ("POST", "/api/v1/passkey/start"),
        ("POST", "/api/v1/passkey/finish"),
        ("POST", "/api/v1/passkey/register"),
        ("POST", "/api/v1/passkey/recover"),
        ("GET", "/api/v1/security"),
        ("POST", "/api/v1/security/start"),
        ("DELETE", "/api/v1/security/sessions"),
    ] {
        let reply = app.send(request(method, path, &auth)).await;
        assert_unauthenticated(&reply, path);
    }
    // A login with the right password and the token: the guard judges the
    // token only, so no session starts.
    let reply = app
        .send(login_request(&[("authorization", token.as_str())]))
        .await;
    assert_unauthenticated(&reply, "login with the token");
    assert_eq!(app.calls(), 0);
}

#[tokio::test]
async fn a_cookie_is_never_read_for_a_request_with_a_token() {
    let app = App::with_token();
    let cookie = app.login().await;
    let wrong = bearer(OTHER);
    // A valid session does not rescue a wrong token.
    let reply = app
        .send(request(
            "GET",
            "/api/v1/snapshot",
            &[("authorization", &wrong), ("cookie", &cookie)],
        ))
        .await;
    assert_unauthenticated(&reply, "wrong token with a session");
    // A valid token with a session does not open a route outside the
    // allowlist.
    let reply = app
        .send(request(
            "GET",
            "/api/v1/session",
            &[("authorization", &bearer(TOKEN)), ("cookie", &cookie)],
        ))
        .await;
    assert_unauthenticated(&reply, "token on the session route");
    assert_eq!(app.calls(), 0);
}

#[tokio::test]
async fn the_token_cannot_reach_a_new_route_outside_the_allowlist() {
    let app = App::new(Some(digest_of_hex(TOKEN)), true);
    let reply = app
        .send(request(
            "GET",
            "/api/v1/probe",
            &[("authorization", &bearer(TOKEN))],
        ))
        .await;
    assert_unauthenticated(&reply, "probe with the token");
    // The browser session still opens it: the probe is a normal route.
    let cookie = app.login().await;
    let reply = app
        .send(request(
            "GET",
            "/api/v1/probe",
            &[(COOKIE.as_str(), &cookie)],
        ))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
}

/// A method or a path without a matched route never reaches the guard
/// (`route_layer`): the router answers 405 or 404 before it. No handler
/// runs, so no source is called.
#[tokio::test]
async fn another_method_or_an_unknown_path_never_reads() {
    let app = App::with_token();
    let token = bearer(TOKEN);
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        let reply = app
            .send(request(
                method,
                "/api/v1/snapshot",
                &[("authorization", &token), ("origin", ORIGIN)],
            ))
            .await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
        assert_eq!(reply.body["code"], "method_not_allowed", "{method}");
    }
    let reply = app
        .send(request(
            "GET",
            "/api/v1/unknown",
            &[("authorization", &token)],
        ))
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(app.calls(), 0);
}

#[tokio::test]
async fn the_token_never_reaches_a_log() {
    let app = App::with_token();
    let (capture, guard) = capture::install();
    for token in [TOKEN, OTHER] {
        let header = bearer(token);
        app.send(request(
            "GET",
            "/api/v1/snapshot",
            &[("authorization", &header)],
        ))
        .await;
        app.send(request(
            "GET",
            "/api/v1/session",
            &[("authorization", &header)],
        ))
        .await;
    }
    app.send(request(
        "GET",
        &format!("/api/v1/snapshot?access_token={TOKEN}"),
        &[],
    ))
    .await;
    drop(guard);
    let text = capture.text();
    let digest = format!("{:?}", digest_of_hex(TOKEN));
    for secret in [TOKEN, OTHER, &TOKEN[..16], &OTHER[..16]] {
        assert!(!text.contains(secret), "{text}");
    }
    assert_eq!(digest, "TokenDigest([redacted])");
    let events: Vec<Value> = capture.objects();
    let messages: Vec<&str> = events
        .iter()
        .filter_map(|event| event["message"].as_str())
        .collect();
    assert!(messages.contains(&"agent_request"), "{messages:?}");
    let reasons: Vec<&str> = events
        .iter()
        .filter(|event| event["message"] == "request_refused")
        .filter_map(|event| event["reason"].as_str())
        .collect();
    assert!(reasons.contains(&"agent_token"), "{reasons:?}");
    assert!(reasons.contains(&"agent_route"), "{reasons:?}");
    // The request log of the router saw each request, with the route
    // template only: the query and the header never reach it.
    let routes: Vec<&str> = events
        .iter()
        .filter(|event| event["message"] == "request")
        .filter_map(|event| event["route"].as_str())
        .collect();
    assert_eq!(
        routes,
        [
            "/api/v1/snapshot",
            "/api/v1/session",
            "/api/v1/snapshot",
            "/api/v1/session",
            "/api/v1/snapshot"
        ]
    );
    // The debug output of the state shows no part of the digest.
    let state = format!(
        "{:?}",
        super::super::State::from_parts(Parts {
            origin: PublicOrigin::parse(ORIGIN).unwrap(),
            clock: Arc::new(ShiftableClock::new(start())),
            verifier: Arc::new(FakeVerifier::default()),
            sessions: SessionLimits::OWNER,
            throttle: ThrottleLimits::DEFAULT,
            agent: Some(digest_of_hex(TOKEN)),
        })
    );
    assert!(state.contains("TokenDigest([redacted])"), "{state}");
}

#[tokio::test]
async fn the_browser_login_and_session_do_not_change() {
    let app = App::with_token();
    let cookie = app.login().await;
    for uri in ROUTES {
        let reply = app
            .send(request("GET", uri, &[(COOKIE.as_str(), &cookie)]))
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{uri}");
    }
    let reply = app
        .send(request(
            "GET",
            "/api/v1/session",
            &[(COOKIE.as_str(), &cookie)],
        ))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = app
        .send(request(
            "DELETE",
            "/api/v1/session",
            &[(COOKIE.as_str(), &cookie), ("origin", ORIGIN)],
        ))
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(app.calls(), 3);
}

/// The output of `new-agent-token` works with the real guard: the digest
/// line goes into the variable, the token line into the header.
#[tokio::test]
async fn a_token_of_new_agent_token_opens_the_snapshot() {
    let mut output = Vec::new();
    super::super::agent::new_agent_token(&mut output).unwrap();
    let text = String::from_utf8(output).unwrap();
    let mut lines = text.lines();
    let token = lines.next().unwrap().strip_prefix("agent_token=").unwrap();
    let digest = lines
        .next()
        .unwrap()
        .strip_prefix("WEB_AGENT_TOKEN_SHA256=")
        .unwrap();
    let digest = TokenDigest::from_variable(Some(digest.into()))
        .unwrap()
        .unwrap();
    let app = App::new(Some(digest), false);
    let reply = app
        .send(request(
            "GET",
            "/api/v1/snapshot",
            &[("authorization", &bearer(token))],
        ))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
}

#[tokio::test]
async fn calendar_requires_a_session_even_with_a_valid_agent_token() {
    let app = App::with_token();
    let uri = "/api/v1/calendar?end=2026-03-29&days=1";
    let cookie = app.login().await;
    let token = bearer(TOKEN);
    for headers in [
        vec![],
        vec![("authorization", token.as_str())],
        vec![("authorization", token.as_str()), ("cookie", &cookie)],
    ] {
        assert_unauthenticated(&app.send(request("GET", uri, &headers)).await, uri);
    }
    assert_eq!(app.calls(), 0);

    let reply = app.send(request("GET", uri, &[("cookie", &cookie)])).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.content_type, "application/json");
    assert_eq!(reply.cache_control, "no-store");
    assert_eq!(app.calls(), 1);
    crate::battery::tests::check(
        &reply.body,
        &json!({"$ref": "#/components/schemas/CalendarView"}),
    );
    assert_eq!(
        reply.body["days"],
        json!([{
            "date": "2026-03-29", "from": "2026-03-28T22:00:00Z",
            "to": "2026-03-29T21:00:00Z", "partial": false,
            "totals": reply.body["totals"],
        }])
    );
    assert_eq!(reply.body["totals"]["first_soc_percent"], 50.0);
    assert!(reply.body["totals"]["last_soc_percent"].is_null());
    assert!(reply.body["totals"]["driving_seconds"].is_null());
    let soc = &reply.body["signals"]["soc_percent"];
    assert_eq!(soc["history"], json!([soc["as_of"]]));
    assert_eq!(soc["as_of"]["value"], 50.0);
    assert_eq!(soc["latest"]["value"], 75.0);
    assert_eq!(
        reply.body["vehicle"]["last_received_at"],
        "2026-03-29T21:00:00Z"
    );
}

#[tokio::test]
async fn calendar_rejects_bad_queries_and_future_days_with_a_problem() {
    let app = App::with_token();
    let cookie = app.login().await;
    for query in [
        "end=2026-03-31&days=1",
        "end=2026-02-29&days=7",
        "end=20260329&days=30",
        "end=2026-03-29T10:00:00&days=1",
        "end=2026-03-29&days=2",
        "end=2026-03-29&days=7&days=1",
        "end=2026-03-29&days=7&range=24h",
        "days=7",
        "end=2026-03-29",
    ] {
        let uri = format!("/api/v1/calendar?{query}");
        let reply = app.send(request("GET", &uri, &[("cookie", &cookie)])).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(reply.content_type, PROBLEM_CONTENT_TYPE);
        assert_eq!(reply.body["code"], "invalid_request");
    }
    for count in [7, 30] {
        let uri = format!("/api/v1/calendar?end=2026-03-30&days={count}");
        let reply = app.send(request("GET", &uri, &[("cookie", &cookie)])).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(reply.body["days"].as_array().unwrap().len(), count);
        assert_eq!(reply.body["to"], "2026-03-30T12:00:00Z");
        assert_eq!(reply.body["days"][count - 1]["partial"], true);
    }
}

#[tokio::test]
async fn tad_only_accepts_a_session_and_a_valid_calendar_selection() {
    let app = App::with_token();
    let uri = "/api/v1/tad?end=2026-03-29&days=7";
    let cookie = app.login().await;
    let token = bearer(TOKEN);
    for headers in [
        vec![],
        vec![("authorization", token.as_str())],
        vec![("authorization", token.as_str()), ("cookie", &cookie)],
    ] {
        assert_unauthenticated(&app.send(request("GET", uri, &headers)).await, uri);
    }
    assert_eq!(app.calls(), 0);
    let reply = app.send(request("GET", uri, &[("cookie", &cookie)])).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.cache_control, "no-store");
    crate::battery::tests::check(
        &reply.body,
        &json!({"$ref": "#/components/schemas/TadView"}),
    );
    assert!(reply.body["latest"].is_null());
    assert_eq!(reply.body["drives"], json!([]));
    for query in ["end=2026-03-31&days=1", "end=2026-03-29&days=2"] {
        let path = format!("/api/v1/tad?{query}");
        let reply = app
            .send(request("GET", &path, &[("cookie", &cookie)]))
            .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn since_charge_is_session_only_and_uses_the_helsinki_cut() {
    let app = App::with_token();
    let uri = "/api/v1/since-charge?end=2026-03-29";
    let cookie = app.login().await;
    let token = bearer(TOKEN);
    for headers in [
        vec![],
        vec![("authorization", token.as_str())],
        vec![("authorization", token.as_str()), ("cookie", &cookie)],
    ] {
        assert_unauthenticated(&app.send(request("GET", uri, &headers)).await, uri);
    }
    assert_eq!(app.calls(), 0);
    let reply = app.send(request("GET", uri, &[("cookie", &cookie)])).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.cache_control, "no-store");
    assert_eq!(reply.content_type, "application/json");
    crate::battery::tests::check(
        &reply.body,
        &json!({"$ref": "#/components/schemas/SinceChargeView"}),
    );
    assert_eq!(reply.body["to"], "2026-03-29T21:00:00Z");
    assert!(reply.body["charge"].is_null());
    assert!(reply.body["net_kwh"].is_null());
    for end in ["2026-02-29", "2026-03-31", "20260329", "2026-03-29&days=7"] {
        let path = format!("/api/v1/since-charge?end={end}");
        let reply = app
            .send(request("GET", &path, &[("cookie", &cookie)]))
            .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(reply.body["code"], "invalid_request");
    }
}

#[tokio::test]
async fn drive_details_are_session_only_and_require_both_utc_bounds() {
    let app = App::with_token();
    let uri = "/api/v1/drive?start=2026-03-29T11:00:00.123456Z&end=2026-03-29T11:03:00Z";
    let cookie = app.login().await;
    let token = bearer(TOKEN);
    for headers in [
        vec![],
        vec![("authorization", token.as_str())],
        vec![("authorization", token.as_str()), ("cookie", &cookie)],
    ] {
        assert_unauthenticated(&app.send(request("GET", uri, &headers)).await, uri);
    }
    assert_eq!(app.calls(), 0);
    let reply = app.send(request("GET", uri, &[("cookie", &cookie)])).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.cache_control, "no-store");
    assert_eq!(reply.body["start"], "2026-03-29T11:00:00.123456Z");
    crate::battery::tests::check(
        &reply.body,
        &json!({"$ref":"#/components/schemas/DriveView"}),
    );
    for query in [
        "start=2026-03-29T11:00:00Z",
        "start=2026-03-29&end=2026-03-30",
        "start=2026-03-29T11:00:00Z&end=2026-03-29T11:00:00Z",
        "start=2026-03-29T11:00:00Z&end=2026-03-31T12:00:00Z",
        "start=2026-01-01T11:00:00Z&end=2026-03-29T12:00:00Z",
    ] {
        let path = format!("/api/v1/drive?{query}");
        let reply = app
            .send(request("GET", &path, &[("cookie", &cookie)]))
            .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{query}");
    }
}

/// Run each body-based read through the real guard before checking the response.
async fn guarded_selection(path: &str, body: &'static str) -> Reply {
    let app = App::with_token();
    let cookie = app.login().await;
    let token = bearer(TOKEN);
    let post = |headers: &[(&str, &str)]| {
        let mut r = request("POST", path, headers);
        r.headers_mut()
            .insert(CONTENT_TYPE, "application/json".parse().unwrap());
        *r.body_mut() = Body::from(body);
        r
    };
    for headers in [
        vec![("origin", ORIGIN)],
        vec![("origin", ORIGIN), ("authorization", token.as_str())],
        vec![
            ("origin", ORIGIN),
            ("authorization", token.as_str()),
            ("cookie", &cookie),
        ],
    ] {
        assert_unauthenticated(&app.send(post(&headers)).await, path);
    }
    let no_origin = app.send(post(&[("cookie", &cookie)])).await;
    assert_eq!(no_origin.status, StatusCode::FORBIDDEN);
    let foreign = app
        .send(post(&[
            ("origin", "https://foreign.invalid"),
            ("cookie", &cookie),
        ]))
        .await;
    assert_eq!(foreign.status, StatusCode::FORBIDDEN);
    let owner = [("origin", ORIGIN), ("cookie", cookie.as_str())];
    let mut malformed = post(&owner);
    *malformed.body_mut() = Body::from("{}");
    let rejected = app.send(malformed).await;
    assert_eq!(rejected.status, StatusCode::BAD_REQUEST);
    assert_eq!(rejected.body["code"], "invalid_request");
    let mut untyped = post(&owner);
    untyped.headers_mut().remove(CONTENT_TYPE);
    assert_eq!(
        app.send(untyped).await.status,
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );
    assert_eq!(app.calls(), 0);
    let reply = app.send(post(&owner)).await;
    assert_eq!(reply.cache_control, "no-store");
    assert_eq!(app.calls(), 1);
    reply
}

#[tokio::test]
async fn route_requires_origin_and_owner_even_with_a_valid_agent_token() {
    let reply = guarded_selection(
        "/api/v1/drive/route",
        r#"{"start":"2026-03-29T11:00:00Z","end":"2026-03-29T11:03:00Z"}"#,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["samples"][0]["position"]["latitude"], 10.0);
    crate::battery::tests::check(
        &reply.body,
        &json!({"$ref":"#/components/schemas/DriveRoute"}),
    );
}

#[tokio::test]
async fn drive_and_comparison_selections_require_the_same_origin_and_session() {
    let reply = guarded_selection(
        "/api/v1/drive",
        r#"{"start":"2026-03-29T11:00:00.123456Z","end":"2026-03-29T11:03:00Z"}"#,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["start"], "2026-03-29T11:00:00.123456Z");
    crate::battery::tests::check(
        &reply.body,
        &json!({"$ref":"#/components/schemas/DriveView"}),
    );
    // The test source has no matching journal entry.
    let comparison = guarded_selection(
        "/api/v1/drive-comparison",
        r#"{"end":"2026-03-29","days":"7","starts":"2026-03-29T11:00:00Z"}"#,
    )
    .await;
    assert_eq!(comparison.status, StatusCode::BAD_REQUEST);
    assert_eq!(comparison.body["code"], "invalid_request");
}

#[tokio::test]
async fn comparison_requires_a_session_and_only_accepts_journal_drives() {
    let app = App::with_token();
    let uri = "/api/v1/drive-comparison?end=2026-03-29&days=7&starts=2026-03-29T11:00:00Z";
    let cookie = app.login().await;
    let token = bearer(TOKEN);
    for headers in [
        vec![],
        vec![("authorization", token.as_str())],
        vec![("authorization", token.as_str()), ("cookie", &cookie)],
    ] {
        assert_unauthenticated(&app.send(request("GET", uri, &headers)).await, uri);
    }
    assert_eq!(app.calls(), 0);
    for path in [
        "/api/v1/drive-comparison?end=2026-03-29&days=7&starts=bad",
        uri,
    ] {
        let reply = app.send(request("GET", path, &[("cookie", &cookie)])).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(reply.content_type, PROBLEM_CONTENT_TYPE);
        assert_eq!(reply.body["code"], "invalid_request");
    }
    assert_eq!(app.calls(), 1);
}

#[tokio::test]
async fn battery_history_needs_a_session_and_the_agent_report_does_not_change() {
    let app = App::with_token();
    let uri = "/api/v1/battery/history?range=7d";
    let cookie = app.login().await;
    let token = bearer(TOKEN);
    for headers in [
        vec![],
        vec![("authorization", token.as_str())],
        vec![("authorization", token.as_str()), ("cookie", &cookie)],
    ] {
        assert_unauthenticated(&app.send(request("GET", uri, &headers)).await, uri);
    }
    assert_eq!(app.calls(), 0);
    let reply = app.send(request("GET", uri, &[("cookie", &cookie)])).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.cache_control, "no-store");
    crate::battery::tests::check(
        &reply.body,
        &json!({"$ref":"#/components/schemas/BatteryHistory"}),
    );
    let old = app
        .send(request(
            "GET",
            "/api/v1/battery?range=7d",
            &[("authorization", &token)],
        ))
        .await;
    assert_eq!(old.body, reply.body["report"]);
    assert_eq!(old.body["charts"].as_object().unwrap().len(), 2);
    assert!(old.body.get("parking").is_none());
    let bad = app
        .send(request(
            "GET",
            "/api/v1/battery/history?range=2d",
            &[("cookie", &cookie)],
        ))
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    assert_eq!(bad.body["code"], "invalid_request");
}

#[tokio::test]
async fn charge_history_and_comparison_require_an_owner_session() {
    let app = App::with_token();
    let cookie = app.login().await;
    let token = bearer(TOKEN);
    let uri = "/api/v1/charges?end=2026-03-29&days=7&first=2026-03-28T11:00:00Z&second=2026-03-29T11:00:00Z";
    for headers in [
        vec![],
        vec![("authorization", token.as_str())],
        vec![("authorization", token.as_str()), ("cookie", &cookie)],
    ] {
        assert_unauthenticated(&app.send(request("GET", uri, &headers)).await, uri);
    }
    assert_eq!(app.calls(), 0);
    let reply = app.send(request("GET", uri, &[("cookie", &cookie)])).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.cache_control, "no-store");
    assert_eq!(reply.body["sessions"], json!([]));
    assert!(reply.body["comparison"].is_null());
    crate::battery::tests::check(
        &reply.body,
        &json!({"$ref":"#/components/schemas/ChargesView"}),
    );
    for query in [
        "end=2026-03-29&days=31",
        "end=2026-03-31&days=1",
        "end=2026-03-29&days=1&first=2026-03-29T11:00:00Z",
        "end=2026-03-29&days=1&location=true",
    ] {
        let path = format!("/api/v1/charges?{query}");
        let reply = app
            .send(request("GET", &path, &[("cookie", &cookie)]))
            .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{query}");
    }
}

#[tokio::test]
async fn only_the_owner_can_read_the_next_charge() {
    let app = App::with_token();
    let cookie = app.login().await;
    let token = bearer(TOKEN);
    let uri = "/api/v1/next-charge";
    for headers in [
        vec![],
        vec![("authorization", token.as_str())],
        vec![("authorization", token.as_str()), ("cookie", &cookie)],
    ] {
        assert_unauthenticated(&app.send(request("GET", uri, &headers)).await, uri);
    }
    assert_eq!(app.calls(), 0);
    let reply = app.send(request("GET", uri, &[("cookie", &cookie)])).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.cache_control, "no-store");
    assert_eq!(reply.body["published"]["state"], "disabled");
    crate::battery::tests::check(
        &reply.body,
        &json!({"$ref":"#/components/schemas/NextCharge"}),
    );
}
