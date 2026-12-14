use super::*;
use crate::battery::RawValue;
use jiff::SignedDuration;

fn period(end: &str, count: u8, now: &str) -> Option<Period> {
    let zone = TimeZone::tzif(
        "Europe/Helsinki",
        include_bytes!("/usr/share/zoneinfo/Europe/Helsinki"),
    )
    .unwrap();
    Period::ending_on(end.parse().unwrap(), count, now.parse().unwrap(), &zone)
}

const NOW: &str = "2026-11-27T12:00:00.123456Z";

#[test]
fn helsinki_days_include_both_clock_transitions() {
    for (date, start, end, hours) in [
        (
            "2026-03-29",
            "2026-03-28T22:00:00Z",
            "2026-03-29T21:00:00Z",
            23,
        ),
        (
            "2026-10-25",
            "2026-10-24T21:00:00Z",
            "2026-10-25T22:00:00Z",
            25,
        ),
    ] {
        let day = period(date, 1, NOW).unwrap();
        assert_eq!(day.from.to_string(), start);
        assert_eq!(day.to.to_string(), end);
        assert_eq!(
            day.to.duration_since(day.from),
            SignedDuration::from_hours(hours)
        );
        assert!(!day.days[0].partial);
    }
    let month = period("2026-11-01", 30, NOW).unwrap();
    assert_eq!(month.days.len(), 30);
    assert_eq!(month.from.to_string(), "2026-10-02T21:00:00Z");
    assert_eq!(month.to.to_string(), "2026-11-01T22:00:00Z");
    assert!(month.days.windows(2).all(|pair| pair[0].to == pair[1].from));
}

#[test]
fn today_ends_at_observation_even_at_helsinki_midnight() {
    let week = period("2026-11-27", 7, NOW).unwrap();
    assert_eq!(week.days.len(), 7);
    assert_eq!(week.from.to_string(), "2026-11-20T22:00:00Z");
    assert_eq!(week.to.to_string(), NOW);
    assert!(!week.days[5].partial);
    assert!(week.days[6].partial);
    let midnight = "2026-11-26T22:00:00Z";
    let today = period("2026-11-27", 1, midnight).unwrap();
    let yesterday = period("2026-11-26", 1, midnight).unwrap();
    assert_eq!(today.from, today.to);
    assert_eq!(today.from, yesterday.to);
    assert!(today.days[0].partial);
    assert!(!yesterday.days[0].partial);
    assert!(period("2026-11-28", 1, NOW).is_none());
    assert!(period("2026-11-27", 2, NOW).is_none());
}

fn number(at: Timestamp, value: f64) -> (i32, SignalRow<'static>) {
    (
        SOC,
        SignalRow {
            times: RowTimes {
                created_at: at,
                received_at: at,
            },
            value: RawValue {
                value_type: 5,
                float_value: Some(value),
                int_value: None,
                text_value: None,
                bool_value: None,
            },
        },
    )
}

#[test]
fn a_day_without_samples_keeps_the_two_cuts_separate() {
    let day = period("2026-11-25", 1, NOW).unwrap();
    let signals = Signals::from_rows(
        &day,
        &[
            number(day.to, 51.0),
            number(day.from - SignedDuration::from_secs(60), 48.0),
            number(day.now, 99.0),
        ],
    );
    assert_eq!(signals.soc_percent.history, Vec::new());
    assert_eq!(signals.soc_percent.as_of.unwrap().value, Some(48.0));
    assert_eq!(signals.soc_percent.latest.unwrap().value, Some(51.0));
    assert_eq!(signals.last_received_at(), Some(day.to));
    assert_eq!(signals.locked.latest, None);
}

#[test]
fn a_cut_retains_the_newest_observations_and_reports_incomplete_history() {
    let day = period("2026-11-25", 1, NOW).unwrap();
    let rows: Vec<_> = (0..=i64::try_from(MAX_HISTORY).unwrap())
        .map(|s| number(day.from + SignedDuration::from_secs(s), 0.0))
        .collect();
    let signals = Signals::from_rows(&day, &rows);
    let soc = signals.soc_percent;
    assert!(soc.truncated);
    assert!(!signals.odometer_km.truncated);
    assert_eq!(soc.history.len(), MAX_HISTORY);
    assert_eq!(
        soc.history[0].times.created_at,
        day.from + SignedDuration::from_secs(1)
    );
    assert_eq!(soc.history.last(), soc.as_of.as_ref());
    assert_eq!(soc.as_of.unwrap().value, Some(0.0));
}

#[test]
fn summary_uses_only_distinct_usable_samples_inside_the_selected_day() {
    let day = period("2026-11-25", 1, NOW).unwrap();
    let mut rows = vec![
        number(day.from, 0.0),
        number(day.from + SignedDuration::from_secs(30), 0.0),
        number(day.to, 80.0),
    ];
    rows.extend(rows.clone().into_iter().map(|(_, row)| (ODOMETER, row)));
    let signals = Signals::from_rows(&day, &rows);
    let one = summary(
        &signals,
        &[],
        day.from,
        day.from + SignedDuration::from_secs(30),
    );
    assert_eq!(one.first_soc_percent, Some(0.0));
    assert_eq!(one.last_soc_percent, None);
    assert_eq!(one.odometer_change_km, None);
    assert_eq!(one.drive_kwh, None);
    assert_eq!(one.wh_per_km, None);
    let two = summary(&signals, &[], day.from, day.to);
    assert_eq!(two.last_soc_percent, Some(0.0));
    assert_eq!(two.odometer_change_km, Some(0.0));
}
