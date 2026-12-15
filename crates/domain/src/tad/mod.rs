//! Tesla Assisted Driving. The two since-reset counters are independent
//! observations in miles. Never carry a reading into a drive or add deltas
//! across drives, even if a drop looks like a temporary zero.

use crate::battery::{
    Gap, Limited, RawValue, SignalRow,
    value::{Extracted, extract},
};
use crate::calendar::{MAX_HISTORY, Period};
use crate::consumption::{self, GearInput, MILE_IN_KM, Samples, ValueField, meets_loss, periods};
use crate::journal::drive_pair;
use jiff::Timestamp;

pub const TOTAL: i32 = 258;
pub const ASSISTED: i32 = 259;
pub const FIELDS: [i32; 3] = [TOTAL, ASSISTED, ValueField::Odometer.number()];

fn miles(raw: &RawValue<'_>) -> Option<f64> {
    match extract(raw) {
        Extracted::Usable(n) if n >= 0.0 && (n * MILE_IN_KM).is_finite() => Some(n),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counters {
    pub at: Timestamp,
    pub assisted_km: f64,
    pub total_km: f64,
    pub share_percent: f64,
}

/// Both readings must be from the same vehicle instant. A double zero
/// can be transient and has no denominator. A lower, nonzero pair can
/// stand on its own after a reset.
#[must_use]
pub fn counters(at: Timestamp, assisted: &RawValue<'_>, total: &RawValue<'_>) -> Option<Counters> {
    let assisted = miles(assisted)?;
    let total = miles(total)?;
    (total > 0.0 && assisted <= total).then(|| Counters {
        at,
        assisted_km: assisted * MILE_IN_KM,
        total_km: total * MILE_IN_KM,
        share_percent: assisted / total * 100.0,
    })
}

#[derive(Debug, Clone, Copy)]
pub struct Span {
    pub start: Timestamp,
    pub end: Timestamp,
}

/// Whole completed drives overlapping the selected Helsinki days.
#[must_use]
pub fn completed(period: &Period, gears: &GearInput) -> Vec<Span> {
    periods(gears)
        .into_iter()
        .filter_map(|p| {
            let end = p.end?;
            (p.start < period.to && end > period.from).then_some(Span {
                start: p.start,
                end,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Evidence {
    Observed {
        from: Timestamp,
        to: Timestamp,
        assisted_km: f64,
        total_km: Option<f64>,
        share_percent: Option<f64>,
    },
    Missing,
    Loss,
    Inconsistent,
    MissingDistance,
    Truncated,
}

#[derive(Debug)]
pub struct Drive {
    pub span: Span,
    pub distance_km: Option<f64>,
    pub evidence: Evidence,
}

#[derive(Debug, Clone, Copy)]
struct Reading {
    at: Timestamp,
    miles: Option<f64>,
}

fn inside(rows: &[Reading], span: Span) -> &[Reading] {
    let start = rows.partition_point(|r| r.at < span.start);
    let end = rows.partition_point(|r| r.at <= span.end);
    rows.get(start..end).unwrap_or_default()
}

fn broken(rows: &[Reading]) -> bool {
    rows.iter().any(|r| r.miles.is_none())
        || rows
            .iter()
            .zip(rows.iter().skip(1))
            .any(|(a, b)| b.miles < a.miles)
}

#[derive(Clone, Copy)]
struct Change {
    miles: f64,
    roundoff: f64,
}

impl Change {
    fn between(start: f64, end: f64) -> Self {
        Self {
            miles: end - start,
            // Subtracting large counters can leave a small difference.
            // Its precision depends on the original readings.
            roundoff: f64::EPSILON * start.abs().max(end.abs()),
        }
    }

    fn exceeds(self, limit: Self) -> bool {
        // An unchanged counter cannot support any positive distance.
        if limit.miles == 0.0 {
            return self.miles > 0.0;
        }
        self.miles - limit.miles > self.roundoff + limit.roundoff
    }
}

fn evidence(assisted: &[Reading], totals: &[Reading], distance: Option<Change>) -> Evidence {
    if broken(assisted) || broken(totals) {
        return Evidence::Inconsistent;
    }
    let (Some(first), Some(last)) = (assisted.first(), assisted.last()) else {
        return Evidence::Missing;
    };
    if first.at == last.at {
        return Evidence::Missing;
    }
    let (Some(start), Some(end)) = (first.miles, last.miles) else {
        return Evidence::Inconsistent;
    };
    let delta = Change::between(start, end);
    let total_at = |at| {
        let index = totals.binary_search_by_key(&at, |r| r.at).ok()?;
        totals.get(index)?.miles
    };
    let total = total_at(first.at)
        .zip(total_at(last.at))
        .map(|(a, b)| Change::between(a, b));
    // Even the first sample in a drive can be a transient low reading.
    // Use the journal distance as a ceiling, never as the percentage base.
    if distance.is_none() && (delta.miles > 0.0 || total.is_some_and(|d| d.miles > 0.0)) {
        return Evidence::MissingDistance;
    }
    if assisted.iter().any(|r| {
        r.miles
            .zip(total_at(r.at))
            .is_some_and(|(a, t)| a > t || t == 0.0)
    }) || total.is_some_and(|d| delta.exceeds(d))
        || distance.is_some_and(|d| delta.exceeds(d) || total.is_some_and(|n| n.exceeds(d)))
    {
        return Evidence::Inconsistent;
    }
    // Only a rounding excess can remain. Keep the share within 0..=100.
    let total = total.map(|d| d.miles);
    let delta = total.map_or(delta.miles, |d| delta.miles.min(d));
    Evidence::Observed {
        from: first.at,
        to: last.at,
        assisted_km: delta * MILE_IN_KM,
        total_km: total.map(|d| d * MILE_IN_KM),
        share_percent: total.filter(|d| *d > 0.0).map(|d| delta / d * 100.0),
    }
}

/// Each field has the calendar's own limit. A cut can hide a counter
/// decrease or a gap, so no change is reported from incomplete input.
#[must_use]
pub fn drives(
    spans: &[Span],
    rows: &[(i32, SignalRow<'_>)],
    gaps: &Limited<Gap>,
) -> Limited<Drive> {
    let truncated = gaps.truncated
        || FIELDS
            .iter()
            .any(|f| rows.iter().filter(|(id, _)| id == f).count() > MAX_HISTORY);
    let readings = |field| {
        let mut values: Vec<_> = rows
            .iter()
            .filter(|(id, _)| *id == field)
            .map(|(_, r)| Reading {
                at: r.times.created_at,
                miles: miles(&r.value),
            })
            .collect();
        values.sort_unstable_by_key(|r| r.at);
        values
    };
    let assisted = readings(ASSISTED);
    let total = readings(TOTAL);
    let odometer: Vec<_> = rows
        .iter()
        .filter(|(id, _)| *id == ValueField::Odometer.number())
        .filter_map(|(_, r)| {
            consumption::sample(ValueField::Odometer, r.times.created_at, &r.value)
        })
        .collect();
    let samples = Samples::new(&odometer);
    let items = spans
        .iter()
        .rev()
        .map(|&span| {
            let period = consumption::Period {
                start: span.start,
                end: Some(span.end),
            };
            let pair = drive_pair(&samples, ValueField::Odometer, span.start, span.end);
            let distance = pair
                .start
                .zip(pair.end)
                .map(|(a, b)| Change::between(a.value, b.value))
                .filter(|d| d.miles >= 0.0 && (d.miles * MILE_IN_KM).is_finite());
            let evidence = if meets_loss(period, span.end, &gaps.items) {
                Evidence::Loss
            } else if truncated {
                Evidence::Truncated
            } else {
                evidence(inside(&assisted, span), inside(&total, span), distance)
            };
            Drive {
                span,
                distance_km: distance
                    .filter(|_| !truncated)
                    .map(|d| d.miles * MILE_IN_KM),
                evidence,
            }
        })
        .collect();
    Limited { items, truncated }
}

#[cfg(test)]
mod tests;
