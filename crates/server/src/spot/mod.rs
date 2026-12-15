//! Server-only price adapter. Only approved timing parameters can reach
//! the fixed origin. A price failure never invalidates a telemetry read.
#[cfg(any(test, feature = "test-server"))]
mod fake;
mod http;
pub(crate) mod plan;
#[cfg(test)]
mod tests;

use crate::{
    app::AppState,
    config::{ConfigError, Vars},
};
use axum::extract::FromRef;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde_json::Value;
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use telemetry_web_domain::{
    journal::charging::{GridInterval, History},
    pricing::{Model, Price, Window, history_ranges, meter_dates},
};
use tokio::time::timeout;

#[derive(Clone, Debug)]
pub(crate) struct Spot {
    source: Source,
    model: Model,
}

#[derive(Clone, Debug)]
enum Source {
    Disabled,
    Online(Arc<http::Client>),
    #[cfg(any(test, feature = "test-server"))]
    Fixture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    Disabled,
    Insufficient,
    Unavailable,
}

#[derive(Debug, Clone, Copy)]
enum Query {
    History(Date, Date),
    All,
    Cheapest(u32, Timestamp),
}

const DEFAULT_MODEL: Model = Model {
    capacity_kwh: 75.0,
    power_kw: 11.0,
    loss_percent: 0.0,
};

// Do not let a slow price service consume the remaining request deadline
// after a cold database read. Leave a second to return the telemetry.
pub(crate) fn budget(started: tokio::time::Instant) -> Duration {
    crate::app::REQUEST_TIMEOUT
        .saturating_sub(Duration::from_secs(1))
        .saturating_sub(started.elapsed())
        .min(Duration::from_secs(5))
}

impl FromRef<AppState> for Spot {
    fn from_ref(state: &AppState) -> Self {
        state.spot.clone()
    }
}

impl Spot {
    pub(crate) const fn disabled() -> Self {
        Self {
            source: Source::Disabled,
            model: DEFAULT_MODEL,
        }
    }

    #[cfg(any(test, feature = "test-server"))]
    pub(crate) const fn fixture() -> Self {
        Self {
            source: Source::Fixture,
            model: DEFAULT_MODEL,
        }
    }

    pub(crate) fn from_vars(vars: &Vars<'_>) -> Result<Self, ConfigError> {
        let setting = |name, default, min, max| {
            let Some(value) = vars.get(name) else {
                return Ok(default);
            };
            value
                .to_str()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|n| (min..=max).contains(n))
                .ok_or(ConfigError::Invalid {
                    name,
                    reason: "outside the charging model range",
                })
        };
        let model = Model {
            capacity_kwh: setting("HOME_USABLE_KWH", DEFAULT_MODEL.capacity_kwh, 1.0, 200.0)?,
            power_kw: setting("HOME_CHARGING_KW", DEFAULT_MODEL.power_kw, 1.0, 22.0)?,
            loss_percent: setting("HOME_LOSS_PERCENT", DEFAULT_MODEL.loss_percent, 0.0, 50.0)?,
        };
        let source = if let Some(key) = vars.get("SPOT_PRICE_API_KEY") {
            let client = key
                .to_str()
                .and_then(http::Client::new)
                .ok_or(ConfigError::Invalid {
                    name: "SPOT_PRICE_API_KEY",
                    reason: "invalid credential or HTTPS configuration",
                })?;
            Source::Online(Arc::new(client))
        } else {
            Source::Disabled
        };
        Ok(Self { source, model })
    }

    async fn get(&self, query: Query, scenario: Option<&str>) -> Result<Value, Failure> {
        let bytes = match (&self.source, scenario) {
            (Source::Disabled, _) => return Err(Failure::Disabled),
            (Source::Online(client), _) => client.fetch(query).await?,
            #[cfg(any(test, feature = "test-server"))]
            (Source::Fixture, name) => fake::answer(query, name).await?,
        };
        serde_json::from_slice(&bytes).map_err(|_| Failure::Unavailable)
    }

    async fn list(&self, query: Query, scenario: Option<&str>) -> Result<Vec<Price>, Failure> {
        let value = self.get(query, scenario).await?;
        let prices = prices(&value).ok_or(Failure::Unavailable)?;
        match value["available"].as_bool() {
            Some(true) if !prices.is_empty() => Ok(prices),
            Some(false) if prices.is_empty() => Ok(vec![]),
            _ => Err(Failure::Unavailable),
        }
    }

    pub(crate) async fn history(
        &self,
        started: tokio::time::Instant,
        history: &History,
        zone: &TimeZone,
        scenario: Option<&str>,
    ) -> Historical {
        let ranges = history_ranges(history, zone);
        // Only a valid reply clears a range, even if it has no prices.
        // A timeout leaves the current and unattempted ranges unavailable.
        let mut result = Historical {
            prices: Vec::new(),
            disabled: matches!(self.source, Source::Disabled),
            unavailable: ranges.iter().copied().collect(),
            zone: zone.clone(),
        };
        if result.disabled {
            return result;
        }
        let load = async {
            for (from, to) in ranges {
                if let Ok(list) = self.list(Query::History(from, to), scenario).await
                    && list.iter().all(|p| {
                        (from..=to).contains(&p.from.to_zoned_datetime(zone.clone()).date())
                    })
                {
                    result.unavailable.remove(&(from, to));
                    result.prices.extend(list);
                }
            }
        };
        let _elapsed = timeout(budget(started), load).await;
        result
    }
}

pub(crate) struct Historical {
    pub prices: Vec<Price>,
    pub disabled: bool,
    unavailable: BTreeSet<(Date, Date)>,
    zone: TimeZone,
}

impl Historical {
    pub fn unavailable_for(&self, intervals: &[GridInterval]) -> bool {
        !self.unavailable.is_empty()
            && intervals.iter().any(|i| {
                meter_dates(i, &self.zone).is_some_and(|(first, last)| {
                    self.unavailable
                        .iter()
                        .any(|&(from, to)| first <= to && last >= from)
                })
            })
    }
}

// Decode through Value to reject positional arrays and keep the last
// occurrence of a repeated key. No transport details leave this module.
fn timestamp(value: &Value) -> Option<Timestamp> {
    let time: Timestamp = value.as_str()?.parse().ok()?;
    crate::wire::Instant::from_timestamp(time)
        .ok()
        .map(crate::wire::Instant::timestamp)
}

fn prices(value: &Value) -> Option<Vec<Price>> {
    if value["forecast"] == true {
        return None;
    }
    let mut list = Vec::new();
    let mut previous = None;
    for item in value["prices"].as_array()? {
        let from = timestamp(&item["deliveryStart"])?;
        let to = timestamp(&item["deliveryEnd"])?;
        if from >= to || previous.is_some_and(|end| from < end) || item["estimated"] == true {
            return None;
        }
        list.push(Price {
            from,
            to,
            cents_kwh: item["totalCentsKwh"].as_f64()?,
        });
        previous = Some(to);
    }
    Some(list)
}

fn window(value: &Value) -> Option<Window> {
    let prices = prices(value)?;
    let from = timestamp(&value["startLocal"])?;
    let to = timestamp(&value["endLocal"])?;
    if prices.first()?.from != from
        || prices.last()?.to != to
        || prices.windows(2).any(|p| p[0].to != p[1].from)
    {
        return None;
    }
    Some(Window {
        prices,
        from,
        to,
        average: value["averageTotalCentsKwh"].as_f64()?,
    })
}
