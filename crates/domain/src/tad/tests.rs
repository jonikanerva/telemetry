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
    drives(&[span], &rows, gaps).items[0].evidence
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
fn missing_is_not_zero_and_outside_samples_never_count() {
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
