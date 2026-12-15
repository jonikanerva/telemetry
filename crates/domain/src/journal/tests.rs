use super::*;
use crate::battery::gaps::{CountUnit, GapCount, GapKind};
use crate::charge::{ChargeState, charge_input};
use crate::consumption::{DriveSample, Gear, gear_input};

use ChargeState::{Charging, Complete, Disconnected, Starting};
use Gear::{Moving, Park};
use ValueField::{EnergyRemaining as Energy, Odometer, OutsideTemp, Soc};

// Seconds relative to a supplied calendar boundary.
fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

fn entries(
    gears: &GearInput,
    charges: &ChargeInput,
    samples: &Samples,
    gaps: &[Gap],
    days: &[(Timestamp, Timestamp)],
) -> Vec<Entry> {
    let timeline = Timeline::new(
        gears,
        charges,
        days.first().unwrap().0,
        days.last().unwrap().1,
        days.last().unwrap().1,
    );
    timeline.entries(samples, gaps, days)
}

fn history(
    shifts: &[(i64, Gear)],
    states: &[(i64, ChargeState)],
    readings: &[(i64, ValueField, f64)],
    gaps: &[Gap],
    days: &[(i64, i64)],
) -> Vec<Entry> {
    let gears = gear_input(
        Some(Park),
        shifts.iter().rev().map(|&(s, g)| (at(s), g)).collect(),
        100,
    );
    let charges = charge_input(
        None,
        states.iter().rev().map(|&(s, v)| (at(s), v)).collect(),
        100,
    );
    let values: Vec<_> = readings
        .iter()
        .map(|&(s, field, value)| DriveSample {
            at: at(s),
            field,
            value,
        })
        .collect();
    let bounds: Vec<_> = days.iter().map(|&(a, b)| (at(a), at(b))).collect();
    entries(&gears, &charges, &Samples::new(&values), gaps, &bounds)
}

fn loss(t: i64) -> Gap {
    Gap {
        kind: GapKind::QueueFull,
        from: at(t),
        to: at(t),
        count: GapCount {
            value: 1,
            of: CountUnit::Records,
        },
    }
}

#[test]
fn short_moves_stay_visible_and_a_reused_reading_does_not_measure_zero() {
    let events = history(
        &[
            (10, Moving),
            (11, Moving),
            (20, Park),
            (30, Moving),
            (40, Park),
        ],
        &[],
        &[
            (0, Odometer, 12.0),
            (0, Energy, 42.0),
            (20, Soc, 75.0),
            (23, OutsideTemp, 3.0),
            (27, Soc, 74.9),
            (33, Odometer, 13.0),
            (34, Energy, 42.0),
        ],
        &[],
        &[(0, 50)],
    );
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].kind, Kind::Drive);
    assert_eq!(events[0].values.distance_km, None);
    assert_eq!(events[0].values.energy_change_kwh, None);
    assert_eq!(events[1].kind, Kind::Parked);
    assert_eq!(events[1].start, at(20));
    assert_eq!(events[1].end, SessionEnd::Ended(at(30)));
    assert_eq!(events[1].values.soc.start.unwrap().at, at(20));
    assert_eq!(events[1].values.soc.end.unwrap().at, at(27));
    assert_eq!(events[1].values.temperature.start.unwrap().at, at(23));
    assert_eq!(events[2].values.energy_change_kwh, Some(0.0));
    assert_eq!(events[2].values.distance_km, Some(MILE_IN_KM));
}

#[test]
fn an_overnight_charge_has_one_identity_and_two_measured_parts() {
    let read = |days: &[(i64, i64)]| {
        history(
            &[],
            &[(-100, Starting), (-80, Charging), (70, Complete)],
            &[(-90, Energy, 24.0), (-3, Energy, 26.0), (60, Energy, 27.0)],
            &[],
            days,
        )
    };
    let whole = read(&[(-120, 0), (0, 120)]);
    assert_eq!(whole.len(), 1);
    let event = &whole[0];
    assert_eq!(event.start, at(-80));
    assert_eq!(event.values.energy_change_kwh, Some(3.0));
    assert_eq!(event.portions.len(), 2);
    assert_eq!(event.portions[0].values.energy_change_kwh, Some(2.0));
    assert_eq!(event.portions[1].values.energy_change_kwh, Some(1.0));
    for (i, day) in [(-120, 0), (0, 120)].into_iter().enumerate() {
        let single = read(&[day]);
        assert_eq!(single[0].start, event.start);
        assert_eq!(single[0].end, event.end);
        assert_eq!(single[0].values, event.values);
        assert_eq!(single[0].portions, vec![event.portions[i]]);
    }
}

#[test]
fn missing_midnight_sample_does_not_allocate_a_whole_session_to_one_day() {
    let events = history(
        &[],
        &[(-8000, Charging), (400, Complete)],
        &[(-8000, Energy, 10.0), (399, Energy, 18.0)],
        &[],
        &[(-8500, 0), (0, 600)],
    );
    assert_eq!(events[0].values.energy_change_kwh, Some(8.0));
    assert!(
        events[0]
            .portions
            .iter()
            .all(|p| p.values.energy_change_kwh.is_none())
    );
}

#[test]
fn a_loss_is_not_parking_and_no_event_is_invented_outside_known_bounds() {
    let events = history(
        &[(10, Moving), (20, Park), (40, Moving), (60, Park)],
        &[],
        &[],
        &[loss(30), loss(50)],
        &[(0, 100)],
    );
    assert_eq!(events.len(), 2);
    assert!(!events[0].data_loss);
    assert!(events[1].data_loss);
    assert_eq!(history(&[], &[], &[(1, Soc, 30.0)], &[], &[(0, 100)]), []);
}

#[test]
fn a_start_reading_alone_cannot_split_a_charge_at_midnight() {
    let events = history(
        &[],
        &[(-90, Charging), (90, Complete)],
        &[(-90, Energy, 10.0), (89, Energy, 11.0)],
        &[],
        &[(-100, 0), (0, 100)],
    );
    assert_eq!(events[0].values.energy_change_kwh, Some(1.0));
    for portion in &events[0].portions {
        assert_eq!(portion.values.energy_change_kwh, None);
    }
}

#[test]
fn a_gear_cut_during_motion_does_not_invent_a_start_or_parking() {
    let gears = gear_input(
        None,
        vec![
            (at(40), Park),
            (at(30), Moving),
            (at(20), Park),
            (at(10), Moving),
            (at(0), Moving),
        ],
        4,
    );
    let events = entries(
        &gears,
        &charge_input(None, vec![], 10),
        &Samples::default(),
        &[],
        &[(at(0), at(50))],
    );
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].start, at(30));
    assert_eq!(events[0].end, SessionEnd::Ended(at(40)));
}

#[test]
fn top_ups_join_at_one_hour_but_disconnect_and_driving_split_them() {
    let events = history(
        &[(3700, Moving), (3710, Park)],
        &[
            (10, Charging),
            (30, Complete),
            (3630, Charging),
            (3640, Disconnected),
            (3650, Charging),
            (3750, Charging),
        ],
        &[],
        &[],
        &[(0, 4000)],
    );
    let charges: Vec<_> = events.iter().filter(|e| e.kind == Kind::Charge).collect();
    assert_eq!(charges.len(), 3);
    assert_eq!(charges[0].start, at(10));
    assert_eq!(charges[0].end, SessionEnd::Ended(at(3640)));
    assert_eq!(charges[1].end, SessionEnd::Unknown(at(3700)));
    assert_eq!(charges[2].end, SessionEnd::InProgress);
    assert_eq!(charges[2].portions[0].to, at(4000));
    assert_eq!(charges[2].values.energy_change_kwh, None);
}

#[test]
fn parking_shares_the_last_observation_before_midnight() {
    let shifts = [(-4000, Moving), (-3600, Park), (3300, Moving), (3500, Park)];
    let values = [
        (-3600, Energy, 50.0),
        (-60, Energy, 49.0),
        (60, Energy, 48.0),
        (3300, Energy, 47.0),
    ];
    let events = history(&shifts, &[], &values, &[], &[(-3600, 0), (0, 3300)]);
    let parked = &events[0];
    assert_eq!(parked.kind, Kind::Parked);
    assert_eq!(parked.values.energy_change_kwh, Some(-3.0));
    assert_eq!(parked.portions[0].values.energy_change_kwh, Some(-1.0));
    assert_eq!(parked.portions[1].values.energy_change_kwh, Some(-2.0));
    let missing = history(&shifts, &[], &values[2..], &[], &[(0, 3300)]);
    assert_eq!(missing[0].portions[0].values.energy_change_kwh, None);
}

#[test]
fn the_value_cut_only_invalidates_measurements_that_need_the_missing_prefix() {
    let shifts = gear_input(
        Some(Park),
        vec![
            (at(5040), Park),
            (at(5000), Moving),
            (at(60), Park),
            (at(10), Moving),
        ],
        10,
    );
    let mut timeline = Timeline::new(
        &shifts,
        &charge_input(None, vec![], 1),
        at(0),
        at(6000),
        at(6000),
    );
    timeline.limit_values(at(20));
    let samples = Samples::new(&[(30, 10.0), (59, 9.0), (5000, 8.0), (5040, 7.0)].map(
        |(s, value)| DriveSample {
            field: Energy,
            at: at(s),
            value,
        },
    ));
    let entries = timeline.entries(&samples, &[], &[(at(0), at(6000))]);
    assert!(timeline.truncated);
    assert_eq!(entries[0].values.energy_change_kwh, None);
    assert_eq!(entries[0].portions[0].values.energy_change_kwh, None);
    assert_eq!(entries[2].values.energy_change_kwh, Some(-1.0));
}

#[test]
fn calendar_totals_weight_eligible_drives_and_count_each_crossing_once() {
    use crate::calendar::{Signals, summary};
    let events = history(
        &[
            (10, Moving),
            (20, Park),
            (30, Moving),
            (50, Park),
            (60, Moving),
            (65, Park),
            (70, Moving),
            (72, Park),
        ],
        &[
            (80, Charging),
            (120, Complete),
            (121, Disconnected),
            (130, Charging),
            (140, Complete),
        ],
        &[
            (10, Odometer, 100.0),
            (20, Odometer, 110.0),
            (40, Odometer, 120.0),
            (50, Odometer, 140.0),
            (65, Odometer, 140.1),
            (10, Energy, 50.0),
            (20, Energy, 47.0),
            (40, Energy, 46.0),
            (50, Energy, 42.0),
            (65, Energy, 41.0),
            (90, Energy, 41.0),
            (110, Energy, 45.0),
        ],
        &[loss(12)],
        &[(0, 40), (40, 100), (100, 150)],
    );
    let read = |a, b| summary(&Signals::default(), &events, at(a), at(b));
    let all = read(0, 150);
    assert_eq!((all.eligible_drives, all.drives), (2, 4));
    assert_eq!(all.driving.as_secs(), 37);
    assert_eq!(all.drive_kwh, Some(8.0));
    // 10 + 30 miles = 64.37376 km. The average of the two ratios differs.
    assert!((all.drive_km.unwrap() - 64.37376).abs() < 1e-8);
    assert!((all.wh_per_km.unwrap() - 124.274_238).abs() < 1e-5);
    assert_eq!((all.measured_charges, all.charges), (1, 2));
    assert_eq!(all.charge_kwh, Some(4.0));
    let middle = read(40, 100);
    assert_eq!(middle.driving.as_secs(), 17);
    assert_eq!(middle.drive_kwh, Some(4.0));
    assert_eq!(middle.charge_kwh, Some(0.0));
    let last = read(100, 150);
    assert_eq!((last.measured_charges, last.charges), (1, 2));
    assert_eq!(last.charge_kwh, Some(4.0));
    assert_eq!(last.drive_kwh, None);
}

#[test]
fn comparison_uses_whole_selected_drives_and_only_their_usable_distance() {
    // First outbound drive crosses the calendar cut. The return journey
    // (30) is deliberately unselected, even though its distance matches.
    let events = history(
        &[
            (-10, Moving),
            (20, Park),
            (30, Moving),
            (40, Park),
            (50, Moving),
            (80, Park),
            (90, Moving),
            (100, Park),
            (110, Moving),
            (120, Park),
            (130, Moving),
            (140, Park),
            (150, Moving),
        ],
        &[],
        &[
            (-15, Energy, 50.0),
            (-11, OutsideTemp, 42.0),
            (-10, Odometer, 100.0),
            (-10, OutsideTemp, 0.0),
            (0, OutsideTemp, 3.0),
            (20, OutsideTemp, 9.0),
            (20, Odometer, 101.0),
            (20, Energy, 49.0),
            (40, Odometer, 102.0),
            (40, Energy, 45.0),
            (50, Energy, 45.0),
            (80, Odometer, 105.0),
            (80, Energy, 44.0),
            (100, Odometer, 105.25),
            (100, Energy, 43.0),
            (120, Odometer, 107.0),
            (140, Odometer, 111.0),
            (140, Energy, 40.0),
        ],
        &[loss(135)],
        &[(0, 60), (60, 160)],
    );
    let read =
        |starts: &[i64]| comparison::compare(&events, &starts.iter().copied().map(at).collect());
    let report = read(&[50, -10, 90, 110, 130]).unwrap();
    assert_eq!(report.drives.len(), 5);
    assert_eq!(report.included, 2);
    assert_eq!(report.energy_kwh, Some(2.0));
    assert!((report.covered_km.unwrap() - 6.437_376).abs() < 1e-8);
    assert!((report.wh_per_km.unwrap() - 310.685_596).abs() < 1e-5);
    let first = &report.drives[0];
    assert_eq!(first.start, at(-10));
    assert_eq!(first.end, at(20));
    assert_eq!(first.context.mean_outside_c, Some(4.0));
    assert_eq!(first.context.outside_samples, 3);
    assert_eq!(first.context.earlier_energy_at, Some(at(-15)));
    assert!((first.mean_speed_kmh.unwrap() - 193.121_28).abs() < 1e-6);
    assert_eq!(report.drives[1].context.mean_outside_c, None);
    assert_eq!(report.drives[1].context.outside_samples, 0);
    assert_eq!(report.drives[1].context.earlier_energy_at, None);
    assert!(report.drives[2].short);
    assert_eq!(report.drives[3].energy_kwh, None);
    assert!(report.drives[4].data_loss);
    assert!(report.drives[2..].iter().all(|d| !d.included));
    let single = read(&[-10, 90]).unwrap();
    assert_eq!(single.covered_km, Some(MILE_IN_KM));
    assert_eq!(single.wh_per_km, None);
    assert!(single.drives[0].wh_per_km.is_some());
    let missing = read(&[110]).unwrap();
    assert_eq!(missing.covered_km, None);
    assert_eq!(missing.energy_kwh, None);
    assert!(read(&[150]).is_none());
    assert!(read(&[50, 151]).is_none());
}

#[test]
fn parking_distinguishes_a_charger_reconnect_from_a_pause_and_an_interruption() {
    use crate::battery::{Limited, RangeKey, Window};
    let window = Window::ending_at(RangeKey::Day, at(5000)).unwrap();
    let gears = gear_input(None, vec![], 10);
    let spans = |between, gaps| {
        let charges = charge_input(
            None,
            vec![
                (at(900), Charging),
                (at(750), between),
                (at(700), Complete),
                (at(100), Charging),
            ],
            10,
        );
        parking::spans(
            window,
            &gears,
            &charges,
            &Limited {
                items: gaps,
                truncated: false,
            },
        )
        .items
    };
    assert_eq!(spans(Starting, vec![]), []);
    assert_eq!(spans(Disconnected, vec![]), [(at(700), at(900))]);
    assert_eq!(spans(Disconnected, vec![loss(805)]), []);
    let stays = parking::observe(
        Limited {
            items: vec![(at(700), at(900))],
            truncated: false,
        },
        vec![],
    )
    .unwrap();
    assert_eq!(stays.items[0].count, 0);
    assert_eq!(stays.items[0].soc.change(), None);
}

#[test]
fn parked_climate_includes_cabin_protection_and_boolean_sentry_is_an_observation() {
    use crate::battery::{Limited, RawValue, RowTimes, SignalRow};
    let row = |field, second, value_type, int_value, bool_value| {
        (
            field,
            SignalRow {
                times: RowTimes {
                    created_at: at(second),
                    received_at: at(second),
                },
                value: RawValue {
                    value_type,
                    int_value,
                    bool_value,
                    float_value: None,
                    text_value: None,
                },
            },
        )
    };
    let span = Limited {
        items: vec![(at(50), at(70)), (at(80), at(100))],
        truncated: false,
    };
    let observations = vec![
        row(201, 51, 38, Some(1), None),
        row(201, 55, 38, Some(4), None),
        row(65, 53, 6, None, Some(false)),
        row(65, 60, 6, None, Some(true)),
        row(201, 82, 38, Some(0), None),
        row(65, 95, 6, None, Some(false)),
        row(65, 100, 6, None, Some(true)),
    ];
    let stays = parking::observe(span, observations).unwrap();
    assert_eq!(stays.items[0].start, at(80));
    assert_eq!(stays.items[0].climate_at, None);
    assert_eq!(stays.items[0].sentry_at, None);
    assert_eq!(stays.items[1].start, at(50));
    assert_eq!(stays.items[1].climate_at, Some(at(55)));
    assert_eq!(stays.items[1].sentry_at, Some(at(60)));
}
