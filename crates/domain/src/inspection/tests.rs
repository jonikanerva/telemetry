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
