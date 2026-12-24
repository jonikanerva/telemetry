use super::*;
use crate::battery::{
    RowTimes,
    gaps::{CountUnit, GapCount, GapKind},
};
use crate::consumption::Gear;

const ODOMETER: i32 = ValueField::Odometer.number();

fn at(seconds: i64) -> Timestamp {
    Timestamp::UNIX_EPOCH + SignedDuration::from_secs(1_000_000 + seconds)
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

fn row(field: i32, second: i64, value: f64) -> (i32, SignalRow<'static>) {
    let value = if field == BRAKE {
        RawValue {
            value_type: 6,
            float_value: None,
            bool_value: Some(value > 0.0),
            ..raw(0.0)
        }
    } else {
        raw(value)
    };
    let times = RowTimes {
        created_at: at(second),
        received_at: at(second + 1),
    };
    (field, SignalRow { times, value })
}

/// Drives at 0.01 miles a second. The total reports every 30 seconds and
/// repeats the last known assisted value, as the vehicle does.
struct Car {
    rows: Vec<(i32, SignalRow<'static>)>,
    gears: Vec<(Timestamp, Gear)>,
    spans: Vec<Span>,
}

impl Car {
    fn new(drives: &[(i64, i64)]) -> Self {
        let mut car = Self {
            rows: Vec::new(),
            gears: Vec::new(),
            spans: Vec::new(),
        };
        for &(start, end) in drives {
            car.gears.push((at(start), Gear::Moving));
            car.gears.push((at(end), Gear::Park));
            car.spans.push(Span {
                start: at(start),
                end: at(end),
            });
        }
        car
    }

    /// `assisted` holds the refreshed readings inside the drive.
    fn drive(&mut self, start: i64, end: i64, total: f64, known: f64, assisted: &[(i64, f64)]) {
        let miles = |s: i64| total + 0.01 * f64::from(i32::try_from(s - start).unwrap());
        for &(second, value) in assisted {
            self.rows.push(row(ASSISTED, second, value));
        }
        let mut second = start;
        while second < end + 30 {
            let shown = assisted
                .iter()
                .rfind(|a| a.0 <= second)
                .map_or(known, |a| a.1);
            self.rows
                .push(row(TOTAL, second + 1, miles((second + 1).min(end))));
            self.rows.push(row(ASSISTED, second + 1, shown));
            second += 30;
        }
    }

    /// A connection in Park reports both counters in full.
    fn connect(&mut self, second: i64, total: f64, assisted: f64) {
        self.rows.push(row(TOTAL, second, total));
        self.rows.push(row(ASSISTED, second, assisted));
    }

    fn press(&mut self, field: i32, from: i64, to: i64) {
        self.rows.push(row(field, from, 12.0));
        self.rows.push(row(field, to, 0.0));
    }

    fn read(&self, gaps: &Limited<Gap>) -> Vec<Drive> {
        let mut gears = self.gears.clone();
        gears.reverse();
        let count = gears.len();
        let gears = consumption::gear_input(None, gears, count);
        let mut found = drives(&self.spans, &gears, &self.rows, gaps).items;
        found.reverse();
        found
    }

    fn evidence(&self) -> Vec<Evidence> {
        self.read(&Limited::default())
            .into_iter()
            .map(|d| d.evidence)
            .collect()
    }
}

fn share(evidence: &Evidence) -> f64 {
    let Evidence::Observed { share_percent, .. } = evidence else {
        panic!("expected a share: {evidence:?}");
    };
    *share_percent
}

fn manual(evidence: &Evidence) -> Vec<(Stage, i64)> {
    let Evidence::Observed { manual, .. } = evidence else {
        panic!("expected a measurement: {evidence:?}");
    };
    #[expect(clippy::cast_possible_truncation, reason = "a short test distance")]
    let metres = |m: &Manual| (m.stage, (m.km * 100.0).round() as i64 * 10);
    manual.iter().map(metres).collect()
}

/// One drive of 1.5 miles with a refreshed value after the first mile.
fn trip(manual: f64) -> Car {
    let mut car = Car::new(&[(0, 150)]);
    car.connect(-600, 100.0, 50.0);
    car.drive(0, 150, 100.0, 50.0, &[(100, 51.0)]);
    car.connect(900, 101.5, 51.5 - manual);
    car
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

#[test]
fn a_repeated_old_assisted_value_does_not_lower_the_share() {
    // Paired readings inside the drive show 1.0 of 1.5 miles.
    let found = trip(0.0).evidence();
    assert!((share(&found[0]) - 100.0).abs() < 0.1);
    let found = trip(0.3).evidence();
    assert!((share(&found[0]) - 80.0).abs() < 0.1);
}

#[test]
fn the_coarse_odometer_cannot_reject_the_counters() {
    let mut car = trip(0.0);
    car.rows
        .extend([row(ODOMETER, 0, 500.0), row(ODOMETER, 150, 501.4)]);
    let found = car.read(&Limited::default());
    assert!((share(&found[0].evidence) - 100.0).abs() < 0.1);
    assert!((found[0].distance_km.unwrap() - 1.4 * MILE_IN_KM).abs() < 1e-9);
}

#[test]
fn the_newest_drive_is_partial_until_the_car_connects_again() {
    let mut car = trip(0.0);
    car.rows.truncate(car.rows.len() - 2);
    let found = car.evidence();
    assert!((share(&found[0]) - 100.0).abs() < 0.1);
    let Evidence::Observed { from, to, .. } = found[0] else {
        unreachable!();
    };
    assert_eq!((from, to), (at(0), at(100)));
}

#[test]
fn an_accelerator_press_during_assistance_is_not_a_takeover() {
    let mut car = trip(0.0);
    car.press(ACCELERATOR, 60, 70);
    let found = car.evidence();
    assert_eq!(manual(&found[0]), []);
}

#[test]
fn a_takeover_has_its_place_distance_and_pedals() {
    // 0.2 miles of manual driving before the refreshed value.
    let mut car = Car::new(&[(0, 200)]);
    car.connect(-600, 100.0, 50.0);
    car.press(BRAKE, 50, 55);
    car.press(ACCELERATOR, 60, 70);
    car.drive(0, 200, 100.0, 50.0, &[(120, 51.0)]);
    car.connect(900, 102.0, 51.8);
    let found = car.evidence();
    assert!((share(&found[0]) - 90.0).abs() < 0.1);
    let Evidence::Observed { manual, .. } = &found[0] else {
        unreachable!();
    };
    let [takeover] = manual.as_slice() else {
        panic!("one takeover: {manual:?}");
    };
    assert_eq!(takeover.stage, Stage::Takeover);
    assert_eq!((takeover.from, takeover.to), (at(47), at(73)));
    assert!((takeover.km - 0.2 * MILE_IN_KM).abs() < 0.01);
    assert!(takeover.brake && takeover.accelerator);
}

#[test]
fn parking_by_hand_is_an_arrival_and_not_a_takeover() {
    let mut car = trip(0.1);
    car.press(ACCELERATOR, 140, 150);
    assert_eq!(manual(&car.evidence()[0]), [(Stage::Arrival, 160)]);
}

#[test]
fn manual_miles_between_two_drives_follow_the_pedals() {
    // No connection between the drives. The driver parks after the first.
    let mut car = Car::new(&[(0, 150), (600, 750)]);
    car.connect(-600, 100.0, 50.0);
    car.drive(0, 150, 100.0, 50.0, &[(100, 51.0)]);
    car.press(ACCELERATOR, 130, 150);
    car.drive(600, 750, 101.5, 51.0, &[(670, 52.0)]);
    car.connect(1800, 103.0, 52.8);
    let found = car.evidence();
    assert!((share(&found[0]) - (100.0 - 0.2 / 1.5 * 100.0)).abs() < 0.5);
    assert_eq!(manual(&found[0]), [(Stage::Arrival, 320)]);
    assert!((share(&found[1]) - 100.0).abs() < 0.5);
}

#[test]
fn a_drive_without_assistance_is_zero_and_has_no_takeovers() {
    let mut car = Car::new(&[(0, 150)]);
    car.connect(-600, 100.0, 50.0);
    car.drive(0, 150, 100.0, 50.0, &[]);
    car.press(ACCELERATOR, 5, 20);
    car.press(ACCELERATOR, 70, 80);
    car.connect(900, 101.5, 50.0);
    let found = car.evidence();
    assert!(share(&found[0]).abs() < 0.1);
    assert_eq!(manual(&found[0]), []);
}

#[test]
fn sparse_totals_use_the_odometer_between_their_readings() {
    let mut car = Car::new(&[(0, 200)]);
    car.connect(-600, 100.0, 50.0);
    for step in 0..=20_i32 {
        car.rows.push(row(
            ODOMETER,
            i64::from(step) * 10,
            500.0 + 0.1 * f64::from(step),
        ));
    }
    car.rows
        .extend([row(TOTAL, 110, 101.1), row(ASSISTED, 150, 51.2)]);
    car.connect(900, 102.0, 51.7);
    // The connections report the odometer too.
    car.rows
        .extend([row(ODOMETER, -600, 500.0), row(ODOMETER, 900, 502.0)]);
    let found = car.evidence();
    assert!((share(&found[0]) - 85.0).abs() < 0.5);
}

#[test]
fn a_reset_in_a_drive_is_inconsistent_and_a_double_zero_is_ignored() {
    let mut car = trip(0.0);
    car.connect(1000, 0.0, 0.0);
    car.connect(1030, 101.5, 51.5);
    assert!((share(&car.evidence()[0]) - 100.0).abs() < 0.1);

    let mut car = Car::new(&[(0, 150)]);
    car.connect(-600, 100.0, 50.0);
    car.drive(0, 150, 100.0, 50.0, &[]);
    car.connect(900, 0.4, 0.3);
    assert_eq!(car.evidence(), [Evidence::Inconsistent]);
}

#[test]
fn missing_is_not_zero() {
    assert_eq!(Car::new(&[(0, 150)]).evidence(), [Evidence::Missing]);
}

#[test]
fn a_loss_on_the_drive_boundary_or_a_cut_prevents_a_claim() {
    let car = trip(0.0);
    let gap = Gap {
        kind: GapKind::QueueFull,
        from: at(150),
        to: at(160),
        count: GapCount {
            value: 1,
            of: CountUnit::Records,
        },
    };
    let read = |items, truncated| car.read(&Limited { items, truncated }).remove(0).evidence;
    assert_eq!(read(vec![gap], false), Evidence::Loss);
    assert_eq!(read(vec![], true), Evidence::Truncated);
}
