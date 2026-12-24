//! Manual miles inside a drive. Assistance never moves the accelerator
//! signal, and a brake press ends assistance. An accelerator press can
//! also only override the speed, so the counters decide how much of the
//! pedal use was manual driving.

use super::{ACCELERATOR, BRAKE, Manual, NOTABLE, Segment, Span, Stage, Totals};
use crate::battery::{
    SignalRow,
    value::{Extracted, extract},
};
use crate::consumption::MILE_IN_KM;
use jiff::{SignedDuration, Timestamp};

/// An observed pedal press, open until the next released reading.
#[derive(Debug, Clone, Copy)]
pub(super) struct Press {
    from: Timestamp,
    to: Timestamp,
    brake: bool,
}

pub(super) fn presses(rows: &[(i32, SignalRow<'_>)]) -> Vec<Press> {
    // The pedals report every 5 seconds, so an edge is this uncertain.
    let margin = SignedDuration::from_secs(3);
    let mut found = Vec::new();
    for field in [ACCELERATOR, BRAKE] {
        let mut readings: Vec<_> = rows
            .iter()
            .filter(|(id, _)| *id == field)
            .map(|(_, r)| {
                let pressed = r.value.bool_value == Some(true)
                    || matches!(extract(&r.value), Extracted::Usable(n) if n > 0.0);
                (r.times.created_at, pressed)
            })
            .collect();
        readings.sort_unstable_by_key(|r| r.0);
        for (i, &(at, _)) in readings.iter().enumerate().filter(|(_, r)| r.1) {
            let until = readings.get(i + 1).map_or(at, |r| r.0);
            found.push(Press {
                from: at - margin,
                to: until + margin,
                brake: field == BRAKE,
            });
        }
    }
    found.sort_unstable_by_key(|p| p.from);
    found
}

#[derive(Debug)]
struct Stretch {
    stage: Stage,
    from: Timestamp,
    to: Timestamp,
    brake: bool,
    accelerator: bool,
    /// Miles that the counters confirm as manual.
    manual: f64,
}

pub(super) struct Trip<'a> {
    pub(super) span: Span,
    totals: &'a Totals,
    start: f64,
    end: f64,
    stretches: Vec<Stretch>,
    /// Manual miles without a known place in the drive.
    elsewhere: f64,
}

impl<'a> Trip<'a> {
    pub(super) fn new(span: Span, totals: &'a Totals, presses: &[Press]) -> Option<Self> {
        let mut trip = Self {
            span,
            totals,
            start: totals.position(span.start)?.before,
            // The last total of a drive arrives after the shift to Park.
            end: totals.position(span.end)?.after,
            stretches: Vec::new(),
            elsewhere: 0.0,
        };
        trip.stretches = trip.join(presses);
        Some(trip)
    }

    fn join(&self, presses: &[Press]) -> Vec<Stretch> {
        let mut joined: Vec<Stretch> = Vec::new();
        for press in presses {
            let from = press.from.max(self.span.start);
            let to = press.to.min(self.span.end);
            if from >= to {
                continue;
            }
            // A driver in control coasts between presses.
            match joined.last_mut() {
                Some(last) if from.duration_since(last.to) <= SignedDuration::from_secs(30) => {
                    last.to = last.to.max(to);
                    last.brake |= press.brake;
                    last.accelerator |= !press.brake;
                }
                _ => joined.push(Stretch {
                    stage: Stage::Takeover,
                    from,
                    to,
                    brake: press.brake,
                    accelerator: !press.brake,
                    manual: 0.0,
                }),
            }
        }
        for stretch in &mut joined {
            if self.miles(self.span.start, stretch.from) < NOTABLE {
                stretch.stage = Stage::Departure;
            } else if self.miles(stretch.to, self.span.end) < NOTABLE {
                stretch.stage = Stage::Arrival;
            }
        }
        joined
    }

    fn at(&self, at: Timestamp) -> f64 {
        if at <= self.span.start {
            self.start
        } else if at >= self.span.end {
            self.end
        } else {
            self.totals
                .position(at)
                .map_or(self.start, |p| p.estimate.clamp(self.start, self.end))
        }
    }

    pub(super) fn miles(&self, from: Timestamp, to: Timestamp) -> f64 {
        (self.at(to) - self.at(from)).max(0.0)
    }

    pub(super) fn manual(&self) -> f64 {
        self.elsewhere + self.stretches.iter().map(|s| s.manual).sum::<f64>()
    }

    /// The located stretches that are long enough to report.
    pub(super) fn confirmed(&self) -> Vec<Manual> {
        self.stretches
            .iter()
            .filter(|s| {
                s.manual
                    >= if s.stage == Stage::Takeover {
                        NOTABLE
                    } else {
                        0.01
                    }
            })
            .map(|s| Manual {
                stage: s.stage,
                from: s.from,
                to: s.to,
                km: s.manual * MILE_IN_KM,
                brake: s.brake,
                accelerator: s.accelerator,
            })
            .collect()
    }
}

/// Divide the manual miles of one segment between its drives. Nearly every
/// drive starts or ends with manual driving, so those stretches come
/// first. The rest belongs to the pedal use on the way, if there is any.
pub(super) fn divide(segment: &Segment, trips: &mut [Trip<'_>]) {
    let within = |trip: &Trip<'_>, from: Timestamp, to: Timestamp| {
        trip.miles(from.max(segment.from), to.min(segment.to))
    };
    let pedals = |trips: &[Trip<'_>], takeover: bool| -> f64 {
        trips
            .iter()
            .flat_map(|t| t.stretches.iter().map(move |s| (t, s)))
            .filter(|(_, s)| (s.stage == Stage::Takeover) == takeover)
            .map(|(t, s)| within(t, s.from, s.to))
            .sum()
    };
    let (edges, middle) = (pedals(trips, false), pedals(trips, true));
    let distance: f64 = trips
        .iter()
        .map(|t| within(t, t.span.start, t.span.end))
        .sum();
    let rest = (segment.manual - edges).max(0.0);
    let ratio = |part: f64, whole: f64| if whole > 0.0 { part / whole } else { 0.0 };
    let edge = ratio(segment.manual - rest, edges);
    let located = rest >= NOTABLE && middle > 0.0;
    let takeover = if located { ratio(rest, middle) } else { 0.0 };
    let spread = if located { 0.0 } else { ratio(rest, distance) };
    for trip in trips {
        let shares: Vec<_> = trip
            .stretches
            .iter()
            .map(|s| {
                let factor = if s.stage == Stage::Takeover {
                    takeover
                } else {
                    edge
                };
                within(trip, s.from, s.to) * factor
            })
            .collect();
        trip.elsewhere += within(trip, trip.span.start, trip.span.end) * spread;
        for (stretch, share) in trip.stretches.iter_mut().zip(shares) {
            stretch.manual += share;
        }
    }
}
