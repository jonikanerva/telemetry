use super::*;
use crate::battery::{
    RowTimes,
    gaps::{CountUnit, GapCount, GapKind},
};
use jiff::SignedDuration;

fn at(minutes: i64) -> Timestamp {
    Timestamp::UNIX_EPOCH + SignedDuration::from_mins(minutes)
}

fn raw(value: f64) -> RawValue<'static> {
    RawValue {
        value_type: 5,
        float_value: Some(value),
        int_value: None,
        text_value: None,
        bool_value: None,
    }
}

#[test]
fn reset_counters_require_a_positive_total_and_allow_zero_assistance() {
    assert_eq!(
        counters(at(5), &raw(0.0), &raw(25.0)),
        Some(Counters {
            at: at(5),
            assisted_km: 0.0,
            total_km: 25.0 * MILE_IN_KM,
            share_percent: 0.0,
        })
    );
    for (a, t) in [(0.0, 0.0), (-1.0, 4.0), (12.0, 10.0), (f64::NAN, 1.0)] {
        assert_eq!(counters(at(5), &raw(a), &raw(t)), None);
    }
}

fn report(values: &[(i32, i64, f64)], gaps: &Limited<Gap>) -> Evidence {
    let gears = consumption::gear_input(None, vec![(at(10), Gear::Park), (at(0), Gear::Moving)], 2);
    drive(values, &gears, gaps).evidence
}

fn drive(values: &[(i32, i64, f64)], gears: &GearInput, gaps: &Limited<Gap>) -> Drive {
    let rows: Vec<_> = values
        .iter()
        .map(|&(field, minute, value)| {
            let times = RowTimes {
                created_at: at(minute),
                received_at: at(minute + 1),
            };
            (
                field,
                SignalRow {
                    times,
                    value: raw(value),
                },
            )
        })
        .collect();
    let span = Span {
        start: at(0),
        end: at(10),
    };
    drives(&[span], gears, &rows, gaps).items.pop().unwrap()
}

fn observed(values: &[(i32, i64, f64)]) -> Evidence {
    let mut rows = vec![(5, -1, 100.0), (5, 10, 106.0)];
    rows.extend_from_slice(values);
    report(&rows, &Limited::default())
}

#[test]
fn only_matching_boundaries_get_a_percentage() {
    let assisted = [(ASSISTED, 1, 20.0), (ASSISTED, 8, 22.0)];
    let partial = Evidence::Observed {
        from: at(1),
        to: at(8),
        assisted_km: 2.0 * MILE_IN_KM,
        total_km: None,
        share_percent: None,
    };
    assert_eq!(observed(&assisted), partial);
    let mut mixed = assisted.to_vec();
    mixed.extend([(TOTAL, 1, 50.0), (TOTAL, 9, 55.0)]);
    assert_eq!(observed(&mixed), partial);
    mixed.push((TOTAL, 8, 54.0));
    assert_eq!(
        observed(&mixed),
        Evidence::Observed {
            from: at(1),
            to: at(8),
            assisted_km: 2.0 * MILE_IN_KM,
            total_km: Some(4.0 * MILE_IN_KM),
            share_percent: Some(50.0),
        }
    );
}

#[test]
fn equal_decimal_changes_keep_the_whole_share_at_different_counter_scales() {
    for tenths in 11..=50 {
        let value = observed(&[
            (ASSISTED, 1, 10.0),
            (ASSISTED, 8, f64::from(100 + tenths) / 10.0),
            (TOTAL, 1, 100.0),
            (TOTAL, 8, f64::from(1000 + tenths) / 10.0),
        ]);
        let Evidence::Observed {
            assisted_km,
            share_percent: Some(share),
            ..
        } = value
        else {
            panic!("equal increments of {tenths} tenths: {value:?}");
        };
        assert!((assisted_km - f64::from(tenths) / 10.0 * MILE_IN_KM).abs() < 1e-12);
        assert!((99.999_999_999..=100.0).contains(&share));
    }
}

#[test]
fn decimal_changes_matching_the_odometer_keep_the_measured_share() {
    let rows = [
        (5, 0, 1000.0),
        (5, 10, 1002.3),
        (ASSISTED, 0, 10.0),
        (ASSISTED, 10, 11.5),
        (TOTAL, 0, 100.0),
        (TOTAL, 10, 102.3),
    ];
    let Evidence::Observed {
        share_percent: Some(share),
        ..
    } = report(&rows, &Limited::default())
    else {
        panic!("matching total and odometer changes must be usable");
    };
    assert!((share - 1.5 / 2.3 * 100.0).abs() < 1e-10);
}

#[test]
fn the_odometer_still_bounds_assisted_miles_without_a_total_pair() {
    let unpaired = |end| {
        report(
            &[
                (5, 0, 1000.0),
                (5, 10, 1002.3),
                (ASSISTED, 0, 10.0),
                (ASSISTED, 10, end),
            ],
            &Limited::default(),
        )
    };
    assert!(matches!(
        unpaired(12.3),
        Evidence::Observed {
            share_percent: None,
            ..
        }
    ));
    assert_eq!(unpaired(12.300_000_001), Evidence::Inconsistent);
}

#[test]
fn real_excesses_and_counter_decreases_stay_invalid() {
    for (assisted, total, odometer) in [
        (12.100_000_001, 102.1, 1004.0),
        (11.5, 102.300_000_001, 1002.3),
        (12.3, 102.3, 1_002.299_999_999),
        (10.0_f64.next_up(), 100.0, 1001.0),
        (10.0_f64.next_down(), 101.0, 1001.0),
    ] {
        let rows = [
            (5, 0, 1000.0),
            (5, 10, odometer),
            (ASSISTED, 0, 10.0),
            (ASSISTED, 10, assisted),
            (TOTAL, 0, 100.0),
            (TOTAL, 10, total),
        ];
        assert_eq!(report(&rows, &Limited::default()), Evidence::Inconsistent);
    }
}

#[test]
fn missing_is_not_zero_and_unverified_outside_samples_never_count() {
    assert_eq!(observed(&[]), Evidence::Missing);
    assert_eq!(
        observed(&[(ASSISTED, -1, 4.0), (ASSISTED, 5, 5.0), (ASSISTED, 11, 6.0)]),
        Evidence::Missing
    );
    assert_eq!(
        observed(&[
            (ASSISTED, 0, 4.0),
            (ASSISTED, 10, 4.0),
            (TOTAL, 0, 8.0),
            (TOTAL, 10, 8.0)
        ]),
        Evidence::Observed {
            from: at(0),
            to: at(10),
            assisted_km: 0.0,
            total_km: Some(0.0),
            share_percent: None
        }
    );
}

#[test]
fn unpaired_publications_do_not_hide_a_measured_interval() {
    let values = [
        (ASSISTED, 1, 5.0),
        (ASSISTED, 2, 6.0),
        (TOTAL, 2, 12.0),
        (ASSISTED, 7, 9.0),
        (TOTAL, 7, 15.0),
        (ASSISTED, 8, 10.0),
    ];
    assert_eq!(
        observed(&values),
        Evidence::Observed {
            from: at(2),
            to: at(7),
            assisted_km: 3.0 * MILE_IN_KM,
            total_km: Some(3.0 * MILE_IN_KM),
            share_percent: Some(100.0)
        }
    );
    let mut broken = values.to_vec();
    broken.push((ASSISTED, 9, 0.0));
    assert_eq!(observed(&broken), Evidence::Inconsistent);
}

#[test]
fn incomplete_odometer_edges_cannot_displace_a_paired_percentage() {
    let gears = consumption::gear_input(None, vec![(at(10), Gear::Park), (at(0), Gear::Moving)], 2);
    for (first, last) in [(1, 10), (0, 9), (-1, 10)] {
        let values = [
            (5, first, 100.0),
            (5, last, 103.0),
            (ASSISTED, 1, 10.0),
            (ASSISTED, 4, 11.0),
            (TOTAL, 4, 18.0),
            (ASSISTED, 9, 12.0),
            (TOTAL, 9, 20.0),
        ];
        let result = drive(&values, &gears, &Limited::default());
        assert_eq!(
            result.evidence,
            Evidence::Observed {
                from: at(4),
                to: at(9),
                assisted_km: MILE_IN_KM,
                total_km: Some(2.0 * MILE_IN_KM),
                share_percent: Some(50.0),
            }
        );
        assert_eq!(result.minimum_share_percent, None);
    }
}

#[test]
fn a_shorter_unassisted_window_cannot_hide_observed_assistance() {
    let gears = consumption::gear_input(None, vec![(at(10), Gear::Park), (at(0), Gear::Moving)], 2);
    let values = [
        (5, 0, 100.0),
        (5, 10, 103.0),
        (ASSISTED, 1, 21.0),
        (ASSISTED, 4, 22.0),
        (TOTAL, 4, 40.0),
        (ASSISTED, 9, 22.0),
        (TOTAL, 9, 41.0),
    ];
    let result = drive(&values, &gears, &Limited::default());
    assert_eq!(
        result.evidence,
        Evidence::Observed {
            from: at(1),
            to: at(9),
            assisted_km: MILE_IN_KM,
            total_km: None,
            share_percent: None
        }
    );
    assert!((result.minimum_share_percent.unwrap() - 100.0 / 3.0).abs() < 1e-10);
}

#[test]
fn two_verified_parked_pairs_cover_a_trip_without_a_mid_drive_sample() {
    let gears = consumption::gear_input(
        None,
        vec![
            (at(10), Gear::Park),
            (at(0), Gear::Moving),
            (at(-20), Gear::Park),
        ],
        3,
    );
    let values = [
        (5, 0, 100.0),
        (5, 10, 102.0),
        (ASSISTED, -5, 39.0),
        (TOTAL, -5, 40.0),
        (5, -5, 100.0),
        (ASSISTED, 20, 40.0),
        (TOTAL, 20, 42.0),
        (5, 20, 102.0),
    ];
    let tested = |rows: &[_]| drive(rows, &gears, &Limited::default()).evidence;
    assert_eq!(
        tested(&values),
        Evidence::Observed {
            from: at(-5),
            to: at(20),
            assisted_km: MILE_IN_KM,
            total_km: Some(2.0 * MILE_IN_KM),
            share_percent: Some(50.0)
        }
    );
    assert_eq!(tested(&values[..7]), Evidence::Missing);
    let mut moved = gears;
    moved.readings.push((at(16), Gear::Moving));
    moved.readings.push((at(17), Gear::Park));
    assert_eq!(
        drive(&values, &moved, &Limited::default()).evidence,
        Evidence::Missing
    );
}

#[test]
fn one_odometer_step_survives_decimal_roundoff_but_a_larger_change_does_not() {
    let gears = consumption::gear_input(None, vec![(at(10), Gear::Park), (at(0), Gear::Moving)], 2);
    let report_after = |value| {
        drive(
            &[
                (5, 0, 1.0),
                (5, 10, 3.0),
                (ASSISTED, 2, 0.5),
                (TOTAL, 2, 1.0),
                (ASSISTED, 20, 1.5),
                (TOTAL, 20, 2.0),
                (5, 20, value),
            ],
            &gears,
            &Limited::default(),
        )
        .evidence
    };
    assert!(matches!(report_after(3.1), Evidence::Observed { .. }));
    assert_eq!(report_after(3.100_000_001), Evidence::Missing);
}

#[test]
fn one_paired_sample_after_a_verified_parked_pair_proves_part_of_a_short_drive() {
    let gears = consumption::gear_input(
        None,
        vec![
            (at(10), Gear::Park),
            (at(0), Gear::Moving),
            (at(-20), Gear::Park),
        ],
        3,
    );
    let mut values = vec![
        (5, 0, 100.0),
        (5, 10, 102.0),
        (ASSISTED, -5, 39.0),
        (TOTAL, -5, 40.0),
        (ASSISTED, 5, 40.0),
        (TOTAL, 5, 41.0),
    ];
    let missing = |rows: &[_]| drive(rows, &gears, &Limited::default()).evidence;
    assert_eq!(missing(&values), Evidence::Missing);
    values.push((5, -5, 100.0));
    assert_eq!(
        missing(&values),
        Evidence::Observed {
            from: at(-5),
            to: at(5),
            assisted_km: MILE_IN_KM,
            total_km: Some(MILE_IN_KM),
            share_percent: Some(100.0)
        }
    );
    let gap = Gap {
        kind: GapKind::QueueFull,
        from: at(-4),
        to: at(-3),
        count: GapCount {
            value: 1,
            of: CountUnit::Records,
        },
    };
    assert_eq!(
        drive(
            &values,
            &gears,
            &Limited {
                items: vec![gap],
                truncated: false
            }
        )
        .evidence,
        Evidence::Missing
    );
    values.push((5, -2, 100.5));
    assert_eq!(missing(&values), Evidence::Missing);
}

#[test]
fn a_stationary_reconnect_can_bound_the_last_drive_but_a_new_departure_cannot() {
    let values = [
        (5, 0, 100.0),
        (5, 10, 102.0),
        (ASSISTED, 5, 21.0),
        (TOTAL, 6, 40.0),
        (ASSISTED, 60, 21.5),
        (TOTAL, 60, 41.0),
        (5, 60, 102.05),
    ];
    let mut gears =
        consumption::gear_input(None, vec![(at(10), Gear::Park), (at(0), Gear::Moving)], 2);
    let tested = drive(&values, &gears, &Limited::default());
    assert!(matches!(
        tested.evidence,
        Evidence::Observed {
            share_percent: None,
            ..
        }
    ));
    assert_eq!(tested.minimum_share_percent, Some(25.0));
    gears.readings.push((at(60), Gear::Moving));
    assert_eq!(
        drive(&values, &gears, &Limited::default()).evidence,
        Evidence::Missing
    );
}

#[test]
fn unpaired_miles_give_a_floor_only_with_two_shift_odometer_readings() {
    let gears = consumption::gear_input(None, vec![(at(10), Gear::Park), (at(0), Gear::Moving)], 2);
    let mut values = [
        (5, 0, 100.0),
        (5, 10, 104.0),
        (ASSISTED, 1, 10.0),
        (ASSISTED, 7, 13.0),
        (TOTAL, 2, 30.0),
        (TOTAL, 8, 33.0),
    ];
    let minimum = |rows: &[_]| drive(rows, &gears, &Limited::default()).minimum_share_percent;
    assert_eq!(minimum(&values), Some(75.0));
    values[0].1 = -1;
    assert_eq!(minimum(&values), None);
    values[0].1 = 0;
    values[1].1 = 9;
    assert_eq!(minimum(&values), None);
}

#[test]
fn a_drop_in_either_counter_or_a_rebound_cannot_supply_a_change() {
    for values in [
        vec![
            (ASSISTED, 0, 30.0),
            (ASSISTED, 5, 0.0),
            (ASSISTED, 10, 31.0),
        ],
        vec![
            (ASSISTED, 1, 5.0),
            (ASSISTED, 9, 7.0),
            (TOTAL, 3, 100.0),
            (TOTAL, 6, 8.0),
        ],
        vec![(ASSISTED, 0, 0.0), (ASSISTED, 10, 1500.0)],
        vec![
            (ASSISTED, 0, 0.0),
            (ASSISTED, 10, 1.0),
            (TOTAL, 0, 0.0),
            (TOTAL, 10, 2.0),
        ],
        vec![
            (ASSISTED, 0, 3.0),
            (ASSISTED, 10, 6.0),
            (TOTAL, 0, 8.0),
            (TOTAL, 10, 10.0),
        ],
        vec![
            (ASSISTED, 0, 5.0),
            (ASSISTED, 4, f64::NAN),
            (ASSISTED, 10, 7.0),
        ],
    ] {
        assert_eq!(observed(&values), Evidence::Inconsistent);
    }
    assert_eq!(
        report(
            &[(ASSISTED, 0, 0.0), (ASSISTED, 9, 900.0)],
            &Limited::default()
        ),
        Evidence::MissingDistance
    );
}

#[test]
fn a_loss_on_the_drive_boundary_or_a_cut_prevents_a_claim() {
    let values = [
        (ASSISTED, 1, 5.0),
        (ASSISTED, 9, 7.0),
        (5, 0, 18.0),
        (5, 10, 25.0),
    ];
    let gap = Gap {
        kind: GapKind::QueueFull,
        from: at(10),
        to: at(11),
        count: GapCount {
            value: 1,
            of: CountUnit::Records,
        },
    };
    assert_eq!(
        report(
            &values,
            &Limited {
                items: vec![gap],
                truncated: false
            }
        ),
        Evidence::Loss
    );
    assert_eq!(
        report(
            &values,
            &Limited {
                items: vec![],
                truncated: true
            }
        ),
        Evidence::Truncated
    );
}
