//! The calendar and journal share one set of event boundaries. A row is
//! identified by kind and start, even when it overlaps more than one day.
//! The caller supplies Helsinki day boundaries as instants, including
//! the actual end of a partial day. No fixed 24-hour arithmetic here.

pub mod charging;
pub mod comparison;
pub mod parking;
pub mod since_charge;

use jiff::Timestamp;

use crate::battery::{Gap, Sample};
use crate::charge::{ChargeInput, SessionEnd, sessions};
use crate::consumption::{
    GearInput, MILE_IN_KM, Period, Samples, ValueField, lookback_start, meets_loss, periods,
};

/// An activity in the owner's history.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Drive,
    Charge,
    Parked,
}

/// Start and end are observations, with their original vehicle timestamps.
/// A single observation cannot demonstrate a change of zero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Readings {
    pub start: Option<Sample>,
    pub end: Option<Sample>,
}

impl Readings {
    /// Signed change, in the field's own unit.
    #[must_use]
    pub fn change(self) -> Option<f64> {
        self.start.zip(self.end).map(|(a, b)| b.value - a.value)
    }
}

/// Measurements for a whole event or its intersection with a calendar day.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measurements {
    pub soc: Readings,
    pub temperature: Readings,
    /// End minus start. A positive change means the battery gained energy.
    pub energy_change_kwh: Option<f64>,
    pub distance_km: Option<f64>,
}

/// The part of an event on one day. The bounds describe the visible
/// interval, even if an endpoint value is missing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Portion {
    pub from: Timestamp,
    pub to: Timestamp,
    pub values: Measurements,
}

/// A single chronological entry, with all of its visible day portions.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub kind: Kind,
    pub start: Timestamp,
    pub end: SessionEnd,
    pub data_loss: bool,
    pub values: Measurements,
    pub portions: Vec<Portion>,
    pub drive_context: Option<comparison::Context>,
}

#[derive(Clone, Copy, Debug)]
struct Activity {
    kind: Kind,
    start: Timestamp,
    end: SessionEnd,
}

impl Activity {
    fn finish(self) -> Option<Timestamp> {
        match self.end {
            SessionEnd::Ended(at) => Some(at),
            SessionEnd::Unknown(_) | SessionEnd::InProgress => None,
        }
    }

    fn extent(self, until: Timestamp) -> Timestamp {
        match self.end {
            SessionEnd::Ended(at) | SessionEnd::Unknown(at) => at,
            SessionEnd::InProgress => until,
        }
    }
}

fn activities(gears: &GearInput, charges: &ChargeInput) -> Vec<Activity> {
    let drives = periods(gears);
    let starts: Vec<_> = drives.iter().map(|d| d.start).collect();
    let cut = gears
        .readings
        .first()
        .filter(|_| gears.truncated)
        .map(|r| r.0);
    let mut list: Vec<_> = sessions(charges, &starts, cut)
        .into_iter()
        .map(|s| Activity {
            kind: Kind::Charge,
            start: s.start,
            end: s.end,
        })
        .chain(drives.into_iter().map(|p| Activity {
            kind: Kind::Drive,
            start: p.start,
            end: p.end.map_or(SessionEnd::InProgress, SessionEnd::Ended),
        }))
        .collect();
    list.sort_by_key(|activity| activity.start);
    list
}

fn observed(pair: &(Timestamp, f64)) -> Sample {
    Sample {
        at: pair.0,
        value: pair.1,
    }
}

fn readings(
    samples: &Samples,
    field: ValueField,
    activity: Activity,
    from: Timestamp,
    to: Option<Timestamp>,
    earliest: Timestamp,
) -> Readings {
    // At midnight the same recent sample closes one portion and opens
    // the next. If it is absent we cannot apportion the whole change.
    let before = samples
        .between(field, earliest, from)
        .last()
        .filter(|(at, _)| from == activity.start || *at > activity.start)
        .map(observed);
    let Some(to) = to else {
        return Readings {
            start: before,
            end: None,
        };
    };
    let inside = samples.between(field, from, to);
    let start = if from == activity.start
        && (activity.kind == Kind::Parked || field == ValueField::OutsideTemp)
    {
        inside.first().map(observed)
    } else if activity.kind == Kind::Drive
        && from == activity.start
        && matches!(field, ValueField::Odometer | ValueField::EnergyRemaining)
    {
        before.or_else(|| inside.first().map(observed))
    } else {
        before
    };
    let end = inside.last().map(observed).filter(|s| {
        s.at > from
            && start.is_none_or(|a| s.at > a.at)
            && (activity.finish() == Some(to) || s.at >= lookback_start(to))
    });
    Readings { start, end }
}

/// Apply the same boundary rules as a complete drive in the journal.
pub(crate) fn drive_pair(
    samples: &Samples,
    field: ValueField,
    start: Timestamp,
    end: Timestamp,
) -> Readings {
    let activity = Activity {
        kind: Kind::Drive,
        start,
        end: SessionEnd::Ended(end),
    };
    readings(
        samples,
        field,
        activity,
        start,
        Some(end),
        lookback_start(start),
    )
}

fn measurements(
    samples: &Samples,
    activity: Activity,
    from: Timestamp,
    to: Option<Timestamp>,
) -> Measurements {
    let pair = |field| readings(samples, field, activity, from, to, lookback_start(from));
    let distance_km = if activity.kind == Kind::Drive {
        pair(ValueField::Odometer)
            .change()
            .map(|mi| mi * MILE_IN_KM)
    } else {
        None
    };
    Measurements {
        soc: pair(ValueField::Soc),
        temperature: pair(ValueField::OutsideTemp),
        energy_change_kwh: pair(ValueField::EnergyRemaining).change(),
        distance_km,
    }
}

/// State changes give the sample window before any values need to be read.
/// The extra context only resolves events crossing a calendar boundary.
#[derive(Debug)]
pub struct Timeline {
    activities: Vec<Activity>,
    /// Observation cut of the state read, not the selected date boundary.
    observed_to: Timestamp,
    value_cut: Option<Timestamp>,
    pub truncated: bool,
}

impl Timeline {
    /// Select overlapping events exactly once. An unknown end cannot
    /// start a parked period. There is no inferred leading or trailing stay.
    #[must_use]
    pub fn new(
        gears: &GearInput,
        charges: &ChargeInput,
        from: Timestamp,
        to: Timestamp,
        observed_to: Timestamp,
    ) -> Self {
        let mut selected = Vec::new();
        let mut previous_end = None;
        for activity in activities(gears, charges) {
            if let Some(start) = previous_end
                && start < activity.start
                && start < to
                && activity.start > from
                && charges.cut_at().is_none_or(|cut| start > cut)
            {
                selected.push(Activity {
                    kind: Kind::Parked,
                    start,
                    end: SessionEnd::Ended(activity.start),
                });
            }
            if activity.start >= to {
                break;
            }
            previous_end = activity.finish();
            if activity.extent(observed_to) > from {
                selected.push(activity);
            }
        }
        Self {
            activities: selected,
            observed_to,
            value_cut: None,
            truncated: gears.truncated || charges.truncated,
        }
    }

    /// The bounded value read retains the newest rows. A change that
    /// might depend on a missing predecessor must remain unknown.
    pub fn limit_values(&mut self, cut: Timestamp) {
        self.value_cut = Some(cut);
        self.truncated = true;
    }

    /// Inclusive value window for the selected activities, including
    /// the pre-start reading used by the drive and charge rules.
    #[must_use]
    pub fn sample_window(&self) -> Option<(Timestamp, Timestamp)> {
        let start = self.activities.first()?.start;
        let end = self
            .activities
            .iter()
            .map(|activity| activity.extent(self.observed_to))
            .max()?;
        Some((lookback_start(start), end))
    }

    /// Calendar days are adjacent half-open intervals. Never report
    /// parking across a recorded gap, or invent an endpoint at a cut.
    #[must_use]
    pub fn entries(
        &self,
        samples: &Samples,
        gaps: &[Gap],
        days: &[(Timestamp, Timestamp)],
    ) -> Vec<Entry> {
        self.activities
            .iter()
            .filter_map(|activity| {
                let item = entry(
                    *activity,
                    samples,
                    gaps,
                    days,
                    self.observed_to,
                    self.value_cut,
                )?;
                (item.kind != Kind::Parked || !item.data_loss).then_some(item)
            })
            .collect()
    }
}

fn entry(
    activity: Activity,
    samples: &Samples,
    gaps: &[Gap],
    days: &[(Timestamp, Timestamp)],
    until: Timestamp,
    cut: Option<Timestamp>,
) -> Option<Entry> {
    let measured = |from, to| {
        if cut.is_some_and(|at| lookback_start(from) <= at) {
            Measurements::default()
        } else {
            measurements(samples, activity, from, to)
        }
    };
    let end = activity.extent(until);
    let mut portions = Vec::new();
    for &(day_start, day_end) in days {
        let from = day_start.max(activity.start);
        let to = day_end.min(end);
        if from >= to {
            continue;
        }
        let measured_end = (to < end || activity.finish().is_some()).then_some(to);
        portions.push(Portion {
            from,
            to,
            values: measured(from, measured_end),
        });
    }
    if portions.is_empty() {
        return None;
    }
    let period = Period {
        start: activity.start,
        end: Some(end),
    };
    let values = measured(activity.start, activity.finish());
    let drive_context = (activity.kind == Kind::Drive && activity.finish().is_some())
        .then(|| comparison::Context::new(samples, activity.start, end, values));
    Some(Entry {
        kind: activity.kind,
        start: activity.start,
        end: activity.end,
        data_loss: meets_loss(period, until, gaps),
        values,
        drive_context,
        portions,
    })
}

#[cfg(test)]
mod tests;
