//! Tesla Assisted Driving. The two since-reset counters are independent
//! observations in miles. A paired reading during a verified stationary
//! period may anchor its adjacent drive. Never add deltas across drives.

use crate::battery::{
    Gap, Limited, RawValue, SignalRow,
    value::{Extracted, extract},
};
use crate::calendar::{MAX_HISTORY, Period};
use crate::consumption::{
    self, Gear, GearInput, MILE_IN_KM, Samples, ValueField, meets_loss, periods,
};
use crate::journal::drive_pair;
use jiff::{SignedDuration, Timestamp};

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
    /// Only when the odometer was sampled at both shifts. Does not
    /// estimate how much assistance was used outside the measured part.
    pub minimum_share_percent: Option<f64>,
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

#[derive(Clone, Copy)]
struct DriveDistance {
    estimate: Option<Change>,
    both_shifts: bool,
}

impl DriveDistance {
    // The journal can estimate a distance from samples inside a drive.
    // Only shift-to-shift readings establish a whole-drive denominator.
    fn minimum_share(self, observed: Evidence) -> Option<f64> {
        let Evidence::Observed {
            assisted_km,
            total_km: None,
            ..
        } = observed
        else {
            return None;
        };
        let miles = self.estimate?.miles;
        (self.both_shifts && assisted_km > 0.0 && miles > 0.0)
            .then(|| (assisted_km / (miles * MILE_IN_KM) * 100.0).min(100.0))
    }
}

// Use exactly the same eligibility rule for choosing and displaying a floor.
fn prefer_interval(wide: Evidence, paired: Evidence, distance: DriveDistance) -> Evidence {
    let Evidence::Observed {
        share_percent: Some(share),
        ..
    } = paired
    else {
        return wide;
    };
    if distance
        .minimum_share(wide)
        .is_some_and(|floor| floor > share)
    {
        return wide;
    }
    paired
}

// Independent assisted publications can fall just before or after a run
// of paired samples. Inspect the longest directly comparable interval.
fn measured(assisted: &[Reading], totals: &[Reading], distance: DriveDistance) -> Evidence {
    let all = evidence(assisted, totals, distance.estimate);
    if !matches!(all, Evidence::Observed { total_km: None, .. }) {
        return all;
    }
    let mut matched = assisted
        .iter()
        .filter(|r| totals.binary_search_by_key(&r.at, |t| t.at).is_ok());
    let (Some(first), Some(last)) = (matched.next(), matched.next_back()) else {
        return all;
    };
    let span = Span {
        start: first.at,
        end: last.at,
    };
    let paired = evidence(
        inside(assisted, span),
        inside(totals, span),
        distance.estimate,
    );
    if paired == Evidence::Inconsistent {
        return paired;
    }
    prefer_interval(all, paired, distance)
}

struct History<'a> {
    assisted: &'a [Reading],
    totals: &'a [Reading],
    odometer: &'a Samples,
    gears: &'a GearInput,
    gaps: &'a [Gap],
}

impl History<'_> {
    // At a connection the two counters may arrive a few seconds before
    // the odometer. Require Park throughout the interval, no loss, and
    // an independent stationary odometer reading within one reporting
    // interval of the pair and one odometer step of the shift.
    fn parked_pair(&self, row: &Reading, edge: Timestamp, miles: f64) -> bool {
        let tolerance = SignedDuration::from_secs(30);
        let Some(&(nearby, _)) = self
            .odometer
            .between(ValueField::Odometer, row.at - tolerance, row.at + tolerance)
            .iter()
            .filter(|(at, _)| {
                if row.at < edge {
                    *at < edge
                } else {
                    *at > edge
                }
            })
            .min_by_key(|(at, _)| at.duration_since(row.at).abs())
        else {
            return false;
        };
        let start = edge.min(row.at).min(nearby);
        let end = edge.max(row.at).max(nearby);
        let gears = &self.gears.readings;
        let i = gears.partition_point(|(at, _)| *at <= start);
        // A departure is the first moving sample. An arrival is the
        // first parked sample, and its following interval includes end.
        let j = gears.partition_point(|(at, _)| *at < end || (*at == end && end != edge));
        if end.duration_since(start) > SignedDuration::from_hours(24)
            || !matches!(gears.get(..i).and_then(|r| r.last()), Some((_, Gear::Park)))
            || gears
                .get(i..j)
                .is_none_or(|r| r.iter().any(|(_, g)| *g != Gear::Park))
            || self.gaps.iter().any(|g| g.from <= end && g.to >= start)
            || self.totals.binary_search_by_key(&row.at, |t| t.at).is_err()
        {
            return false;
        }
        self.odometer
            .between(ValueField::Odometer, start, end)
            .iter()
            .all(|&(_, value)| {
                !Change::between(value.min(miles), value.max(miles))
                    .exceeds(Change::between(0.0, 0.1))
            })
    }

    fn observe(
        &self,
        span: Span,
        pair: crate::journal::Readings,
        distance: DriveDistance,
    ) -> Evidence {
        let during = inside(self.assisted, span);
        let inner = measured(during, inside(self.totals, span), distance);
        if !matches!(inner, Evidence::Observed { .. } | Evidence::Missing) {
            return inner;
        }
        let from = self.assisted.partition_point(|r| r.at < span.start);
        let until = self.assisted.partition_point(|r| r.at <= span.end);
        let mut covered = span;
        if during.first().is_none_or(|first| first.at != span.start)
            && let Some(start) = pair.start.filter(|r| r.at == span.start)
            && let Some(prev) = self.assisted.get(..from).and_then(|r| r.last())
            && self.parked_pair(prev, span.start, start.value)
        {
            covered.start = prev.at;
        }
        if during.last().is_none_or(|last| last.at != span.end)
            && let Some(end) = pair.end.filter(|r| r.at == span.end)
            && let Some(next) = self.assisted.get(until)
            && self.parked_pair(next, span.end, end.value)
        {
            covered.end = next.at;
        }
        if covered.start == span.start && covered.end == span.end {
            return inner;
        }
        let extended = measured(
            inside(self.assisted, covered),
            inside(self.totals, covered),
            distance,
        );
        match extended {
            Evidence::Observed {
                share_percent: Some(_),
                ..
            } => extended,
            Evidence::Observed { .. } => prefer_interval(extended, inner, distance),
            _ => inner,
        }
    }
}

/// Each field has the calendar's own limit. A cut can hide a counter
/// decrease or a gap, so no change is reported from incomplete input.
#[must_use]
pub fn drives(
    spans: &[Span],
    gears: &GearInput,
    rows: &[(i32, SignalRow<'_>)],
    gaps: &Limited<Gap>,
) -> Limited<Drive> {
    let truncated = gears.truncated
        || gaps.truncated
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
    let history = History {
        assisted: &assisted,
        totals: &total,
        odometer: &samples,
        gears,
        gaps: &gaps.items,
    };
    let items = spans
        .iter()
        .rev()
        .map(|&span| {
            let period = consumption::Period {
                start: span.start,
                end: Some(span.end),
            };
            let pair = drive_pair(&samples, ValueField::Odometer, span.start, span.end);
            let estimate = pair
                .start
                .zip(pair.end)
                .map(|(a, b)| Change::between(a.value, b.value))
                .filter(|d| d.miles >= 0.0 && (d.miles * MILE_IN_KM).is_finite());
            let distance = DriveDistance {
                estimate,
                both_shifts: pair.start.is_some_and(|s| s.at == span.start)
                    && pair.end.is_some_and(|s| s.at == span.end),
            };
            let evidence = if meets_loss(period, span.end, &gaps.items) {
                Evidence::Loss
            } else if truncated {
                Evidence::Truncated
            } else {
                history.observe(span, pair, distance)
            };
            Drive {
                span,
                distance_km: estimate
                    .filter(|_| !truncated)
                    .map(|d| d.miles * MILE_IN_KM),
                evidence,
                minimum_share_percent: distance.minimum_share(evidence),
            }
        })
        .collect();
    Limited { items, truncated }
}

#[cfg(test)]
mod tests;
