use super::*;

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn price(from: &str, to: &str, cents_kwh: f64) -> Price {
    Price {
        from: at(from),
        to: at(to),
        cents_kwh,
    }
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-8);
}

#[test]
fn meter_allocation_obeys_midnight_tariffs_and_honours_negative_and_zero_totals() {
    // At local midnight the tariff changes. Four kWh over 20 minutes
    // cost -5 cents before midnight and 45 cents after.
    let meter = [GridInterval {
        from: at("2026-01-08T23:55:00+02:00"),
        to: at("2026-01-09T00:15:00+02:00"),
        kwh: 4.0,
    }];
    let before = price("2026-01-08T21:45:00Z", "2026-01-08T22:00:00Z", -5.0);
    let after = price("2026-01-08T22:00:00Z", "2026-01-08T22:15:00Z", 15.0);
    let total = estimate(&meter, &[before, after]).unwrap();
    near(total.euros, 0.40);
    near(total.kwh, 4.0);
    assert!(total.complete);
    let partial = estimate(&meter, &[before]).unwrap();
    assert!(!partial.complete);
    near(partial.kwh, 1.0);
    near(partial.euros, -0.05);
    near(
        estimate(
            &meter,
            &[Price {
                cents_kwh: 0.0,
                ..after
            }],
        )
        .unwrap()
        .euros,
        0.0,
    );
    assert!(estimate(&meter, &[]).is_none());
}

#[test]
fn both_occurrences_of_the_autumn_hour_have_independent_tariffs() {
    let a = price(
        "2026-10-25T03:00:00+03:00",
        "2026-10-25T03:00:00+02:00",
        10.0,
    );
    let b = price(
        "2026-10-25T03:00:00+02:00",
        "2026-10-25T04:00:00+02:00",
        30.0,
    );
    let meter = [GridInterval {
        from: a.from,
        to: b.to,
        kwh: 10.0,
    }];
    let total = estimate(&meter, &[a, b]).unwrap();
    assert!(total.complete);
    near(total.euros, 2.0);
}

#[test]
fn classify_raw_window_average() {
    for (n, band) in [
        (6.9999, Band::VeryCheap),
        (7.0, Band::Cheap),
        (9.9999, Band::Cheap),
        (10.0, Band::Medium),
        (14.9999, Band::Medium),
        (15.0, Band::Expensive),
    ] {
        assert_eq!(Band::of(n), band);
    }
}

fn obs(percent: f64) -> Observation {
    Observation {
        at: at("2026-01-08T21:54:00Z"),
        percent,
        fresh: true,
    }
}
const MODEL: Model = Model {
    capacity_kwh: 72.0,
    power_kw: 12.0,
    loss_percent: 10.0,
};

#[test]
fn fresh_limit_merges_with_an_equal_target() {
    let needs = targets(Some(obs(81.0)), Some(obs(80.0)), MODEL);
    assert_eq!(needs.len(), 3);
    assert!(needs[0].car_limit);
    assert_eq!(needs[0].minutes, 0);
    assert_eq!(needs[1].minutes, 76);
    near(needs[1].grid_kwh, 15.2);
    let three = targets(Some(obs(50.0)), Some(obs(90.0)), MODEL);
    assert_eq!(
        three.iter().map(|n| n.minutes).collect::<Vec<_>>(),
        [160, 120, 200, 40, 80]
    );
}

#[test]
fn sleeping_car_uses_the_same_energy_and_windows_as_a_fresh_reading() {
    for (battery_fresh, limit_fresh) in [(false, true), (true, false), (false, false)] {
        let battery = Some(Observation {
            fresh: battery_fresh,
            ..obs(60.0)
        });
        let limit = Some(Observation {
            fresh: limit_fresh,
            ..obs(70.0)
        });
        let estimates = targets(battery, limit, MODEL);
        assert_eq!(estimates.len(), 4);
        assert!(estimates[0].car_limit);
        for (estimate, kwh, minutes) in [
            (&estimates[0], 8.0, 55),
            (&estimates[1], 16.0, 95),
            (&estimates[2], 32.0, 175),
        ] {
            near(estimate.grid_kwh, kwh);
            assert_eq!(estimate.search_minutes(), minutes);
        }
        assert!(targets(None, limit, MODEL).is_empty());
        let fixed = targets(battery, None, MODEL);
        assert_eq!(fixed.len(), 4);
        assert!(fixed.iter().all(|n| !n.car_limit));
    }
}

#[test]
fn window_badge_and_finish_exclude_the_reserve_and_unused_tariff_time() {
    // 4 kWh = 20 min. Now: 5 min at 30, 15 at 10. Later:
    // 15 min at 10, 5 at 20. Unused reservation time costs nothing.
    let need = targets(Some(obs(75.0)), Some(obs(80.0)), MODEL)[0];
    let earlier = price("2026-01-08T21:45:00Z", "2026-01-08T22:00:00Z", 30.0);
    let first = price("2026-01-08T22:00:00Z", "2026-01-08T22:15:00Z", 10.0);
    let last = price("2026-01-08T22:15:00Z", "2026-01-08T22:30:00Z", 20.0);
    let now = at("2026-01-08T21:55:00Z");
    let start_now = need.cost(now, &[earlier, first, last]);
    near(start_now.unwrap(), 0.60);
    assert!(need.cost(now, &[earlier, last]).is_none());
    let reserve = price("2026-01-08T22:30:00Z", "2026-01-08T22:45:00Z", 15.0);
    let cutoff = at("2026-01-09T05:00:00Z");
    let window = Window {
        from: first.from,
        to: reserve.to,
        average: 15.0,
        prices: vec![first, last, reserve],
    };
    let offer = need.quote(now, cutoff, &window, start_now).unwrap();
    assert_eq!(offer.band, Band::Medium);
    near(offer.cents_kwh, 12.5);
    assert_eq!(offer.finish, at("2026-01-08T22:20:00Z"));
    near(offer.euros, 0.50);
    near(offer.window_euros, 0.60);
    assert_eq!(need.search_minutes(), 35);
    assert!(need.quote(now, last.to, &window, None).is_none());
    assert!(
        need.quote(
            now,
            cutoff,
            &Window {
                from: first.from,
                to: last.to,
                average: 15.0,
                prices: vec![first, last]
            },
            None
        )
        .is_none()
    );
    near(offer.saving.unwrap(), 0.10);
    assert!(
        need.quote(now, cutoff, &window, None)
            .unwrap()
            .saving
            .is_none()
    );
    assert!(need.quote(last.from, cutoff, &window, None).is_none());
    assert!(
        need.quote(
            now,
            cutoff,
            &Window {
                to: first.to,
                prices: vec![first],
                ..window
            },
            start_now
        )
        .is_none()
    );
}

#[test]
fn the_same_duration_can_serve_two_targets_with_different_energy_needs() {
    let needs = targets(Some(obs(79.0)), Some(obs(79.99)), MODEL);
    assert_eq!(needs[0].minutes, needs[1].minutes);
    assert!(needs[0].grid_kwh < needs[1].grid_kwh);
    let price = price("2026-01-08T22:00:00Z", "2026-01-08T22:15:00Z", 10.0);
    near(needs[0].cost(price.from, &[price]).unwrap(), 0.0792);
    near(needs[1].cost(price.from, &[price]).unwrap(), 0.08);
}

#[test]
fn the_next_local_seven_uses_the_civil_date_at_both_clock_changes() {
    let zone = TimeZone::tzif(
        "Europe/Helsinki",
        include_bytes!("/usr/share/zoneinfo/Europe/Helsinki"),
    )
    .unwrap();
    for (now, end) in [
        ("2026-03-28T22:45:00Z", "2026-03-29T04:00:00Z"),
        ("2026-03-29T04:00:00Z", "2026-03-30T04:00:00Z"),
        ("2026-10-24T05:00:00Z", "2026-10-25T05:00:00Z"),
        ("2026-10-25T04:59:59Z", "2026-10-25T05:00:00Z"),
        ("2026-10-25T05:00:00Z", "2026-10-26T05:00:00Z"),
    ] {
        assert_eq!(deadline(at(now), &zone), Some(at(end)));
    }
}

#[test]
fn plan_expires_on_the_first_start_freshness_boundary_or_local_day_change() {
    let zone = TimeZone::tzif(
        "Europe/Helsinki",
        include_bytes!("/usr/share/zoneinfo/Europe/Helsinki"),
    )
    .unwrap();
    let now = at("2026-03-29T20:55:00Z");
    let end = deadline(now, &zone).unwrap();
    let battery = Observation {
        at: at("2026-03-29T20:39:00Z"),
        ..obs(60.0)
    };
    let limit = Observation {
        at: at("2026-03-29T20:37:00Z"),
        ..obs(80.0)
    };
    let expires = |limit, starts: &[Timestamp]| {
        valid_until(
            now,
            &zone,
            end,
            [Some(battery), limit],
            starts.iter().copied(),
        )
        .unwrap()
    };
    assert_eq!(expires(Some(limit), &[]), at("2026-03-29T20:57:00Z"));
    let old = Observation {
        at: at("2026-03-29T20:00:00Z"),
        fresh: false,
        ..limit
    };
    assert_eq!(expires(Some(old), &[]), at("2026-03-29T20:59:00Z"));
    let early = at("2026-03-29T20:56:00Z");
    assert_eq!(expires(Some(limit), &[end, early]), early);
    for (time, until) in [
        ("2026-03-29T20:59:00Z", "2026-03-29T21:00:00Z"),
        ("2026-10-25T21:59:00Z", "2026-10-25T22:00:00Z"),
        ("2026-10-25T04:59:00Z", "2026-10-25T05:00:00Z"),
    ] {
        let now = at(time);
        assert_eq!(
            valid_until(
                now,
                &zone,
                deadline(now, &zone).unwrap(),
                [None, None],
                std::iter::empty()
            ),
            Some(at(until))
        );
    }
}

#[test]
fn reserve_extends_the_search_only_and_never_charges_a_reached_target() {
    let model = Model {
        capacity_kwh: 75.0,
        power_kw: 11.0,
        loss_percent: 0.0,
    };
    let needs = targets(Some(obs(62.0)), Some(obs(80.0)), model);
    assert_eq!(needs.len(), 4);
    near(needs[0].grid_kwh, 13.5);
    near(needs[1].grid_kwh, 28.5);
    assert_eq!((needs[0].minutes, needs[0].search_minutes()), (74, 89));
    assert_eq!((needs[1].minutes, needs[1].search_minutes()), (156, 171));
    assert_eq!(
        targets(Some(obs(80.0)), Some(obs(80.0)), model)[0].search_minutes(),
        0
    );
}

#[test]
fn slider_has_each_reachable_decile_once_also_for_non_round_limits() {
    for percent in [0.0, 9.5, 50.0, 56.0, 80.0, 83.0, 100.0] {
        let options = targets(Some(obs(percent)), Some(obs(73.0)), MODEL);
        for decile in 1..=10 {
            let goal = f64::from(decile * 10);
            if goal > percent {
                assert_eq!(
                    options
                        .iter()
                        .filter(|n| (n.percent - goal).abs() < f64::EPSILON)
                        .count(),
                    1
                );
            }
        }
        assert_eq!(options.iter().filter(|n| n.car_limit).count(), 1);
    }
}
