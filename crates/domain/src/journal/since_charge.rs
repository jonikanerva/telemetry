//! Reconcile the observed battery change after the latest charge. The
//! timeline and samples are both cut at the selected exclusive end,
//! before deriving events. No later reading can close an activity.

use super::{Activity, Kind, Readings, Timeline, observed, readings};
use crate::battery::{Gap, Limited, Sample};
use crate::charge::{Session, SessionEnd};
use crate::consumption::{
    MILE_IN_KM, MIN_DISTANCE_KM, Period, Samples, ValueField, lookback_start, meets_loss,
};
use jiff::Timestamp;

#[derive(Debug, Default)]
pub struct Report {
    pub charge: Option<Session>,
    pub charge_loss: bool,
    pub charge_kwh: Option<f64>,
    pub readings: Readings,
    pub reading_count: usize,
    pub drives: Vec<Component>,
    pub parking: Vec<Component>,
    pub unassigned: Vec<Component>,
    pub truncated: bool,
}

/// An event and its independent energy observations. Keep the measurements
/// of excluded drives visible, even when they cannot support an estimate.
#[derive(Debug)]
pub struct Component {
    pub start: Timestamp,
    pub end: Option<Timestamp>,
    pub energy: Readings,
    pub distance_km: Option<f64>,
    pub included: bool,
    pub data_loss: bool,
}

impl Report {
    /// Consumption uses the opposite sign, over the same covered distance.
    #[must_use]
    pub fn wh_per_km(&self) -> Option<f64> {
        Some(-total(&self.drives)? * 1000.0 / self.covered_km()?)
    }

    #[must_use]
    pub fn covered_km(&self) -> Option<f64> {
        self.drives
            .iter()
            .filter(|d| d.included)
            .filter_map(|d| d.distance_km)
            .reduce(|a, b| a + b)
    }
}

/// A missing contribution differs from a measured change of zero.
#[must_use]
pub fn total(items: &[Component]) -> Option<f64> {
    items
        .iter()
        .filter(|item| item.included)
        .filter_map(|item| item.energy.change())
        .reduce(|a, b| a + b)
}

impl Timeline {
    /// The newest session takes precedence even if its end is missing.
    #[must_use]
    pub fn last_charge(&self) -> Option<Session> {
        let charge = self
            .activities
            .iter()
            .rev()
            .find(|a| a.kind == Kind::Charge)?;
        Some(Session {
            start: charge.start,
            end: charge.end,
        })
    }

    /// The actual end is the lower bound. If a drive proves charging
    /// stopped, only the time from that drive onward is certain.
    #[must_use]
    pub fn since_charge(&self, samples: &Samples, gaps: &Limited<Gap>) -> Report {
        let mut result = Report {
            charge: self.last_charge(),
            truncated: self.truncated || gaps.truncated,
            ..Report::default()
        };
        let Some(session) = result.charge else {
            return result;
        };
        let charge = crate::charge::summary(session, samples, self.observed_to, &gaps.items);
        result.charge_loss = charge.data_loss;
        if self
            .value_cut
            .is_none_or(|cut| cut < lookback_start(session.start))
        {
            result.charge_kwh = charge.energy_added_kwh;
        }
        let from = match session.end {
            SessionEnd::Ended(at) | SessionEnd::Unknown(at) => at,
            SessionEnd::InProgress => return result,
        };
        let points = samples.between(ValueField::EnergyRemaining, from, self.observed_to);
        let mut observations = points
            .iter()
            .map(observed)
            .filter(|s| s.at < self.observed_to);
        result.readings = Readings {
            start: observations.next(),
            end: observations.next_back(),
        };
        result.reading_count = points.partition_point(|(at, _)| *at < self.observed_to);

        // A parked pair ends no later than the next drive's start
        // reading (the newest value at or before departure). Adjacent
        // events may share a reading but never an interval. Keep the
        // complement as explicit spans, including the open tail.
        let mut cursor = result.readings.start;
        for &activity in self
            .activities
            .iter()
            .filter(|a| a.start >= from && a.kind != Kind::Charge)
        {
            let item = component(activity, samples, from, self, &gaps.items);
            if activity.kind == Kind::Parked && (item.data_loss || gaps.truncated) {
                continue;
            }
            if item.included
                && let (Some(first), Some(last)) = (item.energy.start, item.energy.end)
            {
                result.remainder(cursor, Some(first), &gaps.items);
                cursor = Some(last);
            }
            if activity.kind == Kind::Drive {
                result.drives.push(item);
            } else {
                result.parking.push(item);
            }
        }
        result.remainder(cursor, result.readings.end, &gaps.items);
        result
    }
}

impl Report {
    fn remainder(&mut self, start: Option<Sample>, end: Option<Sample>, gaps: &[Gap]) {
        if let (Some(a), Some(b)) = (start, end)
            && a.at < b.at
        {
            self.unassigned.push(Component {
                start: a.at,
                end: Some(b.at),
                energy: Readings { start, end },
                distance_km: None,
                included: true,
                data_loss: meets_loss(
                    Period {
                        start: a.at,
                        end: Some(b.at),
                    },
                    b.at,
                    gaps,
                ),
            });
        }
    }
}

fn component(
    activity: Activity,
    samples: &Samples,
    from: Timestamp,
    timeline: &Timeline,
    gaps: &[Gap],
) -> Component {
    let end = activity.finish();
    let pair = |field| {
        if timeline
            .value_cut
            .is_some_and(|cut| lookback_start(activity.start) <= cut)
        {
            return Readings::default();
        }
        // Bound the lookback before choosing the start. If the newest
        // energy reading predates the charge end, a drive can still use
        // two of its own observations. Odometer rules stay unchanged.
        let earliest = lookback_start(activity.start);
        let lower = if field == ValueField::EnergyRemaining {
            earliest.max(from)
        } else {
            earliest
        };
        readings(samples, field, activity, activity.start, end, lower)
    };
    let energy = pair(ValueField::EnergyRemaining);
    let distance_km = if activity.kind == Kind::Drive {
        pair(ValueField::Odometer)
            .change()
            .map(|mi| mi * MILE_IN_KM)
    } else {
        None
    };
    let included = energy.change().is_some()
        && (activity.kind == Kind::Parked || distance_km.is_some_and(|km| km >= MIN_DISTANCE_KM));
    let start = energy
        .start
        .map_or(activity.start, |s| s.at.min(activity.start));
    Component {
        start: activity.start,
        end,
        energy,
        distance_km,
        included,
        data_loss: meets_loss(Period { start, end }, timeline.observed_to, gaps),
    }
}

#[cfg(test)]
mod tests;
