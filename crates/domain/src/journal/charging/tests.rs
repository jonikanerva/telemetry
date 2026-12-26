use super::*;
use crate::battery::{
    RawValue, RowTimes,
    gaps::{CountUnit, GapCount, GapKind},
};
use crate::charge::{
    ChargeState::{Charging, Complete, Disconnected, Stopped},
    charge_input,
};
use crate::consumption::gear_input;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

fn history(states: &[(i64, ChargeState)], samples: &[(i32, i64, f64)], losses: &[i64]) -> History {
    with_gears(states, samples, losses, &[])
}

fn with_gears(
    states: &[(i64, ChargeState)],
    samples: &[(i32, i64, f64)],
    losses: &[i64],
    shifts: &[(i64, Gear)],
) -> History {
    let period = Period::ending_on(
        "1970-01-01".parse().unwrap(),
        1,
        at(30000),
        &jiff::tz::TimeZone::UTC,
    )
    .unwrap();
    let states = charge_input(
        None,
        states.iter().rev().map(|&(s, v)| (at(s), v)).collect(),
        100,
    );
    let gears = gear_input(
        None,
        shifts.iter().rev().map(|&(t, g)| (at(t), g)).collect(),
        100,
    );
    let rows: Vec<_> = samples
        .iter()
        .map(|&(field, t, v)| {
            let boolean = matches!(field, HOME | WORK | FAVORITE);
            let value = RawValue {
                value_type: if boolean { 6 } else { 5 },
                float_value: (!boolean).then_some(v),
                bool_value: boolean.then_some(v > 0.0),
                int_value: None,
                text_value: None,
            };
            (
                field,
                SignalRow {
                    times: RowTimes {
                        created_at: at(t),
                        received_at: at(t),
                    },
                    value,
                },
            )
        })
        .collect();
    let gaps = Limited {
        items: losses
            .iter()
            .map(|&s| Gap {
                from: at(s),
                to: at(s),
                kind: GapKind::QueueFull,
                count: GapCount {
                    value: 1,
                    of: CountUnit::Records,
                },
            })
            .collect(),
        truncated: false,
    };
    let timeline = Timeline::charges(&gears, &states, &period, period.now);
    let home = timeline
        .sample_window()
        .and_then(|(a, _)| prior_home(&rows, at(-2_592_000), a));
    timeline.charging(&period, &states, &gears, home, &rows, &gaps)
}

#[test]
fn price_requests_cover_only_supported_home_days_and_split_at_31_inclusive_dates() {
    use crate::pricing::history_ranges;
    let mut h = history(
        &[(10, Charging), (110, Stopped)],
        &[(AC, 10, 7.0), (GRID, 10, 10.0), (GRID, 110, 11.0)],
        &[],
    );
    let zone = jiff::tz::TimeZone::tzif(
        "Europe/Helsinki",
        include_bytes!("/usr/share/zoneinfo/Europe/Helsinki"),
    )
    .unwrap();
    for place in [Place::Unknown, Place::Away, Place::Work, Place::Favorite] {
        h.sessions[0].place = place;
        assert_eq!(history_ranges(&h, &zone).len(), 0);
    }
    h.sessions[0].place = Place::Home;
    h.sessions[0].grid.intervals = vec![
        GridInterval {
            from: "2026-03-01T22:00:00Z".parse().unwrap(),
            to: "2026-04-02T21:00:00Z".parse().unwrap(),
            kwh: 1.0,
        },
        GridInterval {
            from: "2026-04-05T20:00:00Z".parse().unwrap(),
            to: "2026-04-05T21:00:00Z".parse().unwrap(),
            kwh: 1.0,
        },
    ];
    let ranges = history_ranges(&h, &zone);
    let labels: Vec<_> = ranges.iter().map(|(a, b)| format!("{a}/{b}")).collect();
    assert_eq!(
        labels,
        [
            "2026-03-02/2026-04-01",
            "2026-04-02/2026-04-02",
            "2026-04-05/2026-04-05"
        ]
    );
}

#[test]
fn ac_needs_coincident_endpoints_for_efficiency_and_never_uses_the_counter_as_a_total() {
    let states = [(10, Charging), (110, Stopped)];
    for initial in [9, 10] {
        let h = history(
            &states,
            &[
                (HOME, 10, 1.0),
                (AC, 10, 7.0),
                (DC, 10, 0.0),
                (34, 10, 55.0),
                (GRID, 9, 0.0),
                (GRID, 10, 99.0),
                (GRID, 60, 99.0),
                (GRID, 110, 104.0),
                (ENERGY, initial, 50.0),
                (ENERGY, 110, 54.0),
            ],
            &[],
        );
        let s = &h.sessions[0];
        assert_eq!((s.place, s.mode), (Place::Home, Mode::Ac));
        assert_eq!(s.grid.subtotal(), Some(5.0));
        assert!(s.grid.complete);
        assert_eq!(
            s.grid.intervals[0],
            GridInterval {
                from: at(10),
                to: at(60),
                kwh: 0.0
            }
        );
        assert_eq!(s.grid.efficiency_percent(), (initial == 10).then_some(80.0));
    }
}

#[test]
fn pauses_resets_invalid_markers_and_losses_break_counter_coverage() {
    let h = history(
        &[
            (10, Charging),
            (60, Stopped),
            (70, Charging),
            (140, Stopped),
        ],
        &[
            (HOME, 9, 1.0),
            (AC, 10, 7.0),
            (DC, 65, 155.0),
            (AC, 80, 8.0),
            (GRID, 10, 10.0),
            (GRID, 60, 11.0),
            (GRID, 70, 20.0),
            (GRID, 80, 21.0),
            (GRID, 90, 1.0),
            (GRID, 100, 2.0),
            (GRID, 110, 3.0),
            (GRID, 120, f64::NAN),
            (GRID, 140, 4.0),
        ],
        &[105],
    );
    assert_eq!(h.sessions.len(), 1);
    let s = &h.sessions[0];
    assert_eq!((s.place, s.mode, s.pauses), (Place::Home, Mode::Ac, 1));
    assert!(!s.ac[1].join);
    assert!(s.event.data_loss && s.grid.decreased && !s.grid.complete);
    assert_eq!(s.grid.subtotal(), Some(3.0));
    assert_eq!(s.grid.intervals.len(), 3);
    assert_eq!(s.grid.unmeasured, [(at(80), at(90)), (at(100), at(140))]);
    assert_eq!(s.grid.efficiency_percent(), None);
}

#[test]
fn ongoing_and_mixed_sessions_do_not_claim_an_end_or_misuse_the_ac_counter() {
    let h = history(
        &[(10, Charging)],
        &[
            (SOC, 10, 10.0),
            (SOC, 90, 18.0),
            (HOME, 10, 1.0),
            (HOME, 50, 0.0),
            (AC, 10, 5.0),
            (DC, 90, 130.0),
            (GRID, 10, 2.0),
            (GRID, 90, 3.0),
        ],
        &[],
    );
    let s = &h.sessions[0];
    assert_eq!(s.event.end, SessionEnd::InProgress);
    assert_eq!(s.event.values.soc.end, None);
    assert_eq!((s.mode, s.place), (Mode::Mixed, Place::Unknown));
    assert_eq!(s.grid.subtotal(), None);
    assert_eq!(s.peak(), None);
}

const PAIR: [(i64, ChargeState); 4] = [
    (10, Charging),
    (150, Disconnected),
    (200, Charging),
    (410, Stopped),
];

fn pair(offset: f64, losses: &[i64]) -> History {
    history(
        &PAIR,
        &[
            (DC, 10, 180.0),
            (DC, 65, 160.0),
            (DC, 75, 140.0),
            (DC, 130, 100.0),
            (SOC, 10, 20.0),
            (SOC, 70, 25.0),
            (SOC, 130, 30.0),
            (HOT, 10, 28.0),
            (DC, 200, 140.0),
            (DC, 300, 120.0),
            (DC, 400, 80.0),
            (SOC, 200, offset),
            (SOC, 300, offset + 5.0),
            (SOC, 400, offset + 10.0),
            (GRID, 200, 100.0),
            (GRID, 300, 150.0),
        ],
        losses,
    )
}

#[test]
fn dc_compares_the_same_rise_using_interpolated_power_and_elapsed_times() {
    let h = pair(22.5, &[]);
    let pair = compare(&h, at(10), at(200)).unwrap();
    assert_eq!(pair.first.get(1).map(|p| p.kw), Some(150.0));
    assert_eq!(h.sessions[1].grid.subtotal(), None);
    assert_eq!(h.sessions[0].module_max.map(|s| s.value), Some(28.0));
    let shared = pair.shared.unwrap();
    assert_eq!((shared.from_percent, shared.to_percent), (22.5, 30.0));
    assert_eq!((shared.first_seconds, shared.second_seconds), (90.0, 150.0));
}

#[test]
fn a_loss_splits_the_comparison_and_never_bridges_power_alignment() {
    let h = pair(22.5, &[100]);
    let c = compare(&h, at(10), at(200)).unwrap();
    assert!(!c.first[2].soc.join);
    let shared = c.shared.unwrap();
    assert_eq!((shared.from_percent, shared.to_percent), (22.5, 25.0));
    assert_eq!((shared.first_seconds, shared.second_seconds), (30.0, 50.0));
    let h = pair(22.5, &[67]);
    let c = compare(&h, at(10), at(200)).unwrap();
    assert_eq!(c.first.len(), 2);
    assert!(c.shared.is_none());
}

#[test]
fn disjoint_dc_stays_inspectable_and_ac_cannot_join_a_comparison() {
    let h = pair(45.0, &[]);
    let c = compare(&h, at(10), at(200)).unwrap();
    assert!(c.shared.is_none());
    assert_eq!((c.first.len(), c.second.len()), (3, 3));
    assert!(compare(&h, at(10), at(10)).is_none());
    let h = history(&PAIR, &[(AC, 10, 8.0), (DC, 200, 150.0)], &[]);
    assert!(compare(&h, at(10), at(200)).is_none());
}

#[test]
fn a_cut_field_cannot_establish_a_boundary_or_a_complete_pair() {
    let mut samples: Vec<_> = (0..=MAX_HISTORY)
        .map(|s| (ENERGY, i64::try_from(s).unwrap(), 50.0))
        .collect();
    samples.extend([(AC, 0, 10.0), (GRID, 0, 1.0), (GRID, 20000, 2.0)]);
    let h = history(&[(0, Charging), (20000, Stopped)], &samples, &[]);
    assert!(h.truncated);
    let s = &h.sessions[0];
    assert!(s.energy.start.is_none() && s.energy.end.is_none());
    assert_eq!(s.grid.subtotal(), None);
}

#[test]
fn lower_restart_after_a_loss_or_pause_preserves_independent_dc_rises() {
    let paused = [
        (10, Charging),
        (75, Stopped),
        (80, Charging),
        (150, Disconnected),
        (200, Charging),
        (410, Stopped),
    ];
    for (states, losses) in [(&PAIR[..], &[77_i64][..]), (&paused[..], &[][..])] {
        for (start, stop) in [(22.9, 26.0), (18.0, 19.5)] {
            let rows = [
                (10, 20.0),
                (70, 23.0),
                (80, start),
                (140, stop),
                (200, 20.0),
                (260, 22.0),
            ];
            let samples: Vec<_> = rows
                .iter()
                .flat_map(|&(t, soc)| [(DC, t, 100.0), (SOC, t, soc)])
                .collect();
            let h = history(states, &samples, losses);
            let comparison = compare(&h, at(10), at(200)).unwrap();
            let overlap = comparison.shared.unwrap();
            assert_eq!((overlap.from_percent, overlap.to_percent), (20.0, 22.0));
            assert_eq!(
                (overlap.first_seconds, overlap.second_seconds),
                (40.0, 60.0)
            );
            assert!(!comparison.first[2].soc.join);
        }
    }
}

#[test]
fn overlapping_restarts_are_compared_in_level_order() {
    let rows = [
        (10, 40.0),
        (70, 45.0),
        (80, 20.0),
        (140, 30.0),
        (200, 21.0),
        (260, 29.0),
    ];
    let samples: Vec<_> = rows
        .iter()
        .flat_map(|&(t, soc)| [(DC, t, 100.0), (SOC, t, soc)])
        .collect();
    let h = history(&PAIR, &samples, &[77]);
    let comparison = compare(&h, at(10), at(200)).unwrap();
    let overlap = comparison.shared.unwrap();
    assert_eq!((overlap.from_percent, overlap.to_percent), (21.0, 29.0));
    assert_eq!(
        (overlap.first_seconds, overlap.second_seconds),
        (48.0, 60.0)
    );
}

#[test]
fn scheduled_ac_uses_only_the_latest_home_flag_on_the_same_uninterrupted_stay() {
    let charge = [(25000, Charging), (25100, Stopped)];
    let rows = [
        (HOME, 100, 1.0),
        (AC, 25000, 7.0),
        (GRID, 25000, 1.0),
        (GRID, 25100, 1.2),
    ];
    let parked = [(50, Gear::Park), (24990, Gear::Park)];
    let h = with_gears(&charge, &rows, &[], &parked);
    assert_eq!(h.sessions[0].place, Place::Home);
    assert_eq!(
        crate::pricing::history_ranges(&h, &jiff::tz::TimeZone::UTC).len(),
        1
    );
    for shifts in [
        [(110, Gear::Moving), (200, Gear::Park)],
        [(90, Gear::Moving), (200, Gear::Park)],
    ] {
        assert_eq!(
            with_gears(&charge, &rows, &[], &shifts).sessions[0].place,
            Place::Unknown
        );
    }
    assert_eq!(
        history(&charge, &rows, &[24500]).sessions[0].place,
        Place::Unknown
    );
    for t in [24900, 25020] {
        let mut away = rows.to_vec();
        away.push((HOME, t, 0.0));
        assert_ne!(history(&charge, &away, &[]).sessions[0].place, Place::Home);
    }
}

#[test]
fn conflicting_places_during_charging_cannot_restore_home_pricing() {
    let states = [(25000, Charging), (25100, Stopped)];
    for field in [WORK, FAVORITE] {
        let mut rows = vec![
            (HOME, -120_000, 1.0),
            (AC, 25000, 7.0),
            (GRID, 25000, 1.0),
            (GRID, 25100, 1.2),
            (field, 25010, 0.0),
        ];
        assert_eq!(history(&states, &rows, &[]).sessions[0].place, Place::Home);
        for t in [25005, 25015] {
            rows.push((field, t, 1.0));
            let h = history(&states, &rows, &[]);
            assert_eq!(h.sessions[0].place, Place::Unknown);
            assert_eq!(
                crate::pricing::history_ranges(&h, &jiff::tz::TimeZone::UTC),
                []
            );
            rows.pop();
        }
    }
}

#[test]
fn multi_day_home_stay_before_the_page_requires_continuous_evidence() {
    let states = [(25000, Charging), (25100, Stopped)];
    let rows = [
        (HOME, -120_000, 1.0),
        (AC, 25000, 7.0),
        (GRID, 25000, 1.0),
        (GRID, 25100, 1.2),
    ];
    let parked = [(-120_100, Gear::Park), (24990, Gear::Park)];
    let h = with_gears(&states, &rows, &[], &parked);
    assert_eq!(h.sessions[0].place, Place::Home);
    assert_eq!(
        crate::pricing::history_ranges(&h, &jiff::tz::TimeZone::UTC).len(),
        1
    );
    assert_eq!(
        with_gears(&states, &rows, &[-110_000], &parked).sessions[0].place,
        Place::Unknown
    );
    let travelled = [(-110_000, Gear::Moving), (-105_000, Gear::Park)];
    assert_eq!(
        with_gears(&states, &rows, &[], &travelled).sessions[0].place,
        Place::Unknown
    );
    let mut changed = rows.to_vec();
    changed.push((HOME, -100_000, 0.0));
    assert_eq!(
        history(&states, &changed, &[]).sessions[0].place,
        Place::Unknown
    );
    let mut cut = rows.to_vec();
    cut.extend((0..MAX_HISTORY).map(|t| (HOME, i64::try_from(t).unwrap(), 1.0)));
    assert_eq!(
        history(&states, &cut, &[]).sessions[0].place,
        Place::Unknown
    );
}

#[test]
fn efficiency_matches_the_meter_span_without_claiming_complete_coverage() {
    let states = [(10, Charging), (310, Stopped)];
    let mut rows = vec![
        (AC, 10, 7.0),
        (GRID, 40, 7.0),
        (GRID, 160, 7.25),
        (GRID, 280, 7.5),
        (ENERGY, 10, 20.0),
        (ENERGY, 70, 20.1),
        (ENERGY, 250, 20.4),
        (ENERGY, 310, 20.5),
    ];
    let h = history(&states, &rows, &[]);
    let grid = &h.sessions[0].grid;
    assert!(!grid.complete);
    assert!((grid.efficiency_percent().unwrap() - 80.0).abs() < 1e-8);
    assert_eq!(
        history(&states, &rows, &[100]).sessions[0]
            .grid
            .efficiency_percent(),
        None
    );
    rows.pop();
    assert_eq!(
        history(&states, &rows, &[]).sessions[0]
            .grid
            .efficiency_percent(),
        None
    );
    rows.push((ENERGY, 310, 22.0));
    assert_eq!(
        history(&states, &rows, &[]).sessions[0]
            .grid
            .efficiency_percent(),
        None
    );
}

fn metered(states: &[(i64, ChargeState)], grid: &[(i64, f64)], losses: &[i64]) -> History {
    let mut rows = vec![(HOME, 1000, 1.0), (AC, 1000, 11.0)];
    rows.extend(grid.iter().map(|&(t, v)| (GRID, t, v)));
    history(states, &rows, losses)
}

fn close(a: Option<f64>, b: f64) {
    assert!((a.unwrap() - b).abs() < 1e-9, "{a:?} is not {b}");
}

#[test]
fn a_minute_counter_covers_the_charge_through_its_adjacent_readings() {
    let states = [(1000, Charging), (1200, Complete)];
    // A positive first sample alone cannot establish a zero baseline.
    let h = metered(
        &states,
        &[(1012, 0.03), (1072, 0.21), (1132, 0.39), (1204, 0.6)],
        &[],
    );
    let grid = &h.sessions[0].grid;
    assert!(!grid.complete);
    close(grid.subtotal(), 0.57);
    let last = grid.intervals.last().unwrap();
    assert_eq!((last.from, last.to), (at(1132), at(1200)));
    close(Some(last.kwh), 0.21);
    // A counter that keeps its value needs the baseline before the start.
    let h = metered(
        &states,
        &[(985, 40.0), (1045, 40.1), (1195, 40.5), (1255, 40.6)],
        &[],
    );
    let grid = &h.sessions[0].grid;
    assert!(grid.complete);
    close(grid.subtotal(), 0.6);
    assert_eq!(
        (grid.intervals[0].from, grid.intervals[0].to),
        (at(1000), at(1045))
    );
    // No reading falls inside a short charge.
    let short = [(1000, Charging), (1040, Stopped)];
    let h = metered(&short, &[(990, 40.0), (1050, 40.1)], &[]);
    let grid = &h.sessions[0].grid;
    assert!(grid.complete);
    close(grid.subtotal(), 0.1);
    assert_eq!(
        (grid.intervals[0].from, grid.intervals[0].to),
        (at(1000), at(1040))
    );
}

#[test]
fn nearby_interior_samples_do_not_hide_edge_increments_or_missing_coverage() {
    let states = [(1000, Charging), (1200, Complete)];
    let readings = [(950, 0.0), (1001, 0.001), (1198, 0.58), (1205, 0.59)];
    let h = metered(&states, &readings, &[]);
    let grid = &h.sessions[0].grid;
    assert!(grid.complete);
    close(grid.subtotal(), 0.59);
    close(Some(grid.intervals[0].kwh), 0.001);
    for partial in [&readings[1..], &readings[..3], &readings[1..3]] {
        assert!(!metered(&states, partial, &[]).sessions[0].grid.complete);
    }
    let short = [(1000, Charging), (1010, Stopped)];
    let h = metered(&short, &[(1005, 0.01)], &[]);
    assert!(!h.sessions[0].grid.complete);
    assert_eq!(h.sessions[0].grid.subtotal(), None);
    assert_eq!(h.sessions[0].grid.unmeasured, [(at(1000), at(1010))]);
}

#[test]
fn a_distant_reset_or_lost_edge_reading_stays_a_visible_gap() {
    let states = [(1000, Charging), (1200, Stopped)];
    let inside = [(1050, 40.1), (1140, 40.4)];
    let whole = |edges: &[(i64, f64)], losses: &[i64]| {
        let mut rows = edges.to_vec();
        rows.extend(inside);
        rows.sort_by_key(|(t, _)| *t);
        let h = metered(&states, &rows, losses);
        let grid = &h.sessions[0].grid;
        (grid.complete, (grid.subtotal().unwrap() * 10.0).round())
    };
    assert_eq!(whole(&[(990, 40.0), (1205, 40.5)], &[]), (true, 5.0));
    for (edges, losses, kwh) in [
        // Older than the counter's own rhythm.
        (&[(870, 40.0), (1205, 40.5)][..], &[][..], 4.0),
        (&[(990, 40.0), (1325, 40.5)], &[], 4.0),
        // A reset between the reading and the charge.
        (&[(990, 90.0), (1205, 40.5)], &[], 4.0),
        (&[(990, 40.0), (1205, 0.0)], &[], 4.0),
        // A recorded loss next to the charge.
        (&[(990, 40.0), (1205, 40.5)], &[995], 4.0),
        (&[(990, 40.0), (1205, 40.5)], &[1202], 4.0),
        (&[], &[], 3.0),
    ] {
        assert_eq!(whole(edges, losses), (false, kwh), "{edges:?} {losses:?}");
    }
}

#[test]
fn adjacent_charges_never_share_counter_energy() {
    // The cable was out for a moment, so these are two sessions.
    let states = [
        (1000, Charging),
        (1100, Disconnected),
        (1130, Charging),
        (1230, Stopped),
    ];
    let first = [(1000, 5.0), (1060, 5.2)];
    let second = [(1190, 5.5), (1230, 5.7)];
    let read = |between: &[(i64, f64)]| {
        let rows = [&first[..], between, &second[..]].concat();
        let mut rows: Vec<_> = rows.iter().map(|&(t, v)| (GRID, t, v)).collect();
        rows.extend([(AC, 1000, 11.0), (AC, 1130, 11.0)]);
        history(&states, &rows, &[])
            .sessions
            .iter()
            .map(|s| (s.grid.complete, (s.grid.subtotal().unwrap() * 10.0).round()))
            .collect::<Vec<_>>()
    };
    assert_eq!(read(&[]), [(false, 2.0), (false, 2.0)]);
    assert_eq!(read(&[(1110, 5.3)]), [(true, 3.0), (true, 4.0)]);
}

#[test]
fn a_pause_splits_the_meter_into_separately_covered_parts() {
    let states = [
        (1000, Charging),
        (1100, Stopped),
        (2000, Charging),
        (2100, Stopped),
    ];
    let rows = [
        (1000, 1.0),
        (1060, 1.2),
        (1120, 1.3),
        (1990, 1.3),
        (2050, 1.5),
        (2105, 1.7),
    ];
    let h = metered(&states, &rows, &[]);
    let grid = &h.sessions[0].grid;
    assert_eq!((h.sessions.len(), grid.complete), (1, true));
    close(grid.subtotal(), 0.7);
    assert!(
        grid.intervals
            .iter()
            .all(|i| i.to <= at(1100) || i.from >= at(2000))
    );
    // A lone reading near the end of a resumed charge cannot cover it.
    let h = metered(&states, &[(1000, 0.0), (1100, 0.3), (2095, 0.16)], &[]);
    let grid = &h.sessions[0].grid;
    assert!(!grid.complete);
    close(grid.subtotal(), 0.3);
    assert_eq!(grid.unmeasured, [(at(2000), at(2100))]);
    let h = metered(&states, &rows[..5], &[]);
    assert!(!h.sessions[0].grid.complete);
    // An open charge has a subtotal, never a complete total.
    let h = metered(&states[..3], &rows[..5], &[]);
    assert!(!h.sessions[0].grid.complete);
}
