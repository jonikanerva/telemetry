//! The charge session rules and the snapshot summaries, with hand-written
//! expected values. The charge times and values of
//! `the_stored_interval_of_29_november_gives_its_energy` come from the
//! production aggregates of 7 December 2026 (issue #69).

use super::*;
use crate::battery::gaps::{EventKind, EventRow, EventSnapshot, Limited};
use crate::battery::{VehicleCount, Window};
use crate::consumption::{
    Before, DriveSample, Gear, GearInput, MAX_GEAR_ROWS, SampleInput, gear_input,
};
use crate::snapshot::summary::{
    DriveSummary, HISTORY_RANGE, History, Summaries, derive_summaries, last_session,
};
use crate::snapshot::{ENUM_LABELS, derive_view};

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

const NOW: &str = "2026-12-07T12:00:00Z";

const DISCONNECTED: i64 = 1;
const NO_POWER: i64 = 2;
const STARTING: i64 = 3;
const CHARGING: i64 = 4;
const COMPLETE: i64 = 5;
const STOPPED: i64 = 6;

fn raw(value_type: i16, int_value: Option<i64>) -> RawValue<'static> {
    RawValue {
        value_type,
        int_value,
        float_value: None,
        text_value: None,
        bool_value: if value_type == 10 { Some(true) } else { None },
    }
}

/// The readings of `(time, DetailedChargeState)` rows through the state
/// rule.
fn charges(before: ChargeBefore, rows: &[(&str, i64)]) -> ChargeInput {
    ChargeInput {
        before,
        readings: rows
            .iter()
            .filter_map(|(t, v)| charge_state(&raw(32, Some(*v))).map(|s| (at(t), s)))
            .collect(),
        truncated: false,
    }
}

fn starts(times: &[&str]) -> Vec<Timestamp> {
    times.iter().map(|t| at(t)).collect()
}

fn ended(start: &str, end: &str) -> Session {
    Session {
        start: at(start),
        end: SessionEnd::Ended(at(end)),
    }
}

#[test]
fn only_detailed_charge_state_numbers_1_to_6_are_readings() {
    // The names equal the enum of `vehicle_data.proto` (the snapshot test
    // checks the table against the proto).
    let (_, _, labels) = ENUM_LABELS
        .iter()
        .find(|(value_type, _, _)| *value_type == VALUE_TYPE_DETAILED_CHARGE_STATE)
        .unwrap();
    for number in 1..=6_i64 {
        let state = charge_state(&raw(32, Some(number))).unwrap();
        let label = labels[usize::try_from(number).unwrap()];
        assert_eq!(format!("DetailedChargeState{state:?}"), label);
    }
    assert_eq!(charge_state(&raw(32, Some(0))), None, "Unknown");
    assert_eq!(charge_state(&raw(32, Some(7))), None);
    assert_eq!(charge_state(&raw(32, None)), None);
    assert_eq!(charge_state(&raw(10, None)), None, "the invalid marker");
    // `ChargingState` of the field `ChargeState`, and a text.
    assert_eq!(charge_state(&raw(8, Some(CHARGING))), None);
    assert_eq!(charge_state(&raw(1, None)), None);
}

#[test]
fn the_row_limit_cuts_the_oldest_readings_and_the_start() {
    let newest_first = vec![
        (at("2026-12-07T03:00:00Z"), ChargeState::Complete),
        (at("2026-12-07T02:00:00Z"), ChargeState::Charging),
        (at("2026-12-07T01:00:00Z"), ChargeState::Starting),
    ];
    let before = Some((at("2026-12-06T01:00:00Z"), ChargeState::Disconnected));
    let cut = charge_input(before, newest_first.clone(), 2);
    assert_eq!(cut.before, ChargeBefore::Cut);
    assert!(cut.truncated);
    assert_eq!(cut.readings.first().unwrap().1, ChargeState::Charging);
    let whole = charge_input(before, newest_first, 3);
    assert_eq!(
        whole.before,
        ChargeBefore::Reading(at("2026-12-06T01:00:00Z"), ChargeState::Disconnected)
    );
    assert_eq!(whole.readings.len(), 3);
    assert!(!whole.truncated);
    assert_eq!(charge_input(None, vec![], 3).before, ChargeBefore::Nothing);
}

#[test]
fn a_session_starts_at_charging_not_at_starting() {
    let input = charges(
        ChargeBefore::Nothing,
        &[
            ("2026-12-06T22:00:00Z", STARTING),
            ("2026-12-06T22:00:40Z", CHARGING),
            ("2026-12-06T23:00:00Z", COMPLETE),
        ],
    );
    assert_eq!(
        sessions(&input, &[], None),
        [ended("2026-12-06T22:00:40Z", "2026-12-06T23:00:00Z")]
    );
    // Starting without Charging is no session.
    let only_starting = charges(
        ChargeBefore::Nothing,
        &[
            ("2026-12-06T22:00:00Z", STARTING),
            ("2026-12-06T22:01:00Z", STOPPED),
        ],
    );
    assert_eq!(sessions(&only_starting, &[], None), []);
}

#[test]
fn an_interrupted_charge_in_one_connection_is_one_session() {
    let input = charges(
        ChargeBefore::Reading(at("2026-12-06T21:00:00Z"), ChargeState::Disconnected),
        &[
            ("2026-12-06T22:00:00Z", STARTING),
            ("2026-12-06T22:00:30Z", CHARGING),
            ("2026-12-06T23:00:00Z", STOPPED),
            ("2026-12-06T23:20:00Z", NO_POWER),
            ("2026-12-06T23:40:00Z", STARTING),
            ("2026-12-06T23:40:30Z", CHARGING),
            // A repeated Charging changes nothing.
            ("2026-12-06T23:50:00Z", CHARGING),
            ("2026-12-07T03:00:00Z", COMPLETE),
        ],
    );
    assert_eq!(
        sessions(&input, &[], None),
        [ended("2026-12-06T22:00:30Z", "2026-12-07T03:00:00Z")]
    );
}

/// Two intervals with a pause from 22:30:00 to `next`.
fn pause_until(next: &str) -> ChargeInput {
    charges(
        ChargeBefore::Nothing,
        &[
            ("2026-12-06T22:00:00Z", CHARGING),
            ("2026-12-06T22:30:00Z", STOPPED),
            (next, CHARGING),
            ("2026-12-07T01:00:00Z", COMPLETE),
        ],
    )
}

#[test]
fn a_pause_below_one_hour_joins_the_intervals() {
    assert_eq!(
        sessions(&pause_until("2026-12-06T23:29:59Z"), &[], None),
        [ended("2026-12-06T22:00:00Z", "2026-12-07T01:00:00Z")]
    );
}

#[test]
fn a_pause_of_exactly_one_hour_joins_the_intervals() {
    assert_eq!(MAX_PAUSE, SignedDuration::from_hours(1));
    assert_eq!(
        sessions(&pause_until("2026-12-06T23:30:00Z"), &[], None),
        [ended("2026-12-06T22:00:00Z", "2026-12-07T01:00:00Z")]
    );
}

#[test]
fn a_pause_above_one_hour_splits_the_intervals() {
    assert_eq!(
        sessions(&pause_until("2026-12-06T23:30:00.000001Z"), &[], None),
        [
            ended("2026-12-06T22:00:00Z", "2026-12-06T22:30:00Z"),
            ended("2026-12-06T23:30:00.000001Z", "2026-12-07T01:00:00Z"),
        ]
    );
}

#[test]
fn a_long_pause_with_the_cable_connected_splits_the_intervals() {
    // The car stays on the charger with a 50 % limit and tops up for a
    // few minutes every few days. No Disconnected and no drive.
    let input = charges(
        ChargeBefore::Reading(at("2026-11-20T10:00:00Z"), ChargeState::Complete),
        &[
            ("2026-12-02T20:06:30Z", STARTING),
            ("2026-12-02T20:06:41Z", CHARGING),
            ("2026-12-02T20:13:23Z", COMPLETE),
            ("2026-12-06T01:40:20Z", STARTING),
            ("2026-12-06T01:40:25Z", CHARGING),
            ("2026-12-06T01:47:04Z", STOPPED),
        ],
    );
    assert_eq!(
        sessions(&input, &[], None),
        [
            ended("2026-12-02T20:06:41Z", "2026-12-02T20:13:23Z"),
            ended("2026-12-06T01:40:25Z", "2026-12-06T01:47:04Z"),
        ]
    );
}

#[test]
fn a_charge_without_an_end_is_in_progress() {
    let input = charges(
        ChargeBefore::Nothing,
        &[
            ("2026-12-07T10:00:00Z", STARTING),
            ("2026-12-07T10:00:30Z", CHARGING),
        ],
    );
    assert_eq!(
        sessions(&input, &[], None),
        [Session {
            start: at("2026-12-07T10:00:30Z"),
            end: SessionEnd::InProgress,
        }]
    );
    // An ended session before it stays ended.
    let after_pause = pause_until("2026-12-07T10:00:00Z");
    let mut readings = after_pause.readings.clone();
    readings.pop();
    let input = ChargeInput {
        readings,
        ..after_pause
    };
    assert_eq!(
        sessions(&input, &[], None),
        [
            ended("2026-12-06T22:00:00Z", "2026-12-06T22:30:00Z"),
            Session {
                start: at("2026-12-07T10:00:00Z"),
                end: SessionEnd::InProgress,
            },
        ]
    );
}

#[test]
fn a_drive_in_a_short_pause_divides_two_sessions() {
    let input = pause_until("2026-12-06T23:00:00Z");
    assert_eq!(
        sessions(&input, &starts(&["2026-12-06T22:40:00Z"]), None),
        [
            ended("2026-12-06T22:00:00Z", "2026-12-06T22:30:00Z"),
            ended("2026-12-06T23:00:00Z", "2026-12-07T01:00:00Z"),
        ]
    );
    // Without the drive, the two intervals are one session.
    assert_eq!(
        sessions(&input, &[], None),
        [ended("2026-12-06T22:00:00Z", "2026-12-07T01:00:00Z")]
    );
}

#[test]
fn a_disconnect_in_a_short_pause_divides_two_sessions() {
    let input = charges(
        ChargeBefore::Nothing,
        &[
            ("2026-12-06T22:00:00Z", CHARGING),
            ("2026-12-06T22:30:00Z", COMPLETE),
            ("2026-12-06T22:35:00Z", DISCONNECTED),
            ("2026-12-06T23:00:00Z", CHARGING),
            // A disconnect while charging ends the interval at its time.
            ("2026-12-06T23:30:00Z", DISCONNECTED),
        ],
    );
    assert_eq!(
        sessions(&input, &[], None),
        [
            ended("2026-12-06T22:00:00Z", "2026-12-06T22:30:00Z"),
            ended("2026-12-06T23:00:00Z", "2026-12-06T23:30:00Z"),
        ]
    );
    // Without the first disconnect, the two intervals are one session.
    let mut joined = input.clone();
    joined.readings.remove(2);
    assert_eq!(
        sessions(&joined, &[], None),
        [ended("2026-12-06T22:00:00Z", "2026-12-06T23:30:00Z")]
    );
}

#[test]
fn a_drive_start_inside_an_interval_gives_an_unknown_end() {
    let input = charges(ChargeBefore::Nothing, &[("2026-12-06T22:00:00Z", CHARGING)]);
    assert_eq!(
        sessions(&input, &starts(&["2026-12-07T08:00:00Z"]), None),
        [Session {
            start: at("2026-12-06T22:00:00Z"),
            end: SessionEnd::Unknown(at("2026-12-07T08:00:00Z")),
        }]
    );
}

#[test]
fn a_session_open_at_the_range_start_is_left_out_until_a_boundary() {
    // Two intervals that one pause of 30 minutes joins, then a pause
    // longer than one hour.
    let rows = [
        ("2026-12-06T01:00:00Z", CHARGING),
        ("2026-12-06T01:30:00Z", COMPLETE),
        ("2026-12-06T02:00:00Z", CHARGING),
        ("2026-12-06T02:30:00Z", COMPLETE),
        ("2026-12-06T22:00:00Z", CHARGING),
        ("2026-12-06T23:00:00Z", COMPLETE),
    ];
    let late = ended("2026-12-06T22:00:00Z", "2026-12-06T23:00:00Z");
    // The session of the first two intervals can have started before the
    // range: the last interval before the range can have ended at the
    // time of the newest reading before it, or the session still charges.
    for before in [
        ChargeBefore::Reading(at("2026-12-06T00:30:00Z"), ChargeState::Complete),
        ChargeBefore::Reading(at("2026-12-06T00:00:00Z"), ChargeState::Stopped),
        ChargeBefore::Reading(at("2026-12-05T10:00:00Z"), ChargeState::Charging),
        ChargeBefore::Cut,
    ] {
        let input = charges(before, &rows);
        assert_eq!(sessions(&input, &[], None), [late], "{before:?}");
        // A drive in the short pause ends the open session.
        assert_eq!(
            sessions(&input, &starts(&["2026-12-06T01:40:00Z"]), None),
            [ended("2026-12-06T02:00:00Z", "2026-12-06T02:30:00Z"), late],
            "{before:?}"
        );
    }
    // The start is in the range after no reading, a disconnect, or a
    // pause longer than one hour after the newest reading before it.
    for before in [
        ChargeBefore::Nothing,
        ChargeBefore::Reading(at("2026-12-05T10:00:00Z"), ChargeState::Disconnected),
        ChargeBefore::Reading(at("2026-12-05T23:59:59Z"), ChargeState::Complete),
    ] {
        assert_eq!(
            sessions(&charges(before, &rows), &[], None),
            [ended("2026-12-06T01:00:00Z", "2026-12-06T02:30:00Z"), late],
            "{before:?}"
        );
    }
}

#[test]
fn unknown_and_invalid_rows_are_no_reading() {
    let mut input = charges(
        ChargeBefore::Nothing,
        &[
            ("2026-12-06T22:00:00Z", CHARGING),
            ("2026-12-06T22:10:00Z", 0),
            ("2026-12-06T23:00:00Z", COMPLETE),
        ],
    );
    assert_eq!(input.readings.len(), 2);
    assert_eq!(
        sessions(&input, &[], None),
        [ended("2026-12-06T22:00:00Z", "2026-12-06T23:00:00Z")]
    );
    input.readings.clear();
    assert_eq!(sessions(&input, &[], None), []);
}

// The summaries.

fn s(field: ValueField, t: &str, value: f64) -> DriveSample {
    DriveSample {
        field,
        at: at(t),
        value,
    }
}

use ValueField::{EnergyRemaining as E, Odometer as O, Soc};

fn samples(samples: Vec<DriveSample>) -> SampleInput {
    SampleInput {
        samples,
        cut_at: None,
    }
}

fn window() -> Window {
    Window::ending_at(HISTORY_RANGE, at(NOW)).unwrap()
}

fn gears(before: Before, rows: &[(&str, Gear)]) -> GearInput {
    GearInput {
        before,
        readings: rows.iter().map(|(t, g)| (at(t), *g)).collect(),
        truncated: false,
    }
}

fn empty() -> History {
    History::empty(window())
}

fn loss(first: &str, last: &str) -> EventSnapshot {
    EventSnapshot {
        losses: Limited {
            items: vec![EventRow {
                run_id: 1,
                occurred_at: at(last),
                kind: EventKind::RecordsDropped,
                reason: Some("queue_full".to_owned()),
                dropped_count: Some(3),
                first_received_at: Some(at(first)),
                last_received_at: Some(at(last)),
            }],
            truncated: false,
        },
        ..EventSnapshot::default()
    }
}

#[test]
fn no_data_at_all_gives_no_summary() {
    assert_eq!(derive_summaries(&empty()).unwrap(), Summaries::default());
    // No vehicle: no summary, whatever the history holds.
    let full = History {
        gears: gears(
            Before::Nothing,
            &[
                ("2026-12-07T08:00:00Z", Gear::Moving),
                ("2026-12-07T08:30:00Z", Gear::Park),
            ],
        ),
        ..empty()
    };
    let view = derive_view(at(NOW), VehicleCount::None, None, &[], &full).unwrap();
    assert_eq!(view.summaries, Summaries::default());
}

#[test]
fn the_stored_interval_of_29_november_gives_its_energy() {
    // Interval 2 of the aggregates: the newest samples at or before each
    // boundary. Times in UTC (+02 in the aggregates).
    let history = History {
        window: Window::ending_at(HISTORY_RANGE, at("2026-12-01T00:00:00Z")).unwrap(),
        charges: charges(
            ChargeBefore::Nothing,
            &[
                ("2026-11-29T19:59:30Z", STARTING),
                ("2026-11-29T20:00:02.49223Z", CHARGING),
                ("2026-11-29T20:16:42.49201Z", COMPLETE),
            ],
        ),
        charge_samples: samples(vec![
            s(Soc, "2026-11-29T19:59:00Z", 47.777_234_978_016_61),
            s(E, "2026-11-29T19:58:00Z", 41.759_999_066_591_26),
            s(Soc, "2026-11-29T20:16:30Z", 49.975_574_010_747_44),
            s(E, "2026-11-29T20:16:20Z", 42.999_999_038_875_1),
        ]),
        ..empty()
    };
    let charge = derive_summaries(&history).unwrap().last_charge.unwrap();
    assert_eq!(charge.start, at("2026-11-29T20:00:02.49223Z"));
    assert_eq!(
        charge.end,
        SessionEnd::Ended(at("2026-11-29T20:16:42.49201Z"))
    );
    assert_eq!(charge.duration.unwrap().as_secs(), 999);
    assert_eq!(charge.soc_start, Some(47.777_234_978_016_61));
    assert_eq!(charge.soc_end, Some(49.975_574_010_747_44));
    let energy = charge.energy_added_kwh.unwrap();
    assert!((energy - 1.24).abs() < 1e-6, "{energy}");
    assert!(!charge.data_loss);
}

#[test]
fn the_stored_top_ups_are_four_sessions_and_the_last_has_its_own_values() {
    // The shape of the production aggregates of 7 December 2026: four
    // top-ups of a few minutes, days apart, with no Disconnected and no
    // drive. Times in UTC (+02 in the aggregates); the values of the last
    // top-up are the aggregates, the other values are synthetic.
    let history = History {
        charges: charges(
            ChargeBefore::Nothing,
            &[
                ("2026-11-27T10:00:00Z", COMPLETE),
                ("2026-11-29T04:59:00Z", STARTING),
                ("2026-11-29T04:59:09.056745Z", CHARGING),
                ("2026-11-29T05:00:00.521985Z", COMPLETE),
                ("2026-11-29T19:59:50Z", STARTING),
                ("2026-11-29T20:00:02.49223Z", CHARGING),
                ("2026-11-29T20:16:42.49201Z", STOPPED),
                ("2026-12-02T20:06:30Z", STARTING),
                ("2026-12-02T20:06:41.018437Z", CHARGING),
                ("2026-12-02T20:13:23.018039Z", COMPLETE),
                ("2026-12-06T01:40:10Z", STARTING),
                ("2026-12-06T01:40:25.29164Z", CHARGING),
                ("2026-12-06T01:47:04.877905Z", COMPLETE),
            ],
        ),
        charge_samples: samples(vec![
            // Values of the first top-up: they must not reach the last.
            s(E, "2026-11-29T04:58:00Z", 41.999_999_061_226_845),
            s(Soc, "2026-11-29T04:58:00Z", 48.094_772_838_299_946),
            s(E, "2026-12-06T01:40:20Z", 42.119_999_058_544_636),
            s(Soc, "2026-12-06T01:40:23Z", 48.534_440_644_846_114),
            s(E, "2026-12-06T01:47:00Z", 43.119_999_036_192_894),
            s(Soc, "2026-12-06T01:47:04.877905Z", 49.658_036_150_464_09),
        ]),
        ..empty()
    };
    let drive_starts: Vec<Timestamp> = Vec::new();
    assert_eq!(
        sessions(&history.charges, &drive_starts, None),
        [
            ended("2026-11-29T04:59:09.056745Z", "2026-11-29T05:00:00.521985Z"),
            ended("2026-11-29T20:00:02.49223Z", "2026-11-29T20:16:42.49201Z"),
            ended("2026-12-02T20:06:41.018437Z", "2026-12-02T20:13:23.018039Z"),
            ended("2026-12-06T01:40:25.29164Z", "2026-12-06T01:47:04.877905Z"),
        ]
    );
    let charge = derive_summaries(&history).unwrap().last_charge.unwrap();
    assert_eq!(charge.start, at("2026-12-06T01:40:25.29164Z"));
    assert_eq!(
        charge.end,
        SessionEnd::Ended(at("2026-12-06T01:47:04.877905Z"))
    );
    assert_eq!(charge.duration.unwrap().as_secs(), 399);
    assert_eq!(charge.soc_start, Some(48.534_440_644_846_114));
    assert_eq!(charge.soc_end, Some(49.658_036_150_464_09));
    let energy = charge.energy_added_kwh.unwrap();
    assert!((energy - 1.0).abs() < 1e-6, "{energy}");
    assert!(!charge.data_loss);
}

#[test]
fn a_missing_boundary_value_is_unknown_never_zero() {
    let history = History {
        charges: charges(
            ChargeBefore::Nothing,
            &[
                ("2026-12-06T22:00:00Z", CHARGING),
                ("2026-12-06T23:00:00Z", COMPLETE),
            ],
        ),
        // `Soc` at both ends; `EnergyRemaining` only more than one hour
        // before the start and after the end.
        charge_samples: samples(vec![
            s(Soc, "2026-12-06T21:59:00Z", 40.0),
            s(Soc, "2026-12-06T22:59:00Z", 60.0),
            s(E, "2026-12-06T20:59:59Z", 30.0),
            s(E, "2026-12-06T23:00:01Z", 45.0),
        ]),
        ..empty()
    };
    let charge = derive_summaries(&history).unwrap().last_charge.unwrap();
    assert_eq!((charge.soc_start, charge.soc_end), (Some(40.0), Some(60.0)));
    assert_eq!(charge.energy_added_kwh, None);
    // A cut of the value rows makes every value unknown.
    let cut = History {
        charge_samples: SampleInput {
            cut_at: Some(at("2026-12-06T21:59:00Z")),
            ..history.charge_samples.clone()
        },
        ..history
    };
    let charge = derive_summaries(&cut).unwrap().last_charge.unwrap();
    assert_eq!((charge.soc_start, charge.soc_end), (None, None));
    assert_eq!(charge.energy_added_kwh, None);
}

#[test]
fn a_session_without_a_sample_inside_has_no_end_value_never_zero() {
    // The only samples lie before the start, inside the lookback: the
    // start values exist, the end values and the energy are unknown.
    let history = History {
        charges: charges(
            ChargeBefore::Nothing,
            &[
                ("2026-12-06T22:00:00Z", CHARGING),
                ("2026-12-06T23:00:00Z", COMPLETE),
            ],
        ),
        charge_samples: samples(vec![
            s(Soc, "2026-12-06T21:59:00Z", 40.0),
            s(E, "2026-12-06T21:59:00Z", 30.0),
        ]),
        ..empty()
    };
    let charge = derive_summaries(&history).unwrap().last_charge.unwrap();
    assert_eq!((charge.soc_start, charge.soc_end), (Some(40.0), None));
    assert_eq!(charge.energy_added_kwh, None);
    // Without a sample at or before the start, the first sample inside is
    // no start value.
    let late = History {
        charge_samples: samples(vec![
            s(E, "2026-12-06T22:10:00Z", 31.0),
            s(E, "2026-12-06T23:00:00Z", 45.0),
        ]),
        ..history
    };
    let charge = derive_summaries(&late).unwrap().last_charge.unwrap();
    assert_eq!(charge.energy_added_kwh, None);
}

#[test]
fn a_session_without_an_end_has_only_start_values() {
    let history = History {
        charges: charges(ChargeBefore::Nothing, &[("2026-12-07T10:00:00Z", CHARGING)]),
        charge_samples: samples(vec![
            s(Soc, "2026-12-07T09:59:00Z", 40.0),
            s(E, "2026-12-07T09:59:00Z", 30.0),
            s(Soc, "2026-12-07T11:00:00Z", 60.0),
        ]),
        ..empty()
    };
    let charge = derive_summaries(&history).unwrap().last_charge.unwrap();
    assert_eq!(charge.end, SessionEnd::InProgress);
    assert_eq!(charge.duration, None);
    assert_eq!((charge.soc_start, charge.soc_end), (Some(40.0), None));
    assert_eq!(charge.energy_added_kwh, None);
    // Only a sample at or before the start is a start value.
    let late = History {
        charge_samples: samples(vec![s(Soc, "2026-12-07T10:00:01Z", 41.0)]),
        ..history
    };
    let charge = derive_summaries(&late).unwrap().last_charge.unwrap();
    assert_eq!(charge.soc_start, None);
    assert_eq!(
        sample_window(Session {
            start: at("2026-12-07T10:00:00Z"),
            end: SessionEnd::InProgress,
        }),
        (at("2026-12-07T09:00:00Z"), at("2026-12-07T10:00:00Z"))
    );
}

#[test]
fn a_negative_energy_stays_negative() {
    // The first stored interval: 51 s, `EnergyRemaining` fell.
    let history = History {
        charges: charges(
            ChargeBefore::Nothing,
            &[
                ("2026-12-06T04:59:09Z", CHARGING),
                ("2026-12-06T05:00:00Z", COMPLETE),
            ],
        ),
        charge_samples: samples(vec![
            s(E, "2026-12-06T04:58:00Z", 42.0),
            s(E, "2026-12-06T04:59:50Z", 41.88),
        ]),
        ..empty()
    };
    let energy = derive_summaries(&history)
        .unwrap()
        .last_charge
        .unwrap()
        .energy_added_kwh
        .unwrap();
    assert!((energy + 0.12).abs() < 1e-9, "{energy}");
}

#[test]
fn the_last_drive_uses_the_drive_rule_and_marks_a_loss() {
    let history = History {
        gears: gears(
            Before::Nothing,
            &[
                ("2026-12-06T08:00:00Z", Gear::Moving),
                ("2026-12-06T08:30:00Z", Gear::Park),
                ("2026-12-07T08:00:00Z", Gear::Moving),
                ("2026-12-07T08:30:00Z", Gear::Park),
            ],
        ),
        drive_samples: samples(vec![
            s(O, "2026-12-07T07:59:00Z", 1000.0),
            s(O, "2026-12-07T08:30:00Z", 1012.5),
            s(E, "2026-12-07T07:59:00Z", 60.0),
            s(E, "2026-12-07T08:30:00Z", 57.0),
            s(Soc, "2026-12-07T07:59:00Z", 80.0),
            s(Soc, "2026-12-07T08:29:00Z", 76.0),
        ]),
        events: loss("2026-12-07T08:10:00Z", "2026-12-07T08:12:00Z"),
        ..empty()
    };
    let DriveSummary {
        drive,
        soc_start,
        soc_end,
    } = derive_summaries(&history).unwrap().last_drive.unwrap();
    assert_eq!(drive.start, at("2026-12-07T08:00:00Z"));
    assert_eq!(drive.end, Some(at("2026-12-07T08:30:00Z")));
    assert_eq!(drive.distance_mi, Some(12.5));
    assert_eq!(drive.energy_kwh, Some(3.0));
    assert_eq!((soc_start, soc_end), (Some(80.0), Some(76.0)));
    assert!(drive.data_loss, "a recorded loss inside the drive");
    // The same drive equals the rule of the consumption view.
    let reference = crate::consumption::drive(
        crate::consumption::Period {
            start: drive.start,
            end: drive.end,
        },
        &history.drive_samples.samples,
    );
    assert_eq!(drive.distance_mi, reference.distance_mi);
    assert_eq!(drive.wh_per_km, reference.wh_per_km);
}

#[test]
fn a_drive_with_a_gap_in_its_values_has_unknown_values() {
    // No Odometer sample at or after the end: the distance is unknown.
    let history = History {
        gears: gears(
            Before::Nothing,
            &[
                ("2026-12-07T08:00:00Z", Gear::Moving),
                ("2026-12-07T08:30:00Z", Gear::Park),
            ],
        ),
        drive_samples: samples(vec![s(E, "2026-12-07T08:15:00Z", 59.0)]),
        ..empty()
    };
    let last = derive_summaries(&history).unwrap().last_drive.unwrap();
    assert_eq!(last.drive.distance_mi, None);
    assert_eq!(last.drive.energy_kwh, None);
    assert_eq!((last.soc_start, last.soc_end), (None, None));
    assert!(!last.drive.data_loss);
}

#[test]
fn an_ongoing_drive_is_the_last_drive_without_values() {
    let history = History {
        gears: gears(
            Before::Reading(Gear::Park),
            &[("2026-12-07T11:50:00Z", Gear::Moving)],
        ),
        drive_samples: samples(vec![s(O, "2026-12-07T11:49:00Z", 1000.0)]),
        ..empty()
    };
    let last = derive_summaries(&history).unwrap().last_drive.unwrap();
    assert_eq!(last.drive.end, None);
    assert_eq!(last.drive.distance_mi, None);
    assert_eq!(last.soc_start, None);
    // A drive that continues from before the range is not in it.
    let continued = History {
        gears: gears(
            Before::Reading(Gear::Moving),
            &[("2026-12-07T08:30:00Z", Gear::Park)],
        ),
        ..empty()
    };
    assert_eq!(derive_summaries(&continued).unwrap().last_drive, None);
}

#[test]
fn the_last_session_splits_at_the_drives_of_the_gear_input() {
    let gears = gear_input(
        Some(Gear::Park),
        vec![
            (at("2026-12-06T08:30:00Z"), Gear::Park),
            (at("2026-12-06T08:00:00Z"), Gear::Moving),
        ],
        10,
    );
    // A pause of 50 minutes: only the drive divides the sessions.
    let charges = charges(
        ChargeBefore::Nothing,
        &[
            ("2026-12-06T07:00:00Z", CHARGING),
            ("2026-12-06T07:50:00Z", COMPLETE),
            ("2026-12-06T08:40:00Z", CHARGING),
            ("2026-12-06T09:00:00Z", COMPLETE),
        ],
    );
    assert_eq!(
        last_session(&charges, &gears),
        Some(ended("2026-12-06T08:40:00Z", "2026-12-06T09:00:00Z"))
    );
}

#[test]
fn a_drive_soc_at_a_boundary_instant_is_a_boundary_value() {
    // One `Soc` sample exactly at the return to Park: the end value.
    let ended = History {
        gears: gears(
            Before::Nothing,
            &[
                ("2026-12-07T08:00:00Z", Gear::Moving),
                ("2026-12-07T08:30:00Z", Gear::Park),
            ],
        ),
        drive_samples: samples(vec![s(Soc, "2026-12-07T08:30:00Z", 48.0)]),
        ..empty()
    };
    let last = derive_summaries(&ended).unwrap().last_drive.unwrap();
    assert_eq!((last.soc_start, last.soc_end), (None, Some(48.0)));
    // One `Soc` sample exactly at the start: the start value, also while
    // the drive is in progress.
    let at_start = History {
        drive_samples: samples(vec![s(Soc, "2026-12-07T08:00:00Z", 48.0)]),
        ..ended.clone()
    };
    let last = derive_summaries(&at_start).unwrap().last_drive.unwrap();
    assert_eq!((last.soc_start, last.soc_end), (Some(48.0), None));
    let ongoing = History {
        gears: gears(
            Before::Reading(Gear::Park),
            &[("2026-12-07T11:50:00Z", Gear::Moving)],
        ),
        drive_samples: samples(vec![
            s(Soc, "2026-12-07T11:50:00Z", 48.0),
            s(Soc, "2026-12-07T11:55:00Z", 47.0),
        ]),
        ..empty()
    };
    let last = derive_summaries(&ongoing).unwrap().last_drive.unwrap();
    assert_eq!(last.drive.end, None);
    assert_eq!((last.soc_start, last.soc_end), (Some(48.0), None));
    assert_eq!(
        crate::snapshot::summary::drive_window(crate::consumption::Period {
            start: at("2026-12-07T11:50:00Z"),
            end: None,
        }),
        (at("2026-12-07T10:50:00Z"), at("2026-12-07T11:50:00Z"))
    );
}

/// The start of the range of [`window`].
const FROM: &str = "2026-11-07T12:00:00Z";

#[test]
fn a_drive_before_the_range_start_divides_a_charge_at_the_range_start() {
    assert_eq!(window().from(), at(FROM));
    // Complete 5 minutes before the range, a drive 2 minutes before it,
    // and Charging exactly at the range start.
    let before = ChargeBefore::Reading(at("2026-11-07T11:55:00Z"), ChargeState::Complete);
    assert_eq!(gear_from(before, at(FROM)), at("2026-11-07T11:55:00Z"));
    let charges = charges(
        before,
        &[(FROM, CHARGING), ("2026-11-07T12:30:00Z", COMPLETE)],
    );
    let with_drive = History {
        gears: gears(
            Before::Reading(Gear::Park),
            &[
                ("2026-11-07T11:58:00Z", Gear::Moving),
                ("2026-11-07T11:59:00Z", Gear::Park),
            ],
        ),
        charges: charges.clone(),
        ..empty()
    };
    let summaries = derive_summaries(&with_drive).unwrap();
    assert_eq!(
        summaries.last_charge.map(|c| (c.start, c.end)),
        Some((at(FROM), SessionEnd::Ended(at("2026-11-07T12:30:00Z"))))
    );
    // The drive starts before the range: it is not the last drive.
    assert_eq!(summaries.last_drive, None);
    // Without the drive the session can have started before the range.
    let without_drive = History {
        gears: gears(Before::Reading(Gear::Park), &[]),
        charges,
        ..empty()
    };
    assert_eq!(derive_summaries(&without_drive).unwrap().last_charge, None);
    // The Gear input starts earlier only when a drive can matter.
    for (before, from) in [
        (
            ChargeBefore::Reading(at("2026-11-07T11:00:00Z"), ChargeState::Stopped),
            "2026-11-07T11:00:00Z",
        ),
        (
            ChargeBefore::Reading(at("2026-11-07T10:59:59Z"), ChargeState::Stopped),
            FROM,
        ),
        (
            ChargeBefore::Reading(at("2026-10-01T00:00:00Z"), ChargeState::Charging),
            "2026-10-01T00:00:00Z",
        ),
        (
            ChargeBefore::Reading(at("2026-11-07T11:59:00Z"), ChargeState::Disconnected),
            FROM,
        ),
        (ChargeBefore::Nothing, FROM),
        (ChargeBefore::Cut, FROM),
    ] {
        assert_eq!(gear_from(before, at(FROM)), at(from), "{before:?}");
    }
}

/// `count` readings of `state`, one each second from `first`, newest
/// first.
fn every_second(first: &str, count: u32, state: ChargeState) -> Vec<(Timestamp, ChargeState)> {
    let first = at(first);
    let mut readings: Vec<_> = (0..i64::from(count))
        .map(|second| {
            (
                first
                    .checked_add(SignedDuration::from_secs(second))
                    .unwrap(),
                state,
            )
        })
        .collect();
    readings.reverse();
    readings
}

#[test]
fn a_cut_of_the_charge_rows_never_gives_another_start() {
    // A drive, then MAX_CHARGE_ROWS + 1 Charging readings.
    let gears = gears(
        Before::Reading(Gear::Park),
        &[
            ("2026-12-06T08:00:00Z", Gear::Moving),
            ("2026-12-06T08:30:00Z", Gear::Park),
        ],
    );
    let before = Some((at("2026-12-06T07:00:00Z"), ChargeState::Disconnected));
    let count = u32::try_from(MAX_CHARGE_ROWS + 1).unwrap();
    let readings = every_second("2026-12-06T09:00:00Z", count, ChargeState::Charging);
    let full = charge_input(before, readings.clone(), MAX_CHARGE_ROWS + 1);
    let start = at("2026-12-06T09:00:00Z");
    assert_eq!(
        last_session(&full, &gears),
        Some(Session {
            start,
            end: SessionEnd::InProgress,
        })
    );
    // The cut leaves out the first reading. The drive before the cut does
    // not settle the state at the cut: the start is not known.
    let cut = charge_input(before, readings, MAX_CHARGE_ROWS);
    assert!(cut.truncated);
    assert_eq!(last_session(&cut, &gears), None);
    // A session after a boundary behind the cut is known again.
    let mut later = every_second("2026-12-06T09:00:00Z", count, ChargeState::Charging);
    later.insert(0, (at("2026-12-06T16:00:00Z"), ChargeState::Complete));
    later.insert(0, (at("2026-12-06T18:00:00Z"), ChargeState::Charging));
    let cut = charge_input(before, later, MAX_CHARGE_ROWS);
    assert_eq!(
        last_session(&cut, &gears),
        Some(Session {
            start: at("2026-12-06T18:00:00Z"),
            end: SessionEnd::InProgress,
        })
    );
}

#[test]
fn starting_before_a_gear_cut_can_still_belong_to_an_earlier_charge() {
    let input = charges(
        ChargeBefore::Nothing,
        &[
            ("2026-12-06T09:30:00Z", CHARGING),
            ("2026-12-06T09:55:00Z", COMPLETE),
            ("2026-12-06T09:58:00Z", STARTING),
            ("2026-12-06T10:02:00Z", CHARGING),
            ("2026-12-06T10:07:00Z", COMPLETE),
        ],
    );
    let cut = at("2026-12-06T10:00:00Z");
    // A drive in the short pause could have been cut.
    assert_eq!(sessions(&input, &[], Some(cut)), []);
    // A known drive start at the cut ends the earlier session.
    assert_eq!(
        sessions(&input, &[cut], Some(cut)),
        [ended("2026-12-06T10:02:00Z", "2026-12-06T10:07:00Z")]
    );
}

#[test]
fn a_cut_of_the_gear_rows_never_joins_two_sessions() {
    // Two intervals 30 minutes apart with a drive between them, then
    // MAX_GEAR_ROWS later Park readings.
    let charges = charges(
        ChargeBefore::Nothing,
        &[
            ("2026-12-06T08:00:00Z", CHARGING),
            ("2026-12-06T08:20:00Z", COMPLETE),
            ("2026-12-06T08:50:00Z", CHARGING),
            ("2026-12-06T09:00:00Z", COMPLETE),
        ],
    );
    let parks = u32::try_from(MAX_GEAR_ROWS).unwrap();
    let mut newest_first: Vec<(Timestamp, Gear)> =
        every_second("2026-12-06T10:00:00Z", parks, ChargeState::Complete)
            .into_iter()
            .map(|(at, _)| (at, Gear::Park))
            .collect();
    newest_first.push((at("2026-12-06T08:40:00Z"), Gear::Park));
    newest_first.push((at("2026-12-06T08:30:00Z"), Gear::Moving));
    let full = gear_input(Some(Gear::Park), newest_first.clone(), MAX_GEAR_ROWS + 2);
    assert_eq!(
        last_session(&charges, &full),
        Some(ended("2026-12-06T08:50:00Z", "2026-12-06T09:00:00Z"))
    );
    // The cut leaves out the drive: the session is not known.
    let cut = gear_input(Some(Gear::Park), newest_first.clone(), MAX_GEAR_ROWS);
    assert!(cut.truncated);
    assert_eq!(last_session(&charges, &cut), None);
    // A session after the cut point is known.
    let mut after = charges.clone();
    after.readings.extend([
        (at("2026-12-06T16:00:00Z"), ChargeState::Charging),
        (at("2026-12-06T16:10:00Z"), ChargeState::Complete),
    ]);
    assert_eq!(
        last_session(&after, &cut),
        Some(ended("2026-12-06T16:00:00Z", "2026-12-06T16:10:00Z"))
    );
}

#[test]
fn a_loss_meets_a_session_only_inside_its_own_span() {
    // A drive starts while the car still reports Charging: the end is
    // unknown, and the drive start is the latest possible end.
    let history = History {
        gears: gears(
            Before::Reading(Gear::Park),
            &[
                ("2026-12-06T23:00:00Z", Gear::Moving),
                ("2026-12-06T23:30:00Z", Gear::Park),
            ],
        ),
        charges: charges(ChargeBefore::Nothing, &[("2026-12-06T22:00:00Z", CHARGING)]),
        ..empty()
    };
    let session = last_session(&history.charges, &history.gears).unwrap();
    assert_eq!(session.end, SessionEnd::Unknown(at("2026-12-06T23:00:00Z")));
    assert_eq!(
        loss_span(session, at(NOW)),
        (at("2026-12-06T22:00:00Z"), at("2026-12-06T23:00:00Z"))
    );
    // The only loss lies after the return to Park.
    let after = History {
        events: loss("2026-12-06T23:40:00Z", "2026-12-06T23:41:00Z"),
        ..history.clone()
    };
    let charge = derive_summaries(&after).unwrap().last_charge.unwrap();
    assert!(!charge.data_loss);
    assert_eq!(charge.duration, None);
    // A loss strictly after the drive start does not meet it either; a
    // loss at the drive start does.
    let just_after = History {
        events: loss("2026-12-06T23:00:00.000001Z", "2026-12-06T23:01:00Z"),
        ..history.clone()
    };
    assert!(
        !derive_summaries(&just_after)
            .unwrap()
            .last_charge
            .unwrap()
            .data_loss
    );
    let at_start = History {
        events: loss("2026-12-06T22:50:00Z", "2026-12-06T23:00:00Z"),
        ..history.clone()
    };
    assert!(
        derive_summaries(&at_start)
            .unwrap()
            .last_charge
            .unwrap()
            .data_loss
    );
    // A charge in progress spans to the end of the range.
    let open = History {
        gears: gears(Before::Reading(Gear::Park), &[]),
        events: loss("2026-12-07T11:00:00Z", "2026-12-07T11:01:00Z"),
        ..history
    };
    let charge = derive_summaries(&open).unwrap().last_charge.unwrap();
    assert_eq!(charge.end, SessionEnd::InProgress);
    assert!(charge.data_loss);
}

#[test]
fn every_loss_row_reaches_the_summary_check() {
    // 500 losses before the session and one inside it: the uncut rows of
    // `select_losses` mark it; the loss moved after the end does not.
    let row = |first: &str, last: &str| loss(first, last).losses.items.remove(0);
    let mut rows: Vec<EventRow> = (0..500)
        .map(|_| row("2026-12-01T10:00:00Z", "2026-12-01T10:01:00Z"))
        .collect();
    rows.push(row("2026-12-06T22:10:00Z", "2026-12-06T22:11:00Z"));
    let history = History {
        charges: charges(
            ChargeBefore::Nothing,
            &[
                ("2026-12-06T22:00:00Z", CHARGING),
                ("2026-12-06T23:00:00Z", COMPLETE),
            ],
        ),
        events: crate::snapshot::summary::select_losses(&rows),
        ..empty()
    };
    assert!(
        derive_summaries(&history)
            .unwrap()
            .last_charge
            .unwrap()
            .data_loss
    );
    if let Some(last) = rows.last_mut() {
        *last = row("2026-12-06T23:00:01Z", "2026-12-06T23:01:00Z");
    }
    let moved = History {
        events: crate::snapshot::summary::select_losses(&rows),
        ..history
    };
    assert!(
        !derive_summaries(&moved)
            .unwrap()
            .last_charge
            .unwrap()
            .data_loss
    );
    assert_eq!(
        crate::snapshot::summary::loss_spans(
            None,
            Some(ended("2026-12-06T22:00:00Z", "2026-12-06T23:00:00Z")),
            at(NOW)
        ),
        [(at("2026-12-06T22:00:00Z"), at("2026-12-06T23:00:00Z"))]
    );
}
