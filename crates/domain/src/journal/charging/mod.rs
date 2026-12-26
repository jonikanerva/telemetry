//! Charge history shares the journal's event identity, observation cut,
//! boundary readings, and calendar portions. Only active intervals supply
//! power and counter samples. A cable connection can span many sessions.
mod comparison;
pub use comparison::{Aligned, Comparison, Shared, compare};
#[cfg(test)]
mod tests;

use super::{Entry, Kind, Readings, Timeline, readings};
use crate::battery::{
    Field, Gap, Limited, Sample, SignalRow,
    value::{Extracted, extract},
};
use crate::calendar::{MAX_HISTORY, Period};
use crate::charge::{ChargeInput, ChargeState, SessionEnd};
use crate::consumption::{Before, Gear, GearInput, Samples, ValueField, lookback_start, sample};
use crate::snapshot::SnapshotField;
use jiff::{SignedDuration, Timestamp};

const SOC: i32 = Field::Soc.number();
const ENERGY: i32 = Field::EnergyRemaining.number();
const AC: i32 = SnapshotField::ACChargingPower.number();
const DC: i32 = SnapshotField::DCChargingPower.number();
pub const HOME: i32 = SnapshotField::LocatedAtHome.number();
const WORK: i32 = SnapshotField::LocatedAtWork.number();
const FAVORITE: i32 = SnapshotField::LocatedAtFavorite.number();
// vehicle_data.proto. DCChargingEnergyIn (34) is measured at the
// battery even on AC, so it cannot establish either DC use or grid input.
const GRID: i32 = 36;
const HOT: i32 = 29;
const COLD: i32 = 31;
pub const FIELDS: [i32; 10] = [SOC, ENERGY, AC, DC, GRID, HOME, WORK, FAVORITE, HOT, COLD];

// The vehicle sends the grid counter about once a minute, and the charge
// state on its own clock. A counter reading this close to an edge of
// active charging belongs to that edge.
const METER_REACH: SignedDuration = SignedDuration::from_mins(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Ac,
    Dc,
    Mixed,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Home,
    Work,
    Favorite,
    Away,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridInterval {
    pub from: Timestamp,
    pub to: Timestamp,
    pub kwh: f64,
}

#[derive(Debug, Default)]
pub struct Grid {
    pub intervals: Vec<GridInterval>,
    /// Active time without a usable counter pair. Pauses are excluded.
    pub unmeasured: Vec<(Timestamp, Timestamp)>,
    pub decreased: bool,
    /// Each active interval has a measured baseline and final reading.
    pub complete: bool,
    pub efficiency: Option<Efficiency>,
}

/// Only this part of the counter trace has matching battery readings.
#[derive(Debug, Clone, Copy)]
pub struct Efficiency {
    pub from: Timestamp,
    pub to: Timestamp,
    pub percent: f64,
}

impl Grid {
    #[must_use]
    pub fn efficiency_percent(&self) -> Option<f64> {
        self.efficiency.map(|e| e.percent)
    }

    #[must_use]
    pub fn subtotal(&self) -> Option<f64> {
        self.intervals.iter().map(|s| s.kwh).reduce(|a, b| a + b)
    }
}

/// A point starts a new line unless its predecessor is known to be
/// contiguous. AC power stays in source units. DC power is in kW.
#[derive(Debug, Clone, Copy)]
pub struct Point {
    pub at: Timestamp,
    pub value: f64,
    pub join: bool,
}

#[derive(Debug)]
pub struct Detail {
    pub event: Entry,
    pub energy: Readings,
    pub mode: Mode,
    pub place: Place,
    pub grid: Grid,
    pub soc: Vec<Point>,
    pub ac: Vec<Point>,
    pub dc: Vec<Point>,
    pub module_min: Option<Sample>,
    pub module_max: Option<Sample>,
    pub pauses: usize,
}

impl Detail {
    #[must_use]
    pub fn peak(&self) -> Option<f64> {
        let series = match self.mode {
            Mode::Ac => &self.ac,
            Mode::Dc => &self.dc,
            Mode::Mixed | Mode::Unknown => return None,
        };
        series.iter().map(|p| p.value).reduce(f64::max)
    }
}

#[derive(Debug, Default)]
pub struct History {
    pub sessions: Vec<Detail>,
    pub truncated: bool,
}

impl Timeline {
    #[must_use]
    pub fn charges(
        gears: &GearInput,
        states: &ChargeInput,
        period: &Period,
        until: Timestamp,
    ) -> Self {
        let mut timeline = Self::new(gears, states, period.from, period.to, until);
        timeline.activities.retain(|a| a.kind == Kind::Charge);
        timeline
    }

    /// The journal's sample window, and the last counter reading that can
    /// arrive after the state has changed.
    #[must_use]
    pub fn charge_window(&self) -> Option<(Timestamp, Timestamp)> {
        let (from, end) = self.sample_window()?;
        Some((from, end.checked_add(METER_REACH).unwrap_or(end)))
    }

    /// The caller reads at most `MAX_HISTORY` + 1 rows per field.
    #[must_use]
    pub fn charging(
        &self,
        period: &Period,
        states: &ChargeInput,
        gears: &GearInput,
        prior_home: Option<Timestamp>,
        rows: &[(i32, SignalRow<'_>)],
        gaps: &Limited<Gap>,
    ) -> History {
        let mut history = History {
            truncated: self.truncated || gaps.truncated,
            ..History::default()
        };
        let Some((from, end)) = self.charge_window() else {
            return history;
        };
        let mut values = Vec::new();
        let mut signals = Vec::new();
        for field in FIELDS {
            let field_rows: Vec<_> = rows
                .iter()
                .filter(|(id, row)| {
                    *id == field
                        && (from..=end).contains(&row.times.created_at)
                        && row.times.created_at < period.now
                })
                .collect();
            // The last kept sample of a cut field could look like a
            // session endpoint. Omit that field instead.
            if field_rows.len() > MAX_HISTORY {
                history.truncated = true;
                continue;
            }
            for (_, row) in field_rows {
                let at = row.times.created_at;
                if let Some(f) = ValueField::from_number(field)
                    && let Some(s) = sample(f, at, &row.value)
                {
                    values.push(s);
                }
                signals.push((field, *row));
            }
        }
        signals.sort_unstable_by_key(|(_, r)| r.times.created_at);
        let samples = Samples::new(&values);
        let days: Vec<_> = period.days.iter().map(|d| (d.from, d.to)).collect();
        for &activity in &self.activities {
            let Some(event) = super::entry(
                activity,
                &samples,
                &gaps.items,
                &days,
                self.observed_to,
                None,
            ) else {
                continue;
            };
            let energy = readings(
                &samples,
                ValueField::EnergyRemaining,
                activity,
                activity.start,
                activity.finish(),
                lookback_start(activity.start),
            );
            let end = activity.extent(self.observed_to);
            let start = signals.partition_point(|(_, r)| r.times.created_at < activity.start);
            let stop = signals.partition_point(|(_, r)| r.times.created_at <= end);
            let active = intervals(states, activity.start, end);
            let evidence = Evidence {
                rows: &signals[start..stop],
                signals: &signals,
                states,
                active,
                gaps,
                truncated: history.truncated,
            };
            let mut detail = evidence.detail(event, energy);
            if detail.mode == Mode::Ac
                && detail.place == Place::Unknown
                && !history.truncated
                && evidence.allows_prior_home()
                && parked_at_home(&signals[..start], prior_home, gears, gaps, activity.start)
            {
                detail.place = Place::Home;
            }
            history.sessions.push(detail);
        }
        history
    }
}

/// The last home flag in the journal context before the measurement
/// window. A cut read may have missed a subsequent departure.
#[must_use]
pub fn prior_home(
    rows: &[(i32, SignalRow<'_>)],
    from: Timestamp,
    until: Timestamp,
) -> Option<Timestamp> {
    let flags = rows
        .iter()
        .filter(|(field, row)| *field == HOME && (from..until).contains(&row.times.created_at));
    if flags.clone().count() > MAX_HISTORY {
        return None;
    }
    let (_, last) = flags.max_by_key(|(_, row)| row.times.created_at)?;
    confirmed_home(last)
}

fn confirmed_home(row: &SignalRow<'_>) -> Option<Timestamp> {
    (row.value.value_type == 6 && row.value.bool_value == Some(true))
        .then_some(row.times.created_at)
}

// A wake-up often reports home before the charger starts. Use only the
// latest flag on this stay. A repeated P does not start another stay.
fn parked_at_home(
    before: &[(i32, SignalRow<'_>)],
    prior_home: Option<Timestamp>,
    gears: &GearInput,
    gaps: &Limited<Gap>,
    start: Timestamp,
) -> bool {
    let latest = before.iter().rev().find(|(id, _)| *id == HOME);
    let Some(at) = latest.map_or(prior_home, |(_, row)| confirmed_home(row)) else {
        return false;
    };
    if gaps.items.iter().any(|g| g.from <= start && g.to >= at) {
        return false;
    }
    let prior = gears.readings.partition_point(|(t, _)| *t <= at);
    let parked = gears.readings[..prior].last().map_or(
        matches!(gears.before, Before::Nothing | Before::Reading(Gear::Park)),
        |(_, gear)| *gear == Gear::Park,
    );
    parked
        && !gears.readings[prior..]
            .iter()
            .take_while(|(t, _)| *t <= start)
            .any(|(_, gear)| *gear == Gear::Moving)
}

fn intervals(
    states: &ChargeInput,
    start: Timestamp,
    end: Timestamp,
) -> Vec<(Timestamp, Timestamp)> {
    let mut active = Vec::new();
    let mut open = None;
    let first = states.readings.partition_point(|(at, _)| *at < start);
    for &(at, state) in states.readings[first..]
        .iter()
        .take_while(|(at, _)| *at <= end)
    {
        if state == ChargeState::Charging {
            open.get_or_insert(at);
        } else if let Some(from) = open.take() {
            active.push((from, at));
        }
    }
    if let Some(from) = open {
        active.push((from, end));
    }
    active
}

struct Evidence<'a> {
    rows: &'a [(i32, SignalRow<'a>)],
    /// All rows of the read. Only the grid counter looks past the session.
    signals: &'a [(i32, SignalRow<'a>)],
    states: &'a ChargeInput,
    active: Vec<(Timestamp, Timestamp)>,
    gaps: &'a Limited<Gap>,
    truncated: bool,
}

impl Evidence<'_> {
    fn detail(&self, event: Entry, energy: Readings) -> Detail {
        let mut ac = self.trace(AC);
        let mut dc = self.trace(DC);
        let mode = match (
            ac.iter().any(|p| p.value > 0.0),
            dc.iter().any(|p| p.value > 0.0),
        ) {
            (true, false) => Mode::Ac,
            (false, true) => Mode::Dc,
            (true, true) => Mode::Mixed,
            _ => Mode::Unknown,
        };
        if mode == Mode::Ac {
            dc.clear();
        }
        if mode == Mode::Dc {
            ac.clear();
        }
        let grid = if mode == Mode::Ac && !self.truncated {
            self.grid(&event)
        } else {
            Grid::default()
        };
        let first = |field| {
            self.trace(field).first().map(|p| Sample {
                at: p.at,
                value: p.value,
            })
        };
        Detail {
            event,
            energy,
            mode,
            place: self.place(),
            grid,
            ac,
            dc,
            soc: self.trace(SOC),
            module_min: first(COLD),
            module_max: first(HOT),
            pauses: self.active.len().saturating_sub(1),
        }
    }

    // Unknown can mean disagreement. A positive observation at another
    // place still rules out reusing a home flag from before the charge.
    fn allows_prior_home(&self) -> bool {
        !self.rows.iter().any(|(id, row)| {
            *id == HOME
                || (matches!(*id, WORK | FAVORITE)
                    && row.value.value_type == 6
                    && row.value.bool_value == Some(true))
        })
    }

    // Explicit session evidence takes precedence over earlier observations.
    fn place(&self) -> Place {
        let flag = |field| {
            let mut values = self
                .rows
                .iter()
                .filter(|(id, _)| *id == field)
                .map(|(_, r)| {
                    (r.value.value_type == 6)
                        .then_some(r.value.bool_value)
                        .flatten()
                });
            let first = values.next()?;
            values.all(|v| v == first).then_some(first).flatten()
        };
        match (flag(HOME), flag(WORK), flag(FAVORITE)) {
            (Some(true), _, _) => Place::Home,
            (_, Some(true), _) => Place::Work,
            (_, _, Some(true)) => Place::Favorite,
            (Some(false), _, _) => Place::Away,
            _ => Place::Unknown,
        }
    }

    fn trace(&self, field: i32) -> Vec<Point> {
        self.active
            .iter()
            .flat_map(|&(from, to)| self.points(self.rows, field, from, to))
            .collect()
    }

    /// The usable readings from `from` to `to`, both included.
    fn points(
        &self,
        rows: &[(i32, SignalRow<'_>)],
        field: i32,
        from: Timestamp,
        to: Timestamp,
    ) -> Vec<Point> {
        let mut points = Vec::new();
        let mut previous = None;
        let first = rows.partition_point(|(_, r)| r.times.created_at < from);
        for (_, row) in rows[first..]
            .iter()
            .take_while(|(_, r)| r.times.created_at <= to)
            .filter(|(id, _)| *id == field)
        {
            let at = row.times.created_at;
            let Extracted::Usable(value) = extract(&row.value) else {
                previous = None;
                continue;
            };
            if (field == SOC && !(0.0..=100.0).contains(&value)) || (field == GRID && value < 0.0) {
                previous = None;
                continue;
            }
            let join = previous.is_some_and(|last| {
                !self.gaps.truncated
                    && !self.gaps.items.iter().any(|g| g.from <= at && g.to >= last)
                    && (field == GRID || at.duration_since(last) <= SignedDuration::from_secs(120))
            });
            points.push(Point { at, value, join });
            previous = Some(at);
        }
        points
    }

    /// The counter over one active interval. The adjacent reading on
    /// either side supplies an edge that has no reading of its own.
    /// The delta belongs to the charge because the counter stands still
    /// outside it.
    fn meter(&self, from: Timestamp, to: Timestamp, ended: bool) -> Vec<Point> {
        let states = &self.states.readings;
        // Never look into the charging before or after this one.
        let before = states.partition_point(|(at, _)| *at < from);
        let floor = states[..before]
            .iter()
            .rposition(|(_, state)| *state == ChargeState::Charging)
            .map_or(Timestamp::MIN, |i| states[i + 1].0)
            .max(from.checked_sub(METER_REACH).unwrap_or(from));
        let after = states.partition_point(|(at, _)| *at <= to);
        let ceiling = if ended {
            states[after..]
                .iter()
                .find(|(_, state)| *state == ChargeState::Charging)
                .map_or(Timestamp::MAX, |(at, _)| *at)
                .min(to.checked_add(METER_REACH).unwrap_or(to))
        } else {
            to
        };
        let points = self.points(self.signals, GRID, floor, ceiling);
        let first = points.partition_point(|p| p.at < from);
        let last = points.partition_point(|p| p.at <= to);
        // The adjacent pair across an edge, without a loss or a reset.
        let across = |i: usize| {
            let a = points.get(i.checked_sub(1)?)?;
            let b = points.get(i)?;
            (b.join && b.value >= a.value).then_some((a.value, b.value))
        };

        let mut line = points[first..last].to_vec();
        if line.first().is_none_or(|p| p.at != from)
            && let Some((value, _)) = across(first)
        {
            line.insert(
                0,
                Point {
                    at: from,
                    value,
                    join: false,
                },
            );
        }
        if line.last().is_none_or(|p| p.at != to)
            && let Some((_, value)) = across(last)
        {
            line.push(Point {
                at: to,
                value,
                join: true,
            });
        }
        line
    }

    fn grid(&self, event: &Entry) -> Grid {
        let ended = matches!(event.end, SessionEnd::Ended(_));
        let mut grid = Grid {
            complete: ended && !event.data_loss && !self.active.is_empty(),
            ..Grid::default()
        };
        for (i, &(from, to)) in self.active.iter().enumerate() {
            let line = self.meter(from, to, ended || i + 1 < self.active.len());
            let mut covered_to = from;
            if ended && !event.data_loss && self.active.len() == 1 {
                grid.efficiency = self.efficiency(&line);
            }
            for pair in line.windows(2) {
                let [a, b] = pair else { continue };
                if !b.join || b.value < a.value {
                    grid.decreased |= b.join;
                    continue;
                }
                if covered_to < a.at {
                    grid.unmeasured.push((covered_to, a.at));
                }
                covered_to = b.at;
                grid.intervals.push(GridInterval {
                    from: a.at,
                    to: b.at,
                    kwh: b.value - a.value,
                });
            }
            if covered_to < to {
                grid.unmeasured.push((covered_to, to));
            }
            grid.complete &= from < to;
        }
        grid.complete &= grid.unmeasured.is_empty();
        grid
    }

    /// A counter delta clipped to a charge boundary can only extend the
    /// efficiency measurement if the battery also covers that boundary.
    fn efficiency(&self, meter: &[Point]) -> Option<Efficiency> {
        if meter
            .windows(2)
            .any(|p| !p[1].join || p[1].value < p[0].value)
        {
            return None;
        }
        let battery = self.trace(ENERGY);
        let matched = |point: &Point| {
            battery_at(&battery, point.at).map(|value| (point.at, point.value, value))
        };
        let (from, start, a) = meter.iter().find_map(matched)?;
        let (to, end, b) = meter.iter().rev().find_map(matched)?;
        let kwh = end - start;
        let gain = b - a;
        (kwh > 0.0 && (0.0..=kwh).contains(&gain)).then(|| Efficiency {
            from,
            to,
            percent: gain / kwh * 100.0,
        })
    }
}

fn battery_at(series: &[Point], at: Timestamp) -> Option<f64> {
    let index = series.partition_point(|p| p.at < at);
    let b = series.get(index)?;
    if b.at == at {
        return Some(b.value);
    }
    let a = series.get(index.checked_sub(1)?)?;
    if !b.join {
        return None;
    }
    let share = at.duration_since(a.at).as_secs_f64() / b.at.duration_since(a.at).as_secs_f64();
    Some(a.value + share * (b.value - a.value))
}
