use super::{Failure, Query, Spot, window};
use crate::{
    battery::{
        dto::Connection,
        handler::{problem, scenario},
        map,
    },
    calendar::helsinki,
    problem::{Problem, ProblemCode},
    snapshot,
    wire::Instant,
};
use axum::{
    Json,
    extract::State,
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use jiff::{Timestamp, tz::TimeZone};
use serde::Serialize;
use std::collections::BTreeMap;
use telemetry_web_domain::{
    battery::{VehicleCount, connection},
    pricing::{Band, Need, Observation, Price, Window, observe, targets, valid_until},
    snapshot::SnapshotField,
};
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct NextCharge {
    generated_at: Instant,
    /// Hide the plan and price indicators at this UTC instant.
    valid_until: Instant,
    connection: Connection,
    #[schema(required = true)]
    battery: Option<ChargeObservation>,
    #[schema(required = true)]
    limit: Option<ChargeObservation>,
    capacity_kwh: f64,
    power_kw: f64,
    loss_percent: f64,
    deadline: Instant,
    reserve_minutes: u32,
    published: Published,
    targets: Vec<ChargeTarget>,
}

#[derive(Serialize, ToSchema)]
pub struct ChargeObservation {
    at: Instant,
    percent: f64,
    fresh: bool,
    age_seconds: f64,
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Published {
    Disabled,
    Unavailable,
    Missing,
    Coverage {
        from: Instant,
        to: Instant,
        gaps: bool,
    },
}

#[derive(Serialize, ToSchema)]
pub struct ChargeTarget {
    percent: f64,
    car_limit: bool,
    grid_kwh: f64,
    minutes: u32,
    #[schema(required = true)]
    now_euros: Option<f64>,
    recommendation: ChargeWindow,
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChargeWindow {
    Reached,
    TooLong,
    Disabled,
    Insufficient,
    Unavailable,
    Offer {
        from: Instant,
        /// Estimated finish. The search reserve is not charging time.
        to: Instant,
        start_tomorrow: bool,
        end_tomorrow: bool,
        /// All-in average over the actual charge only.
        average_cents_kwh: f64,
        band: PriceBand,
        euros: f64,
        /// Same energy priced at the average of the full reserved window.
        window_euros: f64,
        #[schema(required = true)]
        saving_euros: Option<f64>,
        start_now: bool,
    },
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PriceBand {
    VeryCheap,
    Cheap,
    Medium,
    Expensive,
}

fn coverage(response: &Result<Vec<Price>, Failure>) -> Published {
    match response {
        Err(Failure::Disabled) => Published::Disabled,
        Err(_) => Published::Unavailable,
        Ok(prices) => match (prices.first(), prices.last()) {
            (Some(first), Some(last)) => Published::Coverage {
                from: Instant::truncated(first.from),
                to: Instant::truncated(last.to),
                gaps: prices.windows(2).any(|p| p[0].to != p[1].from),
            },
            _ => Published::Missing,
        },
    }
}

type Windows = BTreeMap<u32, Result<Window, Failure>>;

impl Spot {
    // Send one request per distinct duration, prioritising the default.
    // The price list can hold the other outbound slot. Keep completed
    // windows even if fetching the remaining choices exhausts the budget.
    async fn windows(
        &self,
        needs: &[Need],
        deadline: Timestamp,
        scenario: Option<&str>,
        results: &mut Windows,
    ) {
        let mut order: Vec<_> = needs.iter().collect();
        order.sort_by_key(|need| (need.percent.to_bits() != 80.0_f64.to_bits(), need.minutes));
        for need in order {
            let duration = need.search_minutes();
            if (1..=1440).contains(&duration) && !results.contains_key(&duration) {
                let result = self
                    .get(Query::Cheapest(duration, deadline), scenario)
                    .await
                    .and_then(|v| window(&v).ok_or(Failure::Unavailable));
                results.insert(duration, result);
            }
        }
    }
}

fn target(
    need: &Need,
    now: Timestamp,
    zone: &TimeZone,
    deadline: Timestamp,
    prices: &[Price],
    windows: &Windows,
) -> ChargeTarget {
    let now_euros = need.cost(now, prices);
    let recommendation = match windows.get(&need.search_minutes()) {
        _ if need.minutes == 0 => ChargeWindow::Reached,
        _ if need.search_minutes() > 1440 => ChargeWindow::TooLong,
        Some(Err(Failure::Disabled)) => ChargeWindow::Disabled,
        Some(Err(Failure::Insufficient)) => ChargeWindow::Insufficient,
        Some(Ok(w)) => match need.quote(now, deadline, w, now_euros) {
            Some(quote) => {
                let after_today = |at: Timestamp| {
                    at.to_zoned_datetime(zone.clone()).date()
                        > now.to_zoned_datetime(zone.clone()).date()
                };
                ChargeWindow::Offer {
                    from: Instant::truncated(w.from),
                    to: Instant::truncated(quote.finish),
                    start_tomorrow: after_today(w.from),
                    end_tomorrow: after_today(quote.finish),
                    average_cents_kwh: quote.cents_kwh,
                    euros: quote.euros,
                    window_euros: quote.window_euros,
                    saving_euros: quote.saving,
                    start_now: quote.saving.is_some_and(|s| s <= 0.0),
                    band: match quote.band {
                        Band::VeryCheap => PriceBand::VeryCheap,
                        Band::Cheap => PriceBand::Cheap,
                        Band::Medium => PriceBand::Medium,
                        Band::Expensive => PriceBand::Expensive,
                    },
                }
            }
            None => ChargeWindow::Insufficient,
        },
        _ => ChargeWindow::Unavailable,
    };
    ChargeTarget {
        percent: need.percent,
        car_limit: need.car_limit,
        grid_kwh: need.grid_kwh,
        minutes: need.minutes,
        now_euros,
        recommendation,
    }
}

/// Price the limit and all reachable ten-percent targets using published prices.
/// A browser session is required. This operation never controls the car.
#[utoipa::path(
    get, path = "/next-charge", operation_id = "getNextCharge", tag = "calendar",
    responses(
        (status = 200, description = "Observations, assumptions, coverage and independent target estimates.", body = NextCharge),
        (status = 413, description = "Request too large.", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Data contract or internal failure.", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "Database unavailable, busy, or timed out.", body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn get_next_charge(
    State(spot): State<Spot>,
    State(snapshot): State<snapshot::State>,
    headers: HeaderMap,
) -> Response {
    let started = tokio::time::Instant::now();
    let name = scenario(&headers);
    let scenario = name.as_deref();
    let rows = match snapshot.source.snapshot_rows(scenario).await {
        Ok(rows) => rows,
        Err(error) => return problem(error).into_response(),
    };
    if rows.vehicles == VehicleCount::Many {
        return Problem::new(ProblemCode::DataContractViolation).into_response();
    }
    let Ok(zone) = helsinki() else {
        return Problem::new(ProblemCode::InternalError).into_response();
    };
    let Ok(connection) = map::connection(connection(rows.connectivity)) else {
        return Problem::new(ProblemCode::InternalError).into_response();
    };
    let now = rows.now;
    let Some(deadline) = telemetry_web_domain::pricing::deadline(now, &zone) else {
        return Problem::new(ProblemCode::InternalError).into_response();
    };
    let battery = observe(&rows.signals, SnapshotField::BatteryLevel, now);
    let limit = observe(&rows.signals, SnapshotField::ChargeLimitSoc, now);
    let needs = targets(battery, limit, spot.model);
    let mut windows = Windows::new();
    let budget = super::budget(started);
    let (published, _) = tokio::join!(
        tokio::time::timeout(budget, spot.list(Query::All, scenario)),
        tokio::time::timeout(
            budget,
            spot.windows(&needs, deadline, scenario, &mut windows)
        )
    );
    let list = published.unwrap_or(Err(Failure::Unavailable));
    let prices = list.as_deref().unwrap_or_default();
    let observation = |s: Observation| ChargeObservation {
        at: Instant::truncated(s.at),
        percent: s.percent,
        fresh: s.fresh,
        age_seconds: now.duration_since(s.at).as_secs_f64(),
    };
    let targets: Vec<_> = needs
        .iter()
        .map(|n| target(n, now, &zone, deadline, prices, &windows))
        .collect();
    let starts = targets.iter().filter_map(|t| match &t.recommendation {
        ChargeWindow::Offer { from, .. } => Some(from.timestamp()),
        _ => None,
    });
    let Some(until) = valid_until(now, &zone, deadline, [battery, limit], starts) else {
        return Problem::new(ProblemCode::InternalError).into_response();
    };
    Json(NextCharge {
        generated_at: Instant::truncated(now),
        valid_until: Instant::truncated(until),
        connection,
        battery: battery.map(observation),
        limit: limit.map(observation),
        capacity_kwh: spot.model.capacity_kwh,
        power_kw: spot.model.power_kw,
        loss_percent: spot.model.loss_percent,
        deadline: Instant::truncated(deadline),
        reserve_minutes: telemetry_web_domain::pricing::RESERVE_MINUTES,
        published: coverage(&list),
        targets,
    })
    .into_response()
}
