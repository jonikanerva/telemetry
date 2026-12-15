use super::*;
use crate::battery::gaps::{CountUnit, GapCount, GapKind};
use crate::charge::{ChargeState, charge_input};
use crate::consumption::{DriveSample, Gear, gear_input};
use ChargeState::{Charging, Complete, Stopped};
use Gear::{Moving, Park};
use ValueField::{EnergyRemaining as Energy, Odometer};

fn at(t: i64) -> Timestamp {
    Timestamp::from_second(t).unwrap()
}

fn report(
    to: i64,
    charges: &[(i64, ChargeState)],
    gears: &[(i64, Gear)],
    values: &[(i64, ValueField, f64)],
    losses: &[i64],
) -> Report {
    let shifts = gear_input(
        Some(Park),
        gears
            .iter()
            .rev()
            .filter(|(t, _)| *t < to)
            .map(|&(t, g)| (at(t), g))
            .collect(),
        100,
    );
    let states = charge_input(
        None,
        charges
            .iter()
            .rev()
            .filter(|(t, _)| *t < to)
            .map(|&(t, c)| (at(t), c))
            .collect(),
        100,
    );
    let samples: Vec<_> = values
        .iter()
        .filter(|(t, _, _)| *t < to)
        .map(|&(t, field, value)| DriveSample {
            at: at(t),
            field,
            value,
        })
        .collect();
    let gaps = Limited {
        items: losses
            .iter()
            .map(|&t| Gap {
                kind: GapKind::QueueFull,
                from: at(t),
                to: at(t),
                count: GapCount {
                    value: 1,
                    of: CountUnit::Records,
                },
            })
            .collect(),
        truncated: false,
    };
    Timeline::new(&shifts, &states, at(0), at(to), at(to))
        .since_charge(&Samples::new(&samples), &gaps)
}

#[test]
fn signed_components_partition_the_measured_window_before_rounding() {
    // Two unequal drives, a short movement, and no closing event after it.
    let r = report(
        200,
        &[(1, Charging), (7, Stopped), (15, Complete)],
        &[
            (40, Moving),
            (60, Park),
            (100, Moving),
            (120, Park),
            (130, Moving),
            (131, Park),
        ],
        &[
            (2, Energy, 18.0),
            (10, Energy, 22.341),
            (25, Energy, 22.563),
            (40, Odometer, 10.0),
            (60, Odometer, 11.0),
            (55, Energy, 21.222),
            (70, Energy, 21.101),
            (90, Energy, 21.101),
            (100, Odometer, 11.0),
            (120, Odometer, 15.0),
            (120, Energy, 21.421),
            (130, Energy, 21.421),
            (131, Energy, 21.421),
            (150, Energy, 21.399),
        ],
        &[],
    );
    assert_eq!(r.charge.unwrap().end, SessionEnd::Ended(at(7)));
    assert_eq!(r.readings.start.unwrap().at, at(10));
    assert_eq!(r.readings.end.unwrap().at, at(150));
    assert_eq!(r.reading_count, 9);
    assert_eq!(r.drives.len(), 3);
    assert_eq!(r.drives.iter().filter(|d| d.included).count(), 2);
    assert_eq!(r.drives[0].energy.start.unwrap().at, at(25));
    assert_eq!(r.drives[2].distance_km, None);
    assert_eq!(r.drives[2].energy.change(), Some(0.0));
    assert!((r.covered_km().unwrap() - 5.0 * MILE_IN_KM).abs() < 1e-12);
    assert!((r.wh_per_km().unwrap() - 1021.0 / (5.0 * MILE_IN_KM)).abs() < 1e-10);
    assert_eq!(r.parking.len(), 3);
    assert_eq!(r.parking[1].energy.change(), Some(0.0));
    let drives = total(&r.drives).unwrap();
    let parking = total(&r.parking).unwrap();
    let other = total(&r.unassigned).unwrap();
    assert!((drives + 1.021).abs() < 1e-12);
    assert!((parking - 0.222).abs() < 1e-12);
    assert!((other + 0.143).abs() < 1e-12);
    assert!((r.readings.change().unwrap() - drives - parking - other).abs() < 1e-12);
    assert_eq!(r.unassigned[0].start, at(55));
    assert_eq!(r.unassigned[0].end, Some(at(70)));
    assert_eq!(r.unassigned[1].start, at(130));
    assert_eq!(r.unassigned[1].end, Some(at(150)));
}

#[test]
fn a_new_top_up_supersedes_the_previous_session_even_without_a_reading() {
    let through = |t| {
        report(
            t,
            &[
                (1, Charging),
                (12, Complete),
                (5000, Charging),
                (5003, Stopped),
            ],
            &[],
            &[
                (12, Energy, 40.0),
                (300, Energy, 39.0),
                (5010, Energy, 41.0),
                (5100, Energy, 41.0),
            ],
            &[],
        )
    };
    assert_eq!(through(5000).readings.change(), Some(-1.0));
    assert_eq!(through(5003).charge.unwrap().end, SessionEnd::InProgress);
    assert_eq!(through(5003).readings.change(), None);
    assert_eq!(through(5010).reading_count, 0);
    assert_eq!(through(5100).reading_count, 1);
    let r = through(5200);
    assert_eq!(r.charge.unwrap().start, at(5000));
    assert_eq!(r.charge_kwh, None);
    assert_eq!(r.readings.change(), Some(0.0));
    assert_eq!(total(&r.unassigned), Some(0.0));
    assert_eq!(total(&r.parking), None);
    assert_eq!(total(&r.drives), None);
    assert_eq!(r.covered_km(), None);
}

#[test]
fn a_loss_on_a_pre_departure_reading_marks_the_drive_and_rules_out_parking() {
    let r = report(
        100,
        &[(1, Charging), (10, Complete)],
        &[(50, Moving), (80, Park)],
        &[
            (10, Energy, 30.0),
            (40, Energy, 28.0),
            (50, Odometer, 2.0),
            (80, Odometer, 4.0),
            (80, Energy, 27.0),
        ],
        &[10, 40],
    );
    assert!(r.charge_loss);
    assert!(r.drives[0].data_loss);
    assert_eq!(total(&r.drives), Some(-1.0));
    assert!(r.parking.is_empty());
    assert!(r.unassigned[0].data_loss);
    assert_eq!(total(&r.unassigned), Some(-2.0));
}

#[test]
fn a_charge_reading_cannot_replace_or_hide_the_in_drive_pair() {
    let run = |values: &[(i64, ValueField, f64)]| {
        report(
            100,
            &[(1, Charging), (10, Complete)],
            &[(20, Moving), (80, Park)],
            values,
            &[],
        )
    };
    let mut values = vec![
        (20, Odometer, 1.0),
        (80, Odometer, 3.0),
        (25, Energy, 23.0),
        (70, Energy, 22.0),
    ];
    let without_charge = run(&values);
    values.push((8, Energy, 20.0));
    for r in [without_charge, run(&values)] {
        assert_eq!(total(&r.drives), Some(-1.0));
        assert_eq!(r.covered_km(), Some(2.0 * MILE_IN_KM));
        assert_eq!(r.drives[0].energy.start.unwrap().at, at(25));
        assert_eq!(r.drives[0].energy.end.unwrap().at, at(70));
        assert!(r.unassigned.is_empty());
    }
    values.retain(|(t, _, _)| *t != 70);
    let single = run(&values);
    assert_eq!(single.drives[0].energy.start.unwrap().at, at(25));
    assert_eq!(single.drives[0].energy.end, None);
    assert_eq!(total(&single.drives), None);
    assert_eq!(single.readings.change(), None);
}

#[test]
fn unknown_end_shows_only_readings_from_the_drive_onward() {
    let r = report(
        50,
        &[(5, Charging)],
        &[(20, Moving)],
        &[(12, Energy, 10.0), (20, Energy, 15.0), (45, Energy, 14.0)],
        &[],
    );
    assert_eq!(r.charge.unwrap().end, SessionEnd::Unknown(at(20)));
    assert_eq!(r.readings.start.unwrap().at, at(20));
    assert_eq!(r.readings.change(), Some(-1.0));
    assert_eq!(r.drives[0].end, None);
    assert_eq!(total(&r.drives), None);
    assert_eq!(total(&r.unassigned), Some(-1.0));
}
