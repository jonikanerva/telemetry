use proptest::prelude::*;

use super::*;
use crate::battery::connection::{STATUS_CONNECTED, STATUS_DISCONNECTED};

const PROTO: &str = include_str!("../../../ingest/proto/vehicle_data.proto");
const CONFIG: &str = include_str!("../../../../config/telemetry_config.json");

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

const NOW: &str = "2026-12-06T12:00:00Z";

fn row(field: SnapshotField, created_at: &str, value_type: i16) -> StoredRow {
    StoredRow {
        field: field.number(),
        created_at: at(created_at),
        received_at: at(created_at) + jiff::SignedDuration::from_secs(5),
        value_type,
        int_value: None,
        float_value: None,
        text_value: None,
        bool_value: None,
        json_value: None,
    }
}

fn float(field: SnapshotField, created_at: &str, number: f64) -> StoredRow {
    StoredRow {
        float_value: Some(number),
        ..row(field, created_at, 5)
    }
}

fn text_row(field: SnapshotField, created_at: &str, stored: &str) -> StoredRow {
    StoredRow {
        text_value: Some(stored.to_owned()),
        ..row(field, created_at, 1)
    }
}

fn int_row(field: SnapshotField, value_type: i16, number: i64) -> StoredRow {
    StoredRow {
        int_value: Some(number),
        ..row(field, "2026-12-06T11:00:00Z", value_type)
    }
}

fn json_row(field: SnapshotField, value_type: i16, object: &[(&str, JsonScalar)]) -> StoredRow {
    StoredRow {
        json_value: Some(
            object
                .iter()
                .map(|(key, scalar)| ((*key).to_owned(), scalar.clone()))
                .collect(),
        ),
        ..row(field, "2026-12-06T11:00:00Z", value_type)
    }
}

/// A history without rows: the summaries are absent.
fn history() -> summary::History {
    summary::History::empty(
        crate::battery::Window::ending_at(summary::HISTORY_RANGE, at(NOW)).unwrap(),
    )
}

fn derive(
    now: Timestamp,
    vehicles: VehicleCount,
    connectivity: Option<ConnectivityRow>,
    rows: &[StoredRow],
) -> Result<View, ContractViolation> {
    derive_view(now, vehicles, connectivity, rows, &history())
}

fn view(rows: &[StoredRow]) -> View {
    derive(at(NOW), VehicleCount::One(1), None, rows).unwrap()
}

/// Each allowlisted field is a field of the vendored proto with the same
/// number, and the vehicle config streams it.
#[test]
fn every_field_matches_the_proto_and_the_config() {
    for field in SnapshotField::ALL {
        let line = format!("  {} = {};", field.name(), field.number());
        assert!(PROTO.lines().any(|l| l == line), "{line}");
        assert!(
            CONFIG.contains(&format!("\"{}\"", field.name())),
            "{} is not in the config",
            field.name()
        );
        assert_eq!(SnapshotField::from_number(field.number()), Some(field));
    }
    let mut numbers = SnapshotField::numbers();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), SnapshotField::ALL.len());
}

/// The allowlist never holds a field that shows where the car is or goes,
/// or that names it (VISION.md, "Private by default"; ADR 0020).
#[test]
fn the_allowlist_has_no_location_destination_or_name_field() {
    for name in [
        "Location",
        "GpsHeading",
        "GpsAccuracyMeters",
        "MilesToArrival",
        "MinutesToArrival",
        "DestinationLocation",
        "DestinationName",
        "OriginLocation",
        "VehicleName",
        "RouteLine",
    ] {
        assert!(
            SnapshotField::ALL.iter().all(|field| field.name() != name),
            "{name}"
        );
    }
}

/// Each label is the name of its number in the enum of its value type in
/// the vendored proto: the variant of `Value` with that number names the
/// enum.
#[test]
fn every_enum_label_matches_the_proto() {
    let value_message: Vec<&str> = PROTO
        .lines()
        .skip_while(|line| line.trim() != "message Value {")
        .take_while(|line| line.trim() != "}")
        .collect();
    for (value_type, enum_name, labels) in ENUM_LABELS {
        let variant = value_message
            .iter()
            .find(|line| line.trim_end().ends_with(&format!(" = {value_type};")))
            .filter(|line| line.trim_start().starts_with(&format!("{enum_name} ")));
        assert!(
            variant.is_some(),
            "Value variant {value_type} is {enum_name}"
        );
        let body: Vec<&str> = PROTO
            .lines()
            .skip_while(|line| line.trim() != format!("enum {enum_name} {{"))
            .skip(1)
            .take_while(|line| line.trim() != "}")
            .collect();
        assert_eq!(body.len(), labels.len(), "{enum_name}");
        for (number, label) in labels.iter().enumerate() {
            let line = format!("{label} = {number};");
            assert!(
                body.iter().any(|candidate| candidate.trim() == line),
                "{enum_name}: {line}"
            );
        }
    }
}

#[test]
fn a_known_enum_number_gets_its_label_and_an_unknown_one_keeps_the_number() {
    let gear = |number| value(&int_row(SnapshotField::Gear, 9, number));
    assert_eq!(
        gear(5),
        Value::Enum {
            number: 5,
            label: Some("ShiftStateD")
        }
    );
    assert_eq!(
        gear(99),
        Value::Enum {
            number: 99,
            label: None
        }
    );
    assert_eq!(
        gear(-1),
        Value::Enum {
            number: -1,
            label: None
        }
    );
    // An enum outside the table: the number, no label.
    assert_eq!(
        value(&int_row(SnapshotField::ChargeState, 41, 2)),
        Value::Enum {
            number: 2,
            label: None
        }
    );
    // The same field with another value type maps by the type.
    assert_eq!(
        value(&int_row(SnapshotField::ChargeState, 8, 4)),
        Value::Enum {
            number: 4,
            label: Some("ChargeStateCharging")
        }
    );
    assert_eq!(
        value(&int_row(SnapshotField::SentryMode, 13, 3)),
        Value::Enum {
            number: 3,
            label: Some("SentryModeStateArmed")
        }
    );
}

#[test]
fn values_map_by_their_stored_type() {
    let field = SnapshotField::SentryMode;
    assert_eq!(
        value(&StoredRow {
            bool_value: Some(false),
            ..row(field, "2026-12-06T11:00:00Z", 6)
        }),
        Value::Boolean(false)
    );
    assert_eq!(
        value(&int_row(field, 2, 7)),
        Value::Integer(7),
        "int32 is an integer, not an enum"
    );
    assert_eq!(
        value(&float(field, "2026-12-06T11:00:00Z", 0.0)),
        Value::Number(0.0)
    );
    assert_eq!(
        value(&StoredRow {
            float_value: Some(1.5),
            ..row(field, "2026-12-06T11:00:00Z", 4)
        }),
        Value::Number(1.5)
    );
    assert_eq!(
        value(&text_row(field, "2026-12-06T11:00:00Z", "12.3")),
        Value::Text {
            text: "12.3".to_owned(),
            truncated: false
        },
        "a text is never parsed"
    );
}

#[test]
fn the_invalid_marker_is_never_false_or_zero() {
    for flag in [true, false] {
        assert_eq!(
            value(&StoredRow {
                bool_value: Some(flag),
                ..row(SnapshotField::Locked, "2026-12-06T11:00:00Z", 10)
            }),
            Value::Invalid
        );
    }
}

#[test]
fn values_that_json_cannot_hold_are_marked_not_shown() {
    for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            value(&float(
                SnapshotField::Odometer,
                "2026-12-06T11:00:00Z",
                number
            )),
            Value::NotShown(NotShownReason::NotFinite)
        );
    }
    let limit = MAX_SAFE_INT;
    assert_eq!(
        value(&int_row(SnapshotField::Odometer, 3, limit)),
        Value::Integer(limit)
    );
    assert_eq!(
        value(&int_row(SnapshotField::Odometer, 3, -limit)),
        Value::Integer(-limit)
    );
    for number in [limit + 1, -limit - 1, i64::MIN, i64::MAX] {
        assert_eq!(
            value(&int_row(SnapshotField::Odometer, 3, number)),
            Value::NotShown(NotShownReason::IntegerOutOfRange)
        );
        assert_eq!(
            value(&int_row(SnapshotField::Gear, 9, number)),
            Value::NotShown(NotShownReason::IntegerOutOfRange)
        );
    }
}

#[test]
fn a_location_row_never_shows_coordinates() {
    // The SQL never reads latitude and longitude; even a row with a
    // location type of an allowlisted field is only marked.
    assert_eq!(
        value(&row(
            SnapshotField::LocatedAtHome,
            "2026-12-06T11:00:00Z",
            7
        )),
        Value::NotShown(NotShownReason::Location)
    );
}

#[test]
fn a_row_without_the_column_of_its_type_has_an_unexpected_form() {
    for value_type in [1, 2, 3, 4, 5, 6, 8, 9, 21, 31, 39, 0, -3] {
        assert_eq!(
            value(&row(
                SnapshotField::Gear,
                "2026-12-06T11:00:00Z",
                value_type
            )),
            Value::NotShown(NotShownReason::UnexpectedForm),
            "{value_type}"
        );
    }
}

#[test]
fn a_long_text_is_cut_at_a_character_boundary() {
    let exact = "v".repeat(MAX_TEXT_BYTES);
    assert_eq!(
        value(&text_row(SnapshotField::Version, NOW, &exact)),
        Value::Text {
            text: exact.clone(),
            truncated: false
        }
    );
    let long = format!("{exact}x");
    assert_eq!(
        value(&text_row(SnapshotField::Version, NOW, &long)),
        Value::Text {
            text: exact,
            truncated: true
        }
    );
    // 63 bytes and a 2-byte character: the cut drops the whole character.
    let multibyte = format!("{}é", "a".repeat(MAX_TEXT_BYTES - 1));
    assert_eq!(
        value(&text_row(SnapshotField::Version, NOW, &multibyte)),
        Value::Text {
            text: "a".repeat(MAX_TEXT_BYTES - 1),
            truncated: true
        }
    );
}

#[test]
fn doors_and_tires_are_flags_and_a_time_is_a_time_of_day() {
    let doors = json_row(
        SnapshotField::DoorState,
        21,
        &[
            ("DriverFront", JsonScalar::Bool(true)),
            ("DriverRear", JsonScalar::Bool(false)),
        ],
    );
    assert_eq!(
        value(&doors),
        Value::Flags(vec![
            ("DriverFront".to_owned(), true),
            ("DriverRear".to_owned(), false)
        ])
    );
    let tires = json_row(
        SnapshotField::TpmsSoftWarnings,
        39,
        &[("front_left", JsonScalar::Bool(false))],
    );
    assert_eq!(
        value(&tires),
        Value::Flags(vec![("front_left".to_owned(), false)])
    );
    let time = json_row(
        SnapshotField::SoftwareUpdateScheduledStartTime,
        31,
        &[
            ("hour", JsonScalar::Int(2)),
            ("minute", JsonScalar::Int(30)),
            ("second", JsonScalar::Int(0)),
        ],
    );
    assert_eq!(
        value(&time),
        Value::TimeOfDay {
            hour: 2,
            minute: 30,
            second: 0
        }
    );
}

#[test]
fn a_json_object_of_another_form_is_not_shown() {
    let unexpected = Value::NotShown(NotShownReason::UnexpectedForm);
    let field = SnapshotField::DoorState;
    assert_eq!(
        value(&json_row(field, 21, &[("DriverFront", JsonScalar::Int(1))])),
        unexpected
    );
    assert_eq!(
        value(&json_row(field, 21, &[("DriverFront", JsonScalar::Other)])),
        unexpected
    );
    assert_eq!(value(&json_row(field, 21, &[])), unexpected);
    let many: Vec<(String, JsonScalar)> = (0..=MAX_JSON_KEYS)
        .map(|index| (format!("k{index}"), JsonScalar::Bool(true)))
        .collect();
    assert_eq!(
        value(&StoredRow {
            json_value: Some(many),
            ..row(field, NOW, 21)
        }),
        unexpected
    );
    let long_key = "k".repeat(MAX_JSON_KEY_BYTES + 1);
    assert_eq!(
        value(&json_row(field, 39, &[(&long_key, JsonScalar::Bool(true))])),
        unexpected
    );
    let time = SnapshotField::SoftwareUpdateScheduledStartTime;
    assert_eq!(
        value(&json_row(
            time,
            31,
            &[("hour", JsonScalar::Int(2)), ("minute", JsonScalar::Int(3))]
        )),
        unexpected
    );
    assert_eq!(
        value(&json_row(
            time,
            31,
            &[
                ("hour", JsonScalar::Int(2)),
                ("minute", JsonScalar::Int(3)),
                ("seconds", JsonScalar::Int(4))
            ]
        )),
        unexpected
    );
    assert_eq!(
        value(&json_row(
            time,
            31,
            &[
                ("hour", JsonScalar::Int(i64::from(i32::MAX) + 1)),
                ("minute", JsonScalar::Int(3)),
                ("second", JsonScalar::Int(4))
            ]
        )),
        unexpected,
        "the proto fields are int32"
    );
    assert_eq!(
        value(&json_row(
            time,
            31,
            &[
                ("hour", JsonScalar::Bool(true)),
                ("minute", JsonScalar::Int(3)),
                ("second", JsonScalar::Int(4))
            ]
        )),
        unexpected
    );
}

#[test]
fn the_newest_row_before_now_is_the_reading() {
    let field = SnapshotField::Version;
    let rows = [
        text_row(field, "2026-12-06T10:00:00Z", "2026.38.4"),
        text_row(field, "2026-12-06T11:00:00Z", "2026.44.1"),
        // At `now` and later: not read (the bound of the battery tiles).
        text_row(field, NOW, "2026.50.0"),
        text_row(field, "2026-12-06T13:00:00Z", "2026.50.1"),
    ];
    let reading = view(&rows).reading(field).cloned().unwrap();
    assert_eq!(reading.created_at, at("2026-12-06T11:00:00Z"));
    assert_eq!(reading.received_at, at("2026-12-06T11:00:05Z"));
    assert_eq!(
        reading.value,
        Value::Text {
            text: "2026.44.1".to_owned(),
            truncated: false
        }
    );
}

/// A newer invalid marker hides an older value: the rules do not search
/// back (ADR 0020).
#[test]
fn a_newer_invalid_marker_is_the_reading_not_the_older_value() {
    let field = SnapshotField::Soc;
    let rows = [
        float(field, "2026-12-06T10:00:00Z", 80.0),
        StoredRow {
            bool_value: Some(true),
            ..row(field, "2026-12-06T11:00:00Z", 10)
        },
    ];
    assert_eq!(view(&rows).reading(field).unwrap().value, Value::Invalid);
}

/// Partial success: one row of an unexpected form among valid rows
/// changes only its own field.
#[test]
fn one_bad_row_among_valid_rows_changes_only_its_field() {
    let rows = [
        float(SnapshotField::Soc, "2026-12-06T11:00:00Z", 81.5),
        row(SnapshotField::Odometer, "2026-12-06T11:00:00Z", 5),
        float(SnapshotField::Odometer, "2026-12-06T10:00:00Z", 12_345.6),
        StoredRow {
            int_value: Some(1),
            ..row(SnapshotField::Version, "2026-12-06T11:00:00Z", 77)
        },
        text_row(SnapshotField::Version, "2026-12-06T10:00:00Z", "2026.44.1"),
    ];
    let snapshot = view(&rows);
    assert_eq!(
        snapshot.reading(SnapshotField::Soc).unwrap().value,
        Value::Number(81.5)
    );
    assert_eq!(
        snapshot.reading(SnapshotField::Odometer).unwrap().value,
        Value::NotShown(NotShownReason::UnexpectedForm)
    );
    assert_eq!(
        snapshot.reading(SnapshotField::Version).unwrap().value,
        Value::Enum {
            number: 1,
            label: None
        },
        "an unknown value type with an integer reads as an enum number"
    );
    assert_eq!(snapshot.reading(SnapshotField::Gear), None);
}

#[test]
fn a_field_without_a_row_is_missing_and_other_fields_are_ignored() {
    let rows = [StoredRow {
        field: 9999,
        ..float(SnapshotField::Soc, "2026-12-06T11:00:00Z", 1.0)
    }];
    let snapshot = view(&rows);
    assert_eq!(snapshot.readings.len(), SnapshotField::ALL.len());
    assert!(
        snapshot
            .readings
            .iter()
            .all(|(_, reading)| reading.is_none())
    );
    assert_eq!(snapshot.last_received_at, None);
    assert_eq!(snapshot.freshness, None);
    let order: Vec<SnapshotField> = snapshot.readings.iter().map(|(field, _)| *field).collect();
    assert_eq!(order, SnapshotField::ALL);
}

#[test]
fn the_connection_and_the_freshness_follow_the_battery_rules() {
    let connected = ConnectivityRow {
        connection_id: 1,
        created_at: at("2026-12-06T09:00:00Z"),
        status: STATUS_CONNECTED,
    };
    let disconnected = ConnectivityRow {
        status: STATUS_DISCONNECTED,
        ..connected
    };
    // The newest received_at of all fields: 11:40:05, 1195 s before now.
    let rows = [
        float(SnapshotField::Soc, "2026-12-06T11:40:00Z", 80.0),
        float(SnapshotField::Odometer, "2026-12-06T08:00:00Z", 1.0),
    ];
    let fresh = derive(at(NOW), VehicleCount::One(1), Some(connected), &rows).unwrap();
    assert_eq!(
        fresh.connection,
        Connection::Connected {
            at: at("2026-12-06T09:00:00Z")
        }
    );
    assert_eq!(fresh.last_received_at, Some(at("2026-12-06T11:40:05Z")));
    assert_eq!(fresh.freshness, Some(Freshness::Current));
    let old = [float(SnapshotField::Soc, "2026-12-06T11:00:00Z", 80.0)];
    let overdue = derive(at(NOW), VehicleCount::One(1), Some(connected), &old).unwrap();
    assert_eq!(overdue.freshness, Some(Freshness::Overdue));
    let asleep = derive(at(NOW), VehicleCount::One(1), Some(disconnected), &old).unwrap();
    assert_eq!(asleep.freshness, Some(Freshness::NotExpected));
    let unknown = derive(at(NOW), VehicleCount::One(1), None, &old).unwrap();
    assert_eq!(unknown.connection, Connection::None);
    assert_eq!(unknown.freshness, Some(Freshness::NotExpected));
}

#[test]
fn no_vehicle_is_an_empty_snapshot_and_two_vehicles_break_the_contract() {
    let rows = [float(SnapshotField::Soc, "2026-12-06T11:00:00Z", 80.0)];
    let empty = derive(at(NOW), VehicleCount::None, None, &rows).unwrap();
    assert!(empty.readings.iter().all(|(_, reading)| reading.is_none()));
    assert_eq!(empty.connection, Connection::None);
    assert_eq!(
        derive(at(NOW), VehicleCount::Many, None, &rows),
        Err(ContractViolation::SecondVehicle)
    );
}

proptest! {
    /// Any text gives at most 64 bytes, a prefix of the stored text, and a
    /// cut mark exactly when the stored text is longer.
    #[test]
    fn a_text_is_a_bounded_prefix(stored in "\\PC{0,80}") {
        let Value::Text { text, truncated } = value(&text_row(SnapshotField::Version, NOW, &stored)) else {
            return Err(TestCaseError::fail("not a text"));
        };
        prop_assert!(text.len() <= MAX_TEXT_BYTES);
        prop_assert!(stored.starts_with(&text));
        prop_assert_eq!(truncated, text.len() < stored.len());
        prop_assert!(truncated || text == stored);
    }

    /// No row gives a number that JSON cannot carry exactly.
    #[test]
    fn a_shown_number_is_finite_and_exact(
        value_type in 1_i16..60,
        int_value in proptest::option::of(any::<i64>()),
        float_value in proptest::option::of(any::<f64>()),
    ) {
        let stored = StoredRow {
            int_value,
            float_value,
            ..row(SnapshotField::Odometer, "2026-12-06T11:00:00Z", value_type)
        };
        match value(&stored) {
            Value::Number(number) => prop_assert!(number.is_finite()),
            Value::Integer(number) | Value::Enum { number, .. } => {
                prop_assert!(number.unsigned_abs() <= MAX_SAFE_INT.unsigned_abs());
            }
            _ => {}
        }
    }
}
