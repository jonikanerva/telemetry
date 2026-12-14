//! HTTP tests of `GET /api/v1/snapshot`: real requests through the real
//! router and middleware, with a source that returns fixed rows.
//!
//! The expected values come from the criteria of issue #69 and ADR 0020:
//! each allowlisted field with its times, a missing field as null, no
//! coordinates, the software fields, a newer `Version` in the next
//! snapshot, and a failed read as a problem, never an empty snapshot.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::{Body, to_bytes};
use axum::http::header::{CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{Request, StatusCode};
use jiff::Timestamp;
use serde_json::{Value, json};
use telemetry_web_domain::battery::{ConnectivityRow, VehicleCount, Window};
use telemetry_web_domain::charge::{ChargeBefore, ChargeInput, ChargeState};
use telemetry_web_domain::consumption::{
    Before, DriveSample, Gear, GearInput, SampleInput, ValueField,
};
use telemetry_web_domain::snapshot::summary::{HISTORY_RANGE, History};
use telemetry_web_domain::snapshot::{JsonScalar, SnapshotField, StoredRow};
use tower::ServiceExt;

use super::dto::SIGNAL_KEYS;
use super::{Rows, RowsFuture, SnapshotSource, State};
use crate::app::{self, AppState};
use crate::battery::source::SourceError;
use crate::battery::tests::check;
use crate::config::{StaticFiles, Version};
use crate::problem::{PROBLEM_CONTENT_TYPE, ProblemCode};
use crate::test_support::TempDir;

pub(crate) const NOW: &str = "2026-12-06T12:00:00Z";
const ORIGIN: &str = "https://telemetry.test";

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

/// A source that answers each request with its rows, or with an error,
/// and counts the calls.
#[derive(Debug)]
pub(crate) struct Fixed {
    answers: std::sync::Mutex<Vec<Result<Rows, SourceError>>>,
    pub(crate) calls: AtomicUsize,
}

impl Fixed {
    /// A source that gives `answers` in order, then the last one again.
    pub(crate) fn new(answers: Vec<Result<Rows, SourceError>>) -> Arc<Self> {
        Arc::new(Self {
            answers: std::sync::Mutex::new(answers),
            calls: AtomicUsize::new(0),
        })
    }
}

impl SnapshotSource for Fixed {
    fn snapshot_rows<'a>(&'a self, _scenario: Option<&'a str>) -> RowsFuture<'a> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut answers = self.answers.lock().unwrap();
        let answer = if answers.len() > 1 {
            answers.remove(0)
        } else {
            answers[0].clone()
        };
        Box::pin(async move { answer })
    }
}

/// One stored row of a test.
pub(crate) fn stored(field: SnapshotField, created_at: &str, value_type: i16) -> StoredRow {
    StoredRow {
        field: field.number(),
        created_at: at(created_at),
        received_at: at(created_at) + jiff::SignedDuration::from_secs(2),
        value_type,
        int_value: None,
        float_value: None,
        text_value: None,
        bool_value: None,
        json_value: None,
    }
}

fn float(field: SnapshotField, number: f64) -> StoredRow {
    StoredRow {
        float_value: Some(number),
        ..stored(field, FULL_TIME, 5)
    }
}

fn boolean(field: SnapshotField, flag: bool) -> StoredRow {
    StoredRow {
        bool_value: Some(flag),
        ..stored(field, FULL_TIME, 6)
    }
}

fn enumeration(field: SnapshotField, value_type: i16, number: i64) -> StoredRow {
    StoredRow {
        int_value: Some(number),
        ..stored(field, FULL_TIME, value_type)
    }
}

fn text(field: SnapshotField, created_at: &str, value: &str) -> StoredRow {
    StoredRow {
        text_value: Some(value.to_owned()),
        ..stored(field, created_at, 1)
    }
}

fn flags(field: SnapshotField, value_type: i16, keys: &[&str]) -> StoredRow {
    StoredRow {
        json_value: Some(
            keys.iter()
                .map(|key| ((*key).to_owned(), JsonScalar::Bool(false)))
                .collect(),
        ),
        ..stored(field, FULL_TIME, value_type)
    }
}

/// A time with the full microsecond precision, so each time in a body has
/// its longest form.
const FULL_TIME: &str = "2026-12-06T11:00:00.123456Z";

/// A row for each field in the form that the vehicle sends for it, with
/// the largest values of that form: the longest texts, every door and
/// tyre key, enum labels, and times with microseconds. The rules map by
/// the stored type, so a row of another form (for example a flags object
/// of 16 keys on every field) can give a larger body; the vehicle does not
/// send such rows.
pub(crate) fn full_rows() -> Vec<StoredRow> {
    use SnapshotField as F;
    let long = "9".repeat(80);
    let doors = [
        "DriverFront",
        "DriverRear",
        "PassengerFront",
        "PassengerRear",
        "TrunkFront",
        "TrunkRear",
    ];
    let tires = [
        "front_left",
        "front_right",
        "rear_left",
        "rear_right",
        "semi_middle_axle_left_2",
        "semi_middle_axle_right_2",
        "semi_rear_axle_left",
        "semi_rear_axle_right",
        "semi_rear_axle_left_2",
        "semi_rear_axle_right_2",
    ];
    let mut rows = vec![
        enumeration(F::ChargeState, 8, 4),
        enumeration(F::DetailedChargeState, 32, 4),
        enumeration(F::Gear, 9, 2),
        enumeration(F::HvacPower, 38, 3),
        enumeration(F::ClimateKeeperMode, 37, 1),
        enumeration(F::SentryMode, 13, 3),
        enumeration(F::FdWindow, 24, 2),
        enumeration(F::FpWindow, 24, 1),
        enumeration(F::RdWindow, 24, 1),
        enumeration(F::RpWindow, 24, 3),
        boolean(F::PreconditioningEnabled, false),
        boolean(F::Locked, true),
        boolean(F::SoftwareUpdateAvailable, true),
        boolean(F::SoftwareUpdateInProgress, false),
        boolean(F::LocatedAtHome, true),
        boolean(F::LocatedAtWork, false),
        boolean(F::LocatedAtFavorite, false),
        flags(F::DoorState, 21, &doors),
        flags(F::TpmsHardWarnings, 39, &tires),
        flags(F::TpmsSoftWarnings, 39, &tires),
        text(F::Version, FULL_TIME, &long),
        text(F::SoftwareUpdateVersion, FULL_TIME, &long),
        StoredRow {
            json_value: Some(vec![
                ("hour".to_owned(), JsonScalar::Int(2)),
                ("minute".to_owned(), JsonScalar::Int(30)),
                ("second".to_owned(), JsonScalar::Int(0)),
            ]),
            ..stored(F::SoftwareUpdateScheduledStartTime, FULL_TIME, 31)
        },
    ];
    for field in SnapshotField::ALL {
        if rows.iter().all(|row| row.field != field.number()) {
            rows.push(float(field, -123_456.789_012_345));
        }
    }
    rows
}

/// A history without rows: no summary.
pub(crate) fn no_history() -> History {
    History::empty(Window::ending_at(HISTORY_RANGE, at(NOW)).unwrap())
}

fn sample(field: ValueField, time: &str, value: f64) -> DriveSample {
    DriveSample {
        field,
        at: at(time),
        value,
    }
}

/// A history with an ended drive (12.5 miles, 3 kWh) and a charge
/// session with an interruption: Charging 01:00 to 02:00, Stopped, then
/// Charging 02:30 to 04:00. The pause of 30 minutes joins the intervals.
fn full_history() -> History {
    let samples = |rows: Vec<DriveSample>| SampleInput {
        samples: rows,
        cut_at: None,
    };
    History {
        gears: GearInput {
            before: Before::Reading(Gear::Park),
            readings: vec![
                (at("2026-12-05T17:00:00Z"), Gear::Moving),
                (at("2026-12-05T17:30:00Z"), Gear::Park),
            ],
            truncated: false,
        },
        charges: ChargeInput {
            before: ChargeBefore::Reading(at("2026-11-07T11:00:00Z"), ChargeState::Disconnected),
            readings: vec![
                (at("2026-12-06T00:59:30Z"), ChargeState::Starting),
                (at("2026-12-06T01:00:00Z"), ChargeState::Charging),
                (at("2026-12-06T02:00:00Z"), ChargeState::Stopped),
                (at("2026-12-06T02:30:00Z"), ChargeState::Charging),
                (at("2026-12-06T04:00:00Z"), ChargeState::Complete),
            ],
            truncated: false,
        },
        drive_samples: samples(vec![
            sample(ValueField::Odometer, "2026-12-05T16:59:00Z", 1000.0),
            sample(ValueField::Odometer, "2026-12-05T17:30:00Z", 1012.5),
            sample(ValueField::EnergyRemaining, "2026-12-05T16:59:00Z", 60.0),
            sample(ValueField::EnergyRemaining, "2026-12-05T17:30:00Z", 57.0),
            sample(ValueField::OutsideTemp, "2026-12-05T17:10:00Z", -4.5),
            sample(ValueField::Soc, "2026-12-05T16:59:00Z", 80.0),
            sample(ValueField::Soc, "2026-12-05T17:30:00Z", 76.0),
        ]),
        charge_samples: samples(vec![
            sample(ValueField::Soc, "2026-12-06T00:58:00Z", 50.0),
            sample(ValueField::EnergyRemaining, "2026-12-06T00:58:00Z", 37.5),
            sample(ValueField::Soc, "2026-12-06T03:59:00Z", 80.0),
            sample(ValueField::EnergyRemaining, "2026-12-06T03:59:30Z", 60.0),
        ]),
        ..no_history()
    }
}

pub(crate) fn one_vehicle(signals: Vec<StoredRow>) -> Rows {
    Rows {
        now: at(NOW),
        vehicles: VehicleCount::One(1),
        connectivity: Some(ConnectivityRow {
            connection_id: 1,
            created_at: at("2026-12-06T10:00:00Z"),
            status: 1,
        }),
        signals,
        history: no_history(),
    }
}

pub(crate) struct Answer {
    pub(crate) status: StatusCode,
    pub(crate) content_type: String,
    pub(crate) bytes: usize,
    pub(crate) body: Value,
}

/// The router of `serve` with this snapshot source and the test auth
/// state, and the session cookie of a login.
pub(crate) async fn router_with(
    source: Arc<Fixed>,
    auth: crate::auth::State,
) -> (axum::Router, String) {
    use crate::auth::tests::PASSWORD;

    let dir = TempDir::new();
    dir.write("index.html", b"<meta content=\"__TELEMETRY_VERSION__\">");
    let files = StaticFiles::load(dir.path()).unwrap();
    let (battery, consumption, _, calendar) = crate::battery::unit_test_state();
    let state = AppState::new(
        Version::unknown(),
        auth,
        battery,
        consumption,
        State::with_source(source),
        calendar,
    );
    let router = app::router(state, &files);
    let login = Request::builder()
        .method("POST")
        .uri("/api/v1/session")
        .header("origin", ORIGIN)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "password": PASSWORD }).to_string()))
        .unwrap();
    let response = router.clone().oneshot(login).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response.headers()[SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    (router, cookie)
}

pub(crate) async fn call(router: &axum::Router, request: Request<Body>) -> Answer {
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .map_or_default(|value| value.to_str().unwrap().to_owned());
    let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    Answer {
        status,
        content_type,
        bytes: bytes.len(),
        body: serde_json::from_slice(&bytes).unwrap(),
    }
}

async fn get_with_session(source: Arc<Fixed>) -> Answer {
    let (router, cookie) = router_with(source, crate::auth::unit_test_state()).await;
    let request = Request::builder()
        .uri("/api/v1/snapshot")
        .header(COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    call(&router, request).await
}

/// A 200 body, checked against the committed contract.
async fn snapshot(rows: Rows) -> Value {
    let answer = get_with_session(Fixed::new(vec![Ok(rows)])).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.content_type, "application/json");
    check(
        &answer.body,
        &json!({"$ref": "#/components/schemas/VehicleSnapshot"}),
    );
    answer.body
}

#[tokio::test]
async fn a_full_snapshot_has_every_field_with_its_times_and_stays_below_10_kb() {
    let rows = Rows {
        history: full_history(),
        ..one_vehicle(full_rows())
    };
    let answer = get_with_session(Fixed::new(vec![Ok(rows)])).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    eprintln!("full snapshot: {} bytes", answer.bytes);
    assert!(answer.bytes < 10 * 1024, "{} bytes", answer.bytes);
    check(
        &answer.body,
        &json!({"$ref": "#/components/schemas/VehicleSnapshot"}),
    );
    let signals = answer.body["signals"].as_object().unwrap();
    let keys: Vec<&str> = signals.keys().map(String::as_str).collect();
    let mut expected: Vec<&str> = SnapshotField::ALL.iter().map(|f| f.name()).collect();
    assert_eq!(SIGNAL_KEYS, expected.as_slice(), "the order of the fields");
    expected.sort_unstable();
    assert_eq!(keys, expected, "the keys are exactly the allowlist");
    for (name, signal) in signals {
        assert!(signal["created_at"].is_string(), "{name}");
        assert!(signal["received_at"].is_string(), "{name}");
        assert!(signal["value"]["kind"].is_string(), "{name}");
    }
    assert_eq!(
        signals["Odometer"],
        json!({
            "created_at": "2026-12-06T11:00:00.123456Z",
            "received_at": "2026-12-06T11:00:02.123456Z",
            "value": {"kind": "number", "value": -123_456.789_012_345}
        })
    );
    assert_eq!(
        signals["Gear"]["value"],
        json!({"kind": "enum", "number": 2, "label": "ShiftStateP"})
    );
    assert_eq!(
        signals["Version"]["value"],
        json!({"kind": "text", "text": "9".repeat(64), "truncated": true})
    );
    assert_eq!(
        signals["SoftwareUpdateAvailable"]["value"],
        json!({"kind": "boolean", "value": true})
    );
    assert_eq!(
        signals["SoftwareUpdateScheduledStartTime"]["value"],
        json!({"kind": "time_of_day", "hour": 2, "minute": 30, "second": 0})
    );
    assert_eq!(
        signals["DoorState"]["value"]["flags"]["TrunkRear"],
        json!(false)
    );
    assert_eq!(
        answer.body["vehicle"],
        json!({
            "connection": {"state": "connected", "at": "2026-12-06T10:00:00Z"},
            "last_received_at": "2026-12-06T11:00:02.123456Z",
            "freshness": "overdue"
        })
    );
    assert_eq!(answer.body["generated_at"], "2026-12-06T12:00:00Z");
}

#[tokio::test]
async fn a_missing_field_is_null_and_states_are_never_false_or_zero() {
    let rows = vec![
        StoredRow {
            bool_value: Some(true),
            ..stored(SnapshotField::Locked, "2026-12-06T11:00:00Z", 10)
        },
        StoredRow {
            float_value: Some(f64::NAN),
            ..stored(SnapshotField::Soc, "2026-12-06T11:00:00Z", 5)
        },
        StoredRow {
            int_value: Some(i64::MAX),
            ..stored(SnapshotField::Odometer, "2026-12-06T11:00:00Z", 3)
        },
        enumeration(SnapshotField::Gear, 9, 42),
    ];
    let body = snapshot(one_vehicle(rows)).await;
    let signals = &body["signals"];
    assert_eq!(signals["Locked"]["value"], json!({"kind": "invalid"}));
    assert_eq!(
        signals["Soc"]["value"],
        json!({"kind": "not_shown", "reason": "not_finite"})
    );
    assert_eq!(
        signals["Odometer"]["value"],
        json!({"kind": "not_shown", "reason": "integer_out_of_range"})
    );
    assert_eq!(
        signals["Gear"]["value"],
        json!({"kind": "enum", "number": 42, "label": null})
    );
    assert_eq!(signals["Version"], Value::Null);
    assert_eq!(signals["BatteryLevel"], Value::Null);
    assert_eq!(signals["Locked"]["created_at"], "2026-12-06T11:00:00Z");
}

/// Partial success: a row of an unexpected form changes only its own
/// field; the other fields still answer.
#[tokio::test]
async fn one_bad_row_among_valid_rows_keeps_the_other_fields() {
    let rows = vec![
        float(SnapshotField::Soc, 80.5),
        stored(SnapshotField::Odometer, "2026-12-06T11:00:00Z", 5),
        flags(SnapshotField::DoorState, 31, &["DriverFront"]),
        text(
            SnapshotField::Version,
            "2026-12-06T11:00:00Z",
            "2026.44.25.1",
        ),
    ];
    let body = snapshot(one_vehicle(rows)).await;
    let signals = &body["signals"];
    assert_eq!(
        signals["Soc"]["value"],
        json!({"kind": "number", "value": 80.5})
    );
    for name in ["Odometer", "DoorState"] {
        assert_eq!(
            signals[name]["value"],
            json!({"kind": "not_shown", "reason": "unexpected_form"}),
            "{name}"
        );
    }
    assert_eq!(signals["Version"]["value"]["text"], "2026.44.25.1");
}

/// No coordinates: a location row of an allowlisted field shows only its
/// state, and no part of the body holds a coordinate.
#[tokio::test]
async fn the_snapshot_holds_no_coordinates() {
    let rows = vec![
        stored(SnapshotField::LocatedAtHome, "2026-12-06T11:00:00Z", 7),
        boolean(SnapshotField::LocatedAtWork, false),
    ];
    let body = snapshot(Rows {
        history: full_history(),
        ..one_vehicle(rows)
    })
    .await;
    assert!(body["last_drive"].is_object());
    assert!(body["last_charge"].is_object());
    assert_eq!(
        body["signals"]["LocatedAtHome"]["value"],
        json!({"kind": "not_shown", "reason": "location"})
    );
    let text = body.to_string();
    for word in ["latitude", "longitude", "lat", "lon", "location_value"] {
        assert!(!text.contains(&format!("\"{word}\"")), "{word}");
    }
}

/// A newer `Version` row shows in the next snapshot: the server keeps no
/// copy of the previous answer.
#[tokio::test]
async fn a_newer_version_shows_in_the_next_snapshot() {
    let first = one_vehicle(vec![
        text(SnapshotField::Version, "2026-12-06T09:00:00Z", "2026.38.4"),
        boolean(SnapshotField::SoftwareUpdateAvailable, true),
        text(
            SnapshotField::SoftwareUpdateVersion,
            "2026-12-06T09:00:00Z",
            "2026.44.25",
        ),
    ]);
    let mut second = first.clone();
    second.signals.push(text(
        SnapshotField::Version,
        "2026-12-06T11:30:00Z",
        "2026.44.25",
    ));
    let source = Fixed::new(vec![Ok(first), Ok(second)]);
    let (router, cookie) = router_with(Arc::clone(&source), crate::auth::unit_test_state()).await;
    let get = || {
        Request::builder()
            .uri("/api/v1/snapshot")
            .header(COOKIE, cookie.clone())
            .body(Body::empty())
            .unwrap()
    };
    let before = call(&router, get()).await;
    assert_eq!(
        before.body["signals"]["Version"]["value"]["text"],
        "2026.38.4"
    );
    assert_eq!(
        before.body["signals"]["SoftwareUpdateVersion"]["value"]["text"],
        "2026.44.25"
    );
    let after = call(&router, get()).await;
    assert_eq!(
        after.body["signals"]["Version"]["value"]["text"],
        "2026.44.25"
    );
    assert_eq!(
        after.body["signals"]["Version"]["created_at"],
        "2026-12-06T11:30:00Z"
    );
    assert_eq!(source.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn no_vehicle_is_a_snapshot_of_nulls() {
    let body = snapshot(Rows {
        now: at(NOW),
        vehicles: VehicleCount::None,
        connectivity: None,
        signals: Vec::new(),
        history: full_history(),
    })
    .await;
    assert_eq!(body["last_drive"], Value::Null);
    assert_eq!(body["last_charge"], Value::Null);
    assert_eq!(
        body["vehicle"],
        json!({"connection": {"state": "none"}, "last_received_at": null, "freshness": null})
    );
    assert!(
        body["signals"]
            .as_object()
            .unwrap()
            .values()
            .all(Value::is_null)
    );
}

async fn problem(answer: Result<Rows, SourceError>, code: ProblemCode) {
    let answer = get_with_session(Fixed::new(vec![answer])).await;
    assert_eq!(answer.status, code.status());
    assert_eq!(answer.content_type, PROBLEM_CONTENT_TYPE);
    assert_eq!(answer.body["code"], code.as_str());
    check(
        &answer.body,
        &json!({"$ref": "#/components/schemas/Problem"}),
    );
}

#[tokio::test]
async fn a_failed_read_is_a_problem_never_an_empty_snapshot() {
    problem(
        Err(SourceError::Unavailable("connect_refused")),
        ProblemCode::DatabaseUnavailable,
    )
    .await;
    problem(Err(SourceError::Busy), ProblemCode::ServiceBusy).await;
    problem(
        Err(SourceError::Timeout("read_deadline")),
        ProblemCode::Timeout,
    )
    .await;
    problem(
        Err(SourceError::Internal("authentication")),
        ProblemCode::InternalError,
    )
    .await;
    let mut two = one_vehicle(full_rows());
    two.vehicles = VehicleCount::Many;
    problem(Ok(two), ProblemCode::DataContractViolation).await;
}

#[tokio::test]
async fn a_request_without_a_session_gets_401_and_never_reads() {
    let source = Fixed::new(vec![Ok(one_vehicle(full_rows()))]);
    let (router, _) = router_with(Arc::clone(&source), crate::auth::unit_test_state()).await;
    let request = Request::builder()
        .uri("/api/v1/snapshot")
        .body(Body::empty())
        .unwrap();
    let answer = call(&router, request).await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
    assert_eq!(answer.body["code"], "unauthenticated");
    assert_eq!(source.calls.load(Ordering::SeqCst), 0);
}

/// The summaries: the last drive in km with the `Soc` at both ends, and
/// the last charge session over its interruption, from the first Charging
/// to the end of the last interval.
#[tokio::test]
async fn the_summaries_of_the_last_drive_and_the_last_charge() {
    let body = snapshot(Rows {
        history: full_history(),
        ..one_vehicle(Vec::new())
    })
    .await;
    let drive = &body["last_drive"];
    assert_eq!(drive["start"], "2026-12-05T17:00:00Z");
    assert_eq!(drive["state"], "ended");
    assert_eq!(drive["end"], "2026-12-05T17:30:00Z");
    assert_eq!(drive["duration_seconds"], 1800);
    let km = drive["distance_km"].as_f64().unwrap();
    assert!((km - 20.1168).abs() < 1e-9, "{km}");
    assert_eq!(drive["energy_used_kwh"], 3.0);
    let wh_per_km = drive["consumption_wh_per_km"].as_f64().unwrap();
    assert!((wh_per_km - 3000.0 / 20.1168).abs() < 1e-9, "{wh_per_km}");
    assert_eq!(drive["soc_start_percent"], 80.0);
    assert_eq!(drive["soc_end_percent"], 76.0);
    assert_eq!(drive["mean_outside_temp_celsius"], -4.5);
    assert_eq!(drive["data_loss"], false);
    assert_eq!(
        body["last_charge"],
        json!({
            "start": "2026-12-06T01:00:00Z",
            "state": "ended",
            "end": "2026-12-06T04:00:00Z",
            "duration_seconds": 10800,
            "energy_added_kwh": 22.5,
            "soc_start_percent": 50.0,
            "soc_end_percent": 80.0,
            "data_loss": false,
        })
    );
}

/// A session in progress has its start values only; a missing summary is
/// null, never a summary of zeros.
#[tokio::test]
async fn a_charge_in_progress_has_no_end_values_and_no_history_is_null() {
    let mut history = full_history();
    history.charges.readings.truncate(4);
    history.gears.readings.clear();
    let body = snapshot(Rows {
        history,
        ..one_vehicle(Vec::new())
    })
    .await;
    assert_eq!(body["last_drive"], Value::Null);
    assert_eq!(
        body["last_charge"],
        json!({
            "start": "2026-12-06T01:00:00Z",
            "state": "in_progress",
            "end": null,
            "duration_seconds": null,
            "energy_added_kwh": null,
            "soc_start_percent": 50.0,
            "soc_end_percent": null,
            "data_loss": false,
        })
    );
    let empty = snapshot(one_vehicle(Vec::new())).await;
    assert_eq!(empty["last_drive"], Value::Null);
    assert_eq!(empty["last_charge"], Value::Null);
}
