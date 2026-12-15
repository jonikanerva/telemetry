//! Grid-side estimates. The source supplies all-in cents per kWh, including
//! contract charges. Energy allocation and EUR amounts are estimates.
mod plan;
pub use plan::{
    Band, Model, Need, Observation, RESERVE_MINUTES, Recommendation, Window, deadline, observe,
    targets, valid_until,
};
#[cfg(test)]
mod tests;

use crate::journal::charging::{GridInterval, History, Place};
use jiff::{SignedDuration, Timestamp, civil::Date, tz::TimeZone};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
pub struct Price {
    pub from: Timestamp,
    pub to: Timestamp,
    pub cents_kwh: f64,
}

/// Inclusive local dates for a half-open metering interval. A reading
/// ending exactly at midnight does not require the following day's tariff.
#[must_use]
pub fn meter_dates(interval: &GridInterval, zone: &TimeZone) -> Option<(Date, Date)> {
    if interval.from >= interval.to {
        return None;
    }
    let first = interval.from.to_zoned_datetime(zone.clone()).date();
    let last = (interval.to - SignedDuration::from_nanos(1))
        .to_zoned_datetime(zone.clone())
        .date();
    Some((first, last))
}

/// Request only the local dates touched by supported home energy. The
/// provider takes both dates inclusively, at most 31 at a time.
#[must_use]
pub fn history_ranges(history: &History, zone: &TimeZone) -> Vec<(Date, Date)> {
    let mut days = BTreeSet::new();
    for (mut day, last) in history
        .sessions
        .iter()
        .filter(|s| s.place == Place::Home)
        .flat_map(|s| &s.grid.intervals)
        .filter_map(|i| meter_dates(i, zone))
    {
        while day <= last {
            days.insert(day);
            let Ok(next) = day.tomorrow() else { break };
            day = next;
        }
    }
    let mut ranges: Vec<(Date, Date)> = Vec::new();
    let mut count = 0;
    for day in days {
        if let Some((_, end)) = ranges.last_mut()
            && count < 31
            && end.tomorrow().ok() == Some(day)
        {
            *end = day;
            count += 1;
        } else {
            ranges.push((day, day));
            count = 1;
        }
    }
    ranges
}

#[derive(Debug, Clone, Copy)]
pub struct Estimate {
    pub kwh: f64,
    pub euros: f64,
    pub complete: bool,
}

/// Sorted, non-overlapping prices and half-open meter intervals. Spread
/// each counter delta uniformly over its own elapsed time, never over
/// pauses or missing observations. A priced zero is still an observation.
#[must_use]
pub fn estimate(intervals: &[GridInterval], prices: &[Price]) -> Option<Estimate> {
    let mut result = Estimate {
        kwh: 0.0,
        euros: 0.0,
        complete: true,
    };
    let mut any_coverage = false;
    for i in intervals {
        let mut covered = SignedDuration::ZERO;
        let duration = i.to.duration_since(i.from);
        let start = prices.partition_point(|p| p.to <= i.from);
        for p in prices[start..].iter().take_while(|p| p.from < i.to) {
            let overlap = i.to.min(p.to).duration_since(i.from.max(p.from));
            if overlap <= SignedDuration::ZERO {
                continue;
            }
            let kwh = i.kwh * (overlap.as_secs_f64() / duration.as_secs_f64());
            result.kwh += kwh;
            result.euros += kwh * p.cents_kwh / 100.0;
            covered += overlap;
            any_coverage = true;
        }
        result.complete &= covered == duration && duration > SignedDuration::ZERO;
    }
    (any_coverage && result.euros.is_finite() && result.kwh.is_finite()).then_some(result)
}
