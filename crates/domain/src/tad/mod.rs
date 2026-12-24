//! Tesla Assisted Driving. The vehicle counts all miles and assisted miles
//! since a reset. It refreshes the assisted counter only after a full mile
//! and at a connection. Between these it repeats an old value, even beside
//! a current total. Only a refreshed reading can anchor a measurement.
//! The driver's pedals locate the manual miles between two anchors.

mod manual;

use self::manual::{Trip, divide, presses};
use crate::battery::{
    Gap, Limited, RawValue, SignalRow,
    value::{Extracted, extract},
};
use crate::calendar::{MAX_HISTORY, Period};
use crate::consumption::{self, GearInput, MILE_IN_KM, Samples, ValueField, meets_loss, periods};
use crate::journal::drive_pair;
use jiff::{SignedDuration, Timestamp};

pub const TOTAL: i32 = 258;
pub const ASSISTED: i32 = 259;
pub const ACCELERATOR: i32 = 12;
pub const BRAKE: i32 = 13;
pub const FIELDS: [i32; 5] = [
    TOTAL,
    ASSISTED,
    ValueField::Odometer.number(),
    ACCELERATOR,
    BRAKE,
];

/// Miles (48 m). The counters and the pedals agree to about this distance,
/// so a shorter takeover cannot be told from noise.
const NOTABLE: f64 = 0.03;

/// Miles. A larger assisted excess is a fault, not a rounding difference of
/// the odometer between two totals.
const EXCESS: f64 = 0.25;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// Where in the drive the driver was in control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Departure,
    /// Assistance was on before and the drive went on afterwards.
    Takeover,
    Arrival,
}

/// A stretch with pedal use that the counters confirm as manual driving.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Manual {
    pub stage: Stage,
    pub from: Timestamp,
    pub to: Timestamp,
    pub km: f64,
    pub brake: bool,
    pub accelerator: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Evidence {
    Observed {
        from: Timestamp,
        to: Timestamp,
        assisted_km: f64,
        total_km: f64,
        share_percent: f64,
        manual: Vec<Manual>,
    },
    Missing,
    Loss,
    Inconsistent,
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
    miles: f64,
}

/// The total counter around one instant.
#[derive(Debug, Clone, Copy)]
struct Position {
    before: f64,
    estimate: f64,
    after: f64,
}

struct Counter {
    readings: Vec<Reading>,
    /// A change up to this size, in miles, can wait for its report.
    step: f64,
}

impl Counter {
    /// A counter reports a change every 30 seconds. Interpolate between
    /// neighbours, or across a stop without a change. Never across a gap.
    fn position(&self, at: Timestamp) -> Option<Position> {
        let near = SignedDuration::from_secs(60);
        let same = |miles| Position {
            before: miles,
            estimate: miles,
            after: miles,
        };
        let i = self.readings.partition_point(|r| r.at < at);
        let before = i.checked_sub(1).and_then(|i| self.readings.get(i));
        let after = self.readings.get(i);
        if let Some(exact) = after.filter(|r| r.at == at) {
            return Some(same(exact.miles));
        }
        if let (Some(a), Some(b)) = (before, after)
            && b.miles >= a.miles
        {
            let gap = b.at.duration_since(a.at);
            let change = b.miles - a.miles;
            let part = at.duration_since(a.at).as_secs_f64() / gap.as_secs_f64();
            return (gap <= near || change <= self.step).then_some(Position {
                before: a.miles,
                estimate: a.miles + change * part,
                after: b.miles,
            });
        }
        // The first or last reading, or a reset between the two.
        [before, after]
            .into_iter()
            .flatten()
            .find(|r| at.duration_since(r.at).abs() <= near)
            .map(|r| same(r.miles))
    }
}

struct Totals {
    total: Counter,
    odometer: Counter,
}

impl Totals {
    /// Before 17 December 2026 the total arrived only after a full mile.
    /// The odometer then gives the distance between its readings.
    fn position(&self, at: Timestamp) -> Option<Position> {
        self.total.position(at).or_else(|| {
            let i = self.total.readings.partition_point(|r| r.at < at);
            let a = self.total.readings.get(i.checked_sub(1)?)?;
            let b = self.total.readings.get(i)?;
            let odometer = |at| self.odometer.position(at).map(|p| p.estimate);
            let (start, end) = (odometer(a.at)?, odometer(b.at)?);
            if b.miles < a.miles || end <= start {
                return None;
            }
            let part = ((odometer(at)? - start) / (end - start)).clamp(0.0, 1.0);
            let miles = a.miles + (b.miles - a.miles) * part;
            Some(Position {
                before: miles,
                estimate: miles,
                after: miles,
            })
        })
    }
}

/// The interval between two refreshed readings of the assisted counter.
#[derive(Debug, Clone, Copy)]
struct Segment {
    from: Timestamp,
    to: Timestamp,
    manual: f64,
    /// A reset, or more assisted than total miles.
    broken: bool,
}

impl Segment {
    fn meets(&self, span: Span) -> bool {
        self.from < span.end && self.to > span.start
    }
}

fn segments(assisted: &[Reading], totals: &Totals) -> Vec<Segment> {
    let mut anchors = Vec::new();
    let mut previous: Option<f64> = None;
    let equal = |a: f64, b: f64| a.total_cmp(&b).is_eq();
    for r in assisted {
        let total = totals
            .total
            .readings
            .binary_search_by_key(&r.at, |t| t.at)
            .ok();
        // Both counters can be zero for a moment after a wake-up.
        if r.miles <= 0.0 && total.is_none() {
            continue;
        }
        // The total reports only changes. A repeated total is the full
        // report of a new connection, with a current assisted counter.
        let connected = total
            .and_then(|i| totals.total.readings.get(i.checked_sub(1)?..=i))
            .is_some_and(|pair| matches!(pair, [a, b] if equal(a.miles, b.miles)));
        let refreshed = previous.is_none_or(|p| !equal(p, r.miles));
        previous = Some(r.miles);
        if (connected || refreshed)
            && let Some(total) = totals.position(r.at)
        {
            anchors.push((r.at, r.miles, total.estimate));
        }
    }
    anchors
        .iter()
        .zip(anchors.iter().skip(1))
        .map(|(a, b)| {
            let (assisted, total) = (b.1 - a.1, b.2 - a.2);
            Segment {
                from: a.0,
                to: b.0,
                manual: (total - assisted).max(0.0),
                broken: assisted < 0.0 || total < 0.0 || assisted - total > EXCESS,
            }
        })
        .collect()
}

fn observe(trip: &Trip<'_>, segments: &[Segment]) -> Evidence {
    let met: Vec<_> = segments.iter().filter(|s| s.meets(trip.span)).collect();
    // Measure one continuous part. A reset hides the rest of the drive.
    let mut usable = met
        .iter()
        .skip_while(|s| s.broken)
        .take_while(|s| !s.broken);
    let Some(first) = usable.next() else {
        return if met.is_empty() {
            Evidence::Missing
        } else {
            Evidence::Inconsistent
        };
    };
    let last = usable.last().unwrap_or(first);
    let from = first.from.max(trip.span.start);
    let to = last.to.min(trip.span.end);
    let total = trip.miles(from, to);
    if total < NOTABLE {
        return Evidence::Missing;
    }
    let assisted = (total - trip.manual()).max(0.0);
    // Pedal use without assistance around it is ordinary driving.
    let manual = if assisted < NOTABLE {
        Vec::new()
    } else {
        trip.confirmed()
    };
    Evidence::Observed {
        from,
        to,
        assisted_km: assisted * MILE_IN_KM,
        total_km: total * MILE_IN_KM,
        share_percent: assisted / total * 100.0,
        manual,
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
            .filter_map(|(_, r)| {
                Some(Reading {
                    at: r.times.created_at,
                    miles: miles(&r.value)?,
                })
            })
            .collect();
        values.sort_unstable_by_key(|r| r.at);
        values
    };
    let mut totals = Totals {
        total: Counter {
            readings: readings(TOTAL),
            step: NOTABLE,
        },
        odometer: Counter {
            readings: readings(ValueField::Odometer.number()),
            step: 0.15,
        },
    };
    totals.total.readings.retain(|r| r.miles > 0.0);
    let segments = segments(&readings(ASSISTED), &totals);
    let presses = presses(rows);
    // A segment can reach a drive outside the selection. That drive needs
    // its own part of the manual miles.
    let mut trips: Vec<_> = periods(gears)
        .into_iter()
        .filter_map(|p| {
            let span = Span {
                start: p.start,
                end: p.end.or(totals.total.readings.last().map(|r| r.at))?,
            };
            Trip::new(span, &totals, &presses)
        })
        .collect();
    for segment in segments.iter().filter(|s| !s.broken) {
        divide(segment, &mut trips);
    }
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
            let evidence = if meets_loss(period, span.end, &gaps.items) {
                Evidence::Loss
            } else if truncated {
                Evidence::Truncated
            } else {
                trips
                    .iter()
                    .find(|t| t.span == span)
                    .map_or(Evidence::Missing, |t| observe(t, &segments))
            };
            Drive {
                span,
                distance_km: drive_pair(&samples, ValueField::Odometer, span.start, span.end)
                    .change()
                    .filter(|d| !truncated && *d >= 0.0)
                    .map(|d| d * MILE_IN_KM),
                evidence,
            }
        })
        .collect();
    Limited { items, truncated }
}

#[cfg(test)]
mod tests;
