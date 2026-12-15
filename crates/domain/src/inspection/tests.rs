use super::*;
use crate::battery::{RawValue, RowTimes};
use crate::charge::charge_input;
use crate::consumption::gear_input;

fn at(offset: i64) -> Timestamp {
    Timestamp::UNIX_EPOCH + SignedDuration::from_secs(offset)
}

fn row(field: i32, offset: i64, n: f64) -> (i32, SignalRow<'static>) {
    let t = at(offset);
    (
        field,
        SignalRow {
            times: RowTimes {
                created_at: t,
                received_at: t,
            },
            value: RawValue {
                value_type: 5,
                float_value: Some(n),
                int_value: None,
                bool_value: None,
                text_value: None,
            },
        },
    )
}

fn drive() -> Window {
    Window {
        from: at(-1800),
        start: at(0),
        end: at(600),
    }
}

#[test]
fn previous_drive_clips_only_the_departure_window() {
    let input = gear_input(
        Some(Gear::Moving),
        vec![
            (at(600), Gear::Park),
            (at(0), Gear::Moving),
            (at(-2), Gear::Park),
            (at(-45), Gear::Park),
        ],
        10,
    );
    let window = Window::select(at(0), at(600), &input).unwrap();
    assert_eq!(window.from, at(-45));
    assert_eq!(Window::select(at(0), at(599), &input), None);
    let charges = charge_input(
        None,
        vec![
            (at(-60), ChargeState::Stopped),
            (at(-120), ChargeState::Charging),
        ],
        10,
    );
    assert!(!window.charging(&charges, &input));
    let detail = derive(
        window,
        &[
            row(INSIDE, -50, 20.0),
            row(INSIDE, -45, 19.0),
            row(INSIDE, 0, 18.0),
            row(ENERGY, -60, 2.0),
            row(ENERGY, 600, 1.0),
        ],
    );
    assert_eq!(
        detail.before.inside_c,
        vec![Point {
            at: at(-45),
            value: Some(19.0)
        }]
    );
    assert_eq!(detail.during.inside_c.len(), 1);
    assert_eq!(detail.before.energy_kwh, []);
    assert_eq!(detail.energy.start.unwrap().at, at(-60));
    assert_eq!(detail.energy.change(), Some(-1.0));
}

#[test]
fn charge_started_before_the_window_and_ended_inside() {
    let input = gear_input(
        Some(Gear::Park),
        vec![(at(600), Gear::Park), (at(0), Gear::Moving)],
        10,
    );
    let window = Window::select(at(0), at(600), &input).unwrap();
    assert_eq!(window.from, at(-1800));
    let charges = charge_input(
        Some((at(-4200), ChargeState::Charging)),
        vec![(at(-60), ChargeState::Stopped)],
        10,
    );
    assert!(window.charging(&charges, &input));
}

#[test]
fn one_reading_is_unknown_two_equal_readings_mean_zero() {
    let mut rows = vec![
        row(ENERGY, -15, 11.0),
        row(ODOMETER, 0, 50.0),
        row(ODOMETER, 600, 52.0),
    ];
    let detail = derive(drive(), &rows);
    assert_eq!(detail.energy.change(), None);
    assert_eq!(detail.wh_per_km(), None);
    assert_eq!(detail.during.outside_c, []);
    rows.push(row(ENERGY, 600, 11.0));
    let detail = derive(drive(), &rows);
    assert_eq!(detail.energy.change(), Some(0.0));
    assert_eq!(detail.wh_per_km(), Some(0.0));
}

#[test]
fn samples_keep_their_own_clock_and_no_measurement_is_invented_for_a_move() {
    let mut invalid = row(SPEED, 10, 0.0);
    invalid.1.value.value_type = 10;
    let detail = derive(
        drive(),
        &[
            row(SPEED, 600, 0.0),
            invalid,
            row(SPEED, 2, 40.0),
            row(SPEED, 601, 50.0),
            row(SOC, 3, 80.0),
            row(ENERGY, 0, 30.0),
            row(ENERGY, 600, 30.5),
        ],
    );
    assert_eq!(
        detail.during.speed_kmh,
        vec![
            Point {
                at: at(2),
                value: Some(40.0 * MILE_IN_KM)
            },
            Point {
                at: at(10),
                value: None
            },
            Point {
                at: at(600),
                value: Some(0.0)
            }
        ]
    );
    assert_eq!(detail.during.soc_percent[0].at, at(3));
    assert_eq!(detail.soc.change(), None);
    assert_eq!(detail.distance_km(), None);
    assert_eq!(detail.energy.change(), Some(0.5));
    assert_eq!(detail.wh_per_km(), None);
}

#[test]
fn direct_defrost_observations_count_even_without_preconditioning() {
    fn mode(offset: i64, state: i64) -> (i32, SignalRow<'static>) {
        let mut input = row(188, offset, 0.0);
        input.1.value = RawValue {
            value_type: 36,
            int_value: Some(state),
            float_value: None,
            bool_value: None,
            text_value: None,
        };
        input
    }
    fn enabled(field: i32, offset: i64) -> (i32, SignalRow<'static>) {
        let mut input = row(field, offset, 0.0);
        input.1.value = RawValue {
            value_type: 6,
            int_value: None,
            float_value: None,
            bool_value: Some(true),
            text_value: None,
        };
        input
    }
    for state in [2, 3, 4] {
        assert_eq!(
            derive(drive(), &[mode(-60, state)]).defrost_at,
            Some(at(-60))
        );
    }
    assert_eq!(
        derive(drive(), &[enabled(255, -70)]).defrost_at,
        Some(at(-70))
    );
    let all = [enabled(187, -10), mode(-60, 3), enabled(255, -70)];
    assert_eq!(derive(drive(), &all).defrost_at, Some(at(-70)));
    let inactive = [
        mode(-1801, 3),
        mode(-500, 0),
        mode(-400, 1),
        mode(-100, 9),
        enabled(255, 0),
        mode(1, 2),
    ];
    assert_eq!(derive(drive(), &inactive).defrost_at, None);
}

#[test]
fn summary_uses_drive_boundaries_and_only_observed_conditions() {
    let mut invalid = row(OUTSIDE, 20, 99.0);
    invalid.1.value.value_type = 10;
    let detail = derive(
        drive(),
        &[
            row(ODOMETER, 0, 500.0),
            row(ODOMETER, 600, 505.0),
            row(ENERGY, -1, 50.0),
            row(ENERGY, 600, 48.25),
            row(SOC, 0, 54.0),
            row(SOC, 600, 51.5),
            row(SPEED, 0, 0.0),
            row(SPEED, 100, 45.0),
            row(SPEED, 600, 0.0),
            row(OUTSIDE, -1, 10.0),
            row(OUTSIDE, 0, -5.0),
            invalid,
            row(OUTSIDE, 600, -2.0),
        ],
    );
    let s = detail.summary(drive());
    assert_eq!(s.duration.as_secs(), 600);
    assert_eq!(s.distance_km, Some(5.0 * MILE_IN_KM));
    assert_eq!(s.energy_used_kwh, Some(1.75));
    assert_eq!(s.soc_change_points, Some(-2.5));
    assert!(s.includes_pre_departure);
    assert!((s.mean_speed_kmh.unwrap() - 30.0 * MILE_IN_KM).abs() < 1e-10);
    assert_eq!(s.peak_speed_kmh, Some(45.0 * MILE_IN_KM));
    assert_eq!(s.mean_outside_c, Some(-3.5));
}

#[test]
fn pre_departure_pairs_retain_unknown_zero_and_rising_energy() {
    let empty = Detail::default().summary(drive());
    assert_eq!(empty.mean_speed_kmh, None);
    assert_eq!(empty.peak_speed_kmh, None);
    assert_eq!(empty.mean_outside_c, None);
    assert_eq!(empty.energy_used_kwh, None);
    assert_eq!(empty.soc_change_points, None);
    assert_eq!(empty.before_cabin, Readings::default());
    let mut invalid = row(ENERGY, -2, 99.0);
    invalid.1.value.value_type = 10;
    let mut rows = vec![
        row(INSIDE, -10, -2.0),
        row(INSIDE, -5, 20.0),
        row(INSIDE, 0, 25.0),
        row(ENERGY, -30, 1.0),
        invalid,
        row(ENERGY, 0, 20.0),
    ];
    let single = derive(drive(), &rows).summary(drive());
    assert_eq!(single.before_cabin.start.unwrap().at, at(-10));
    assert_eq!(single.before_cabin.end.unwrap().at, at(-5));
    assert_eq!(single.before_energy.start.unwrap().at, at(-30));
    assert_eq!(single.before_energy.change(), None);
    rows.push(row(ENERGY, -10, 1.0));
    assert_eq!(
        derive(drive(), &rows)
            .summary(drive())
            .before_energy
            .change(),
        Some(0.0)
    );
    rows.push(row(ENERGY, -1, 2.0));
    let rising = derive(drive(), &rows).summary(drive());
    assert_eq!(rising.before_energy.change(), Some(1.0));
    assert_eq!(rising.before_energy.end.unwrap().at, at(-1));
}
