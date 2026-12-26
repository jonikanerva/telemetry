//! Synthetic upstream replies. Both adapters share decoding and costing.
use super::{Failure, Query};
use jiff::ToSpan;
use serde_json::{Value, json};

pub(super) async fn answer(query: Query, scenario: Option<&str>) -> Result<Vec<u8>, Failure> {
    let entry = |start: &str, end: &str, total: f64| json!({"deliveryStart": start, "deliveryEnd": end, "totalCentsKwh": total});
    let list = |prices: Vec<Value>| json!({"available": !prices.is_empty(), "prices": prices});
    let early = entry("2026-11-27T21:30:00Z", "2026-11-27T22:00:00Z", 25.0);
    let night = entry("2026-11-27T22:00:00Z", "2026-11-27T23:00:00Z", 6.5);
    let later = entry("2026-11-27T23:00:00Z", "2026-11-28T00:00:00Z", 11.5);
    let last_rate = if scenario == Some("charge-stale") {
        32.475
    } else {
        27.0
    };
    let end = entry("2026-11-28T00:00:00Z", "2026-11-28T01:00:00Z", last_rate);
    let value = match (scenario, query) {
        (Some("charge-outage"), _) => return Err(Failure::Unavailable),
        (
            Some(
                "charge-plan" | "charge-stale" | "charge-old-limit" | "charge-midnight"
                | "charge-aging" | "ohjaamo",
            ),
            Query::All,
        ) => list(vec![early, night, later, end]),
        (
            Some(
                "charge-plan" | "charge-stale" | "charge-old-limit" | "charge-midnight"
                | "charge-aging" | "ohjaamo",
            ),
            Query::Cheapest(minutes, end_time),
        ) if end_time.to_string() == "2026-11-28T05:00:00Z" => {
            let (to, average, prices) = match minutes {
                40 | 56 => ("2026-11-28T01:00:00+02:00", 6.5, vec![night]),
                81 | 97 => ("2026-11-28T02:00:00+02:00", 9.0, vec![night, later]),
                122 | 163 | 179 => (
                    "2026-11-28T03:00:00+02:00",
                    (6.5 + 11.5 + last_rate) / 3.0,
                    vec![night, later, end],
                ),
                _ => return Err(Failure::Insufficient),
            };
            json!({"startLocal":"2026-11-28T00:00:00+02:00", "endLocal":to, "averageTotalCentsKwh":average, "prices":prices})
        }
        (Some("charge-limit"), Query::All) => list(vec![early]),
        (Some("charge-limit"), Query::Cheapest(_, _)) => return Err(Failure::Insufficient),
        (Some("history-timeout"), Query::History(from, _)) if from.to_string() == "2026-11-25" => {
            return std::future::pending().await;
        }
        (Some("split-history"), Query::History(from, _)) if from.to_string() == "2026-11-25" => {
            return Err(Failure::Unavailable);
        }
        (Some("split-history"), Query::History(from, _)) if from.to_string() == "2026-11-27" => {
            list(vec![early])
        }
        (Some("charge-partial"), Query::History(_, _)) => list(vec![entry(
            "2026-11-23T21:45:00Z",
            "2026-11-23T22:00:00Z",
            10.0,
        )]),
        // Ten cents on odd local dates and twenty on even ones.
        (
            Some("home-costs" | "home-cost-gap" | "home-cost-overnight"),
            Query::History(from, to),
        ) => {
            let zone = crate::calendar::helsinki().map_err(|_| Failure::Unavailable)?;
            let midnight = |day: jiff::civil::Date| {
                day.to_zoned_datetime(zone.clone())
                    .map(|at| at.timestamp().to_string())
                    .map_err(|_| Failure::Unavailable)
            };
            let mut days = Vec::new();
            for day in from.series(1.day()).take_while(|day| *day <= to) {
                let next = day.tomorrow().map_err(|_| Failure::Unavailable)?;
                let cents = if day.day() % 2 == 1 { 10.0 } else { 20.0 };
                days.push(entry(&midnight(day)?, &midnight(next)?, cents));
            }
            list(days)
        }
        (Some("charging" | "ohjaamo"), Query::History(from, to))
            if from.to_string() == "2026-11-23" && to.to_string() == "2026-11-24" =>
        {
            list(vec![
                entry("2026-11-23T21:45:00Z", "2026-11-23T22:00:00Z", 10.0),
                entry("2026-11-23T22:00:00Z", "2026-11-23T22:15:00Z", 20.0),
            ])
        }
        _ => list(vec![]),
    };
    serde_json::to_vec(&value).map_err(|_| Failure::Unavailable)
}
