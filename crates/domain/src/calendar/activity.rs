//! Session-only evidence for the dashboard. No absolute positions, private
//! place names or addresses are needed to distinguish home from work.
use super::{Day, MAX_HISTORY, Period, Series};
use crate::{
    battery::{Gap, SignalRow},
    charge::SessionEnd,
    consumption::{MIN_DISTANCE_KM, lookback_start},
    journal::{Entry, Kind},
    snapshot::SnapshotField,
};
use jiff::{SignedDuration, Timestamp};

const HOME: i32 = SnapshotField::LocatedAtHome.number();
const WORK: i32 = SnapshotField::LocatedAtWork.number();
const FAVOURITE: i32 = SnapshotField::LocatedAtFavorite.number();
const SENTRY: i32 = SnapshotField::SentryMode.number();
const HVAC: i32 = SnapshotField::HvacPower.number();
const PRECONDITION: i32 = SnapshotField::PreconditioningEnabled.number();
const HEATER: i32 = 55;
const FRONT: i32 = 187;
const DEFROST: i32 = 188;
const REAR: i32 = 255;

const BATTERY_LEVEL: i32 = SnapshotField::BatteryLevel.number();
pub const EXTRA_FIELDS: [i32; 11] = [
    HOME,
    WORK,
    FAVOURITE,
    SENTRY,
    HVAC,
    PRECONDITION,
    HEATER,
    FRONT,
    DEFROST,
    REAR,
    BATTERY_LEVEL,
];

/// How far from parking a location flag can be.
const NEAR: SignedDuration = SignedDuration::from_mins(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Home,
    Work,
    Favorite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Flag {
    at: Timestamp,
    field: i32,
    active: bool,
}

/// A reading and a boundary with a recorded loss between them do not
/// describe the same place.
fn connected(flag: &Flag, at: Timestamp, gaps: &[Gap]) -> bool {
    !gaps
        .iter()
        .any(|g| g.from <= at.max(flag.at) && g.to >= at.min(flag.at))
}

/// Home and work can also be favourites. Home and work together conflict.
fn named(at: impl Fn(i32) -> bool) -> Option<Place> {
    match (at(HOME), at(WORK), at(FAVOURITE)) {
        (true, true, _) => None,
        (true, ..) => Some(Place::Home),
        (_, true, _) => Some(Place::Work),
        (.., true) => Some(Place::Favorite),
        _ => None,
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Evidence {
    flags: Vec<Flag>,
    pub prior: bool,
    pub truncated: bool,
    previous_energy: Option<(Timestamp, f64)>,
    pub usable_kwh: Option<f64>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Moments {
    pub heater: Option<Timestamp>,
    pub hvac: Option<Timestamp>,
    pub precondition: Option<Timestamp>,
    pub sentry: Option<Timestamp>,
    pub defrost: Option<Timestamp>,
}

/// Fit energy to display level, allowing for an offset below displayed zero.
/// Only simultaneous observations qualify. Exclude the extremes, a narrow
/// spread and a poor fit instead of assuming nominal pack capacity.
fn measured_capacity(period: &Period, rows: &[(i32, SignalRow<'_>)]) -> Option<f64> {
    let levels = super::series(period, rows, BATTERY_LEVEL, super::number);
    if levels.history.is_empty() || levels.truncated {
        return None;
    }
    let energy = super::series(period, rows, super::ENERGY, super::number);
    if energy.truncated {
        return None;
    }
    fit_capacity(levels.history.iter().filter_map(|s| {
        let level = s.value?;
        let i = energy
            .history
            .binary_search_by_key(&s.times.created_at, |e| e.times.created_at)
            .ok()?;
        Some((level, energy.history[i].value?))
    }))
}

fn fit_capacity(pairs: impl Iterator<Item = (f64, f64)>) -> Option<f64> {
    let (mut count, mut x, mut y, mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut lo, mut hi) = (100_f64, 0_f64);
    for (soc, kwh) in pairs.filter(|(s, e)| (10.0..=95.0).contains(s) && e.is_finite() && *e >= 0.0)
    {
        count += 1.0;
        lo = lo.min(soc);
        hi = hi.max(soc);
        let dx = soc - x;
        let dy = kwh - y;
        x += dx / count;
        y += dy / count;
        xx += dx * (soc - x);
        yy += dy * (kwh - y);
        xy += dx * (kwh - y);
    }
    if count < 10.0 || hi - lo < 20.0 || xx <= 0.0 || yy <= 0.0 || xy * xy < 0.98 * xx * yy {
        return None;
    }
    let capacity = 100.0 * xy / xx;
    (1.0..=200.0).contains(&capacity).then_some(capacity)
}

/// The historical journal leaves the trailing interval open. Only today's
/// complete observation cut can establish a current stay. A past gap in
/// another stay must not hide a currently observed charging session.
pub fn add_present_stay(items: &mut Vec<Entry>, period: &Period, gaps: &[Gap]) {
    let Some(last) = items.last() else { return };
    let SessionEnd::Ended(at) = last.end else {
        return;
    };
    if period.to != period.now
        || at >= period.now
        || last.kind == Kind::Parked
        || gaps.iter().any(|g| g.to >= at)
    {
        return;
    }
    items.push(Entry {
        kind: Kind::Parked,
        start: at,
        end: SessionEnd::InProgress,
        data_loss: false,
        values: crate::journal::Measurements::default(),
        portions: Vec::new(),
        drive_context: None,
    });
}

impl Evidence {
    #[must_use]
    pub fn from_rows(period: &Period, rows: &[(i32, SignalRow<'_>)]) -> Self {
        let mut flags = Vec::new();
        let mut truncated = false;
        for field in EXTRA_FIELDS.into_iter().filter(|f| *f != BATTERY_LEVEL) {
            let since = period.from - SignedDuration::from_hours(1);
            let observations = rows
                .iter()
                .filter(|(f, r)| *f == field && (since..period.to).contains(&r.times.created_at));
            let mut count = 0;
            for (_, r) in observations {
                count += 1;
                if count > MAX_HISTORY {
                    truncated = true;
                    break;
                }
                let raw = &r.value;
                let active = match (field, raw.value_type, raw.int_value) {
                    (HVAC, 38, Some(2..=4))
                    | (DEFROST, 36, Some(2..=4))
                    | (SENTRY, 13, Some(3..=6)) => true,
                    (_, 6, _) => raw.bool_value == Some(true),
                    _ => false,
                };
                flags.push(Flag {
                    field,
                    at: r.times.created_at,
                    active,
                });
            }
        }
        flags.sort_unstable_by_key(|f| f.at);
        let earlier = rows
            .iter()
            .filter(|(_, r)| r.times.created_at < period.from);
        let prior = earlier
            .clone()
            .any(|(field, _)| super::FIELDS.contains(field));
        let previous_energy = earlier
            .filter(|(f, _)| *f == super::ENERGY)
            .max_by_key(|(_, r)| r.times.created_at)
            .and_then(|(_, r)| super::number(&r.value).map(|v| (r.times.created_at, v)));
        Self {
            flags,
            prior,
            truncated,
            previous_energy,
            usable_kwh: measured_capacity(period, rows),
        }
    }

    /// Where a drive started. The vehicle reports a flag only when it
    /// changes, often before it parks. The latest reading since the approach
    /// of the preceding drive stays valid until this departure. Without a
    /// preceding drive, only a reading close to the departure counts.
    #[must_use]
    pub fn drive_origin(
        &self,
        start: Timestamp,
        arriving: Option<(Timestamp, Timestamp)>,
        gaps: &[Gap],
        period: &Period,
    ) -> Option<Place> {
        if self.truncated || !(period.from..period.to).contains(&start) {
            return None;
        }
        let from = arriving.map_or(start - NEAR, |(from, parked)| from.max(parked - NEAR));
        let known = self.between(from.max(period.from), start);
        named(|field| {
            known
                .iter()
                .rfind(|f| f.field == field)
                .is_some_and(|f| f.active && connected(f, start, gaps))
        })
    }

    /// Where a drive ended. The first reading after parking decides. Without
    /// one, the last reading of the approach does: an exit clears the flag.
    #[must_use]
    pub fn drive_destination(
        &self,
        (start, end): (Timestamp, Timestamp),
        next: Option<Timestamp>,
        gaps: &[Gap],
        period: &Period,
    ) -> Option<Place> {
        // The journal can resolve a drive past the page cut, but the
        // location changes and losses only cover the page itself.
        if self.truncated || !(period.from..period.to).contains(&end) {
            return None;
        }
        let approach = self.between(period.from.max(start).max(end - NEAR), end);
        let parked = self.between(end, next.map_or(end + NEAR, |t| t.min(end + NEAR)));
        let usable = |f: &&Flag| connected(f, end, gaps);
        named(|field| {
            parked
                .iter()
                .find(|f| f.field == field)
                .filter(usable)
                .or_else(|| approach.iter().rfind(|f| f.field == field).filter(usable))
                .is_some_and(|f| f.active)
        })
    }

    /// The place at one end of a stay, from a close reading inside it. The
    /// outer edge is the other end of the stay, when it is known.
    #[must_use]
    pub fn stay_place(
        &self,
        at: Timestamp,
        departure: bool,
        gaps: &[Gap],
        edge: Option<Timestamp>,
    ) -> Option<Place> {
        let near = if departure {
            self.between(edge.map_or(at - NEAR, |t| t.max(at - NEAR)), at)
        } else {
            self.between(at, edge.map_or(at + NEAR, |t| t.min(at + NEAR)))
        };
        named(|field| {
            let mut events = near.iter().filter(|f| f.field == field);
            let closest = if departure {
                events.next_back()
            } else {
                events.next()
            };
            closest.is_some_and(|f| f.active && connected(f, at, gaps))
        })
    }

    fn between(&self, from: Timestamp, to: Timestamp) -> &[Flag] {
        let first = self.flags.partition_point(|f| f.at < from);
        let last = self.flags.partition_point(|f| f.at <= to);
        self.flags.get(first..last).unwrap_or_default()
    }

    #[must_use]
    pub fn moments(&self, from: Timestamp, to: Timestamp) -> Moments {
        let mut result = Moments::default();
        let first = self.flags.partition_point(|f| f.at < from);
        for f in self.flags[first..]
            .iter()
            .take_while(|f| f.at < to)
            .filter(|f| f.active)
        {
            match f.field {
                HEATER => result.heater.get_or_insert(f.at),
                HVAC => result.hvac.get_or_insert(f.at),
                PRECONDITION => result.precondition.get_or_insert(f.at),
                SENTRY => result.sentry.get_or_insert(f.at),
                FRONT | DEFROST | REAR => result.defrost.get_or_insert(f.at),
                _ => continue,
            };
        }
        result
    }
}

#[derive(Debug, Default, Clone)]
pub struct Energy {
    /// Measured sums only. No contributions is distinct from a measured zero.
    pub contributions: Vec<Contribution>,
    pub incomplete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assignment {
    Driving(Timestamp),
    Parked(Timestamp),
    Unassigned,
}

#[derive(Debug, Clone, Copy)]
pub struct Contribution {
    pub from: Timestamp,
    pub assignment: Assignment,
    pub kwh: f64,
}

impl Energy {
    // At most one pair crosses into a day. Keep it separate so a short
    // selection can drop it without losing later use from the same stay.
    fn add(&mut self, midnight: Timestamp, from: Timestamp, assignment: Assignment, kwh: f64) {
        if let Some(last) = self.contributions.last_mut()
            && last.assignment == assignment
            && last.from >= midnight
        {
            last.kwh += kwh;
        } else {
            self.contributions.push(Contribution {
                from,
                assignment,
                kwh,
            });
        }
    }
}

fn assign(event: Option<&Entry>, from: Timestamp) -> Assignment {
    let Some(event) = event.filter(|e| !e.data_loss) else {
        return Assignment::Unassigned;
    };
    match event.kind {
        Kind::Drive
            if matches!(event.end, SessionEnd::Ended(_))
                && from >= lookback_start(event.start)
                && event.values.energy_change_kwh.is_some()
                && event
                    .values
                    .distance_km
                    .is_some_and(|km| km >= MIN_DISTANCE_KM) =>
        {
            Assignment::Driving(event.start)
        }
        Kind::Parked if from >= event.start => Assignment::Parked(event.start),
        _ => Assignment::Unassigned,
    }
}

/// Allocate a consecutive reading pair exactly once, to the day of its
/// closing observation. A partial interval spanning a boundary remains
/// unassigned. Charging input is never deducted from consumption.
#[must_use]
pub fn energy(
    days: &[Day],
    journal: &[Entry],
    readings: &Series<f64>,
    evidence: &Evidence,
    gaps: &[Gap],
) -> Vec<Energy> {
    let mut previous = evidence.previous_energy;
    let charges: Vec<_> = journal.iter().filter(|e| e.kind == Kind::Charge).collect();
    let mut totals = vec![Energy::default(); days.len()];
    for row in &readings.history {
        let at = row.times.created_at;
        let index = days.partition_point(|day| day.to <= at);
        let Some(day) = totals.get_mut(index) else {
            continue;
        };
        let Some(value) = row.value else {
            previous = None;
            day.incomplete = true;
            continue;
        };
        let Some((from, old)) = previous.replace((at, value)) else {
            continue;
        };
        if gaps.iter().any(|g| g.from <= at && g.to >= from) {
            day.incomplete = true;
            continue;
        }
        let delta = old - value;
        if !delta.is_finite() {
            day.incomplete = true;
            continue;
        }
        let idx = journal.partition_point(|item| item.start < at);
        let before = idx.checked_sub(1).and_then(|n| journal.get(n));
        let event = before.filter(|x| match x.end {
            SessionEnd::Ended(end) | SessionEnd::Unknown(end) => at <= end,
            SessionEnd::InProgress => true,
        });
        // Energy readings on either side of an unobserved charging
        // boundary mix grid input with battery use. Never turn that gain
        // into negative driving or parked consumption.
        if let Some(charge) = charges
            .partition_point(|c| c.start < at)
            .checked_sub(1)
            .map(|i| charges[i])
        {
            let end = match charge.end {
                SessionEnd::Ended(t) | SessionEnd::Unknown(t) => Some(t),
                SessionEnd::InProgress => None,
            };
            if end.is_none_or(|t| t > from) {
                if from < charge.start
                    || end.is_some_and(|t| t < at)
                    || matches!(charge.end, SessionEnd::Unknown(_))
                {
                    day.incomplete = true;
                }
                continue;
            }
        }
        day.add(days[index].from, from, assign(event, from), delta);
    }
    totals
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        battery::{
            RowTimes,
            gaps::{CountUnit, GapCount, GapKind},
        },
        calendar::Sample,
        journal::Measurements,
    };

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn sample(t: Timestamp, v: Option<f64>) -> Sample<f64> {
        Sample {
            times: RowTimes {
                created_at: t,
                received_at: t,
            },
            value: v,
        }
    }
    fn gap(t: Timestamp) -> Gap {
        Gap {
            kind: GapKind::QueueFull,
            from: t,
            to: t,
            count: GapCount {
                value: 1,
                of: CountUnit::Records,
            },
        }
    }
    fn today() -> Period {
        let from = at("2026-11-26T22:00:00Z");
        let to = at("2026-11-27T12:00:00Z");
        Period {
            from,
            to,
            now: to,
            days: vec![Day {
                date: "2026-11-27".parse().unwrap(),
                from,
                to,
                partial: true,
            }],
        }
    }
    fn event(kind: Kind, start: Timestamp, end: Timestamp) -> Entry {
        Entry {
            kind,
            start,
            end: SessionEnd::Ended(end),
            data_loss: false,
            values: Measurements {
                energy_change_kwh: Some(-2.0),
                distance_km: Some(10.0),
                ..Measurements::default()
            },
            portions: vec![],
            drive_context: None,
        }
    }

    #[test]
    fn effective_energy_span_requires_coverage_and_a_stable_relationship() {
        let level = (0..12).map(|i| 20.0 + f64::from(i) * 4.0);
        let fitted = fit_capacity(level.clone().map(|s| (s, 4.0 + 0.74 * s))).unwrap();
        assert!((fitted - 74.0).abs() < 0.0001);
        assert!(fit_capacity(level.clone().take(9).map(|s| (s, s))).is_none());
        assert!(fit_capacity(level.clone().map(|s| (s / 4.0 + 25.0, s))).is_none());
        assert!(fit_capacity(level.clone().map(|s| (s, 100.0 - s))).is_none());
        assert!(fit_capacity(level.map(|s| (s, s % 13.0))).is_none());
    }

    #[test]
    fn places_and_preparation_require_positive_evidence_on_the_correct_side() {
        let t = today().from;
        let plus = |n| t + SignedDuration::from_mins(n);
        let evidence = Evidence {
            flags: vec![
                Flag {
                    at: t,
                    field: HOME,
                    active: true,
                },
                Flag {
                    at: plus(2),
                    field: HOME,
                    active: false,
                },
                Flag {
                    at: plus(6),
                    field: PRECONDITION,
                    active: true,
                },
                Flag {
                    at: plus(7),
                    field: HVAC,
                    active: true,
                },
                Flag {
                    at: plus(30),
                    field: WORK,
                    active: true,
                },
            ],
            ..Evidence::default()
        };
        assert_eq!(
            evidence.stay_place(plus(1), true, &[], None),
            Some(Place::Home)
        );
        assert_eq!(evidence.stay_place(plus(4), true, &[], None), None);
        assert_eq!(
            evidence.stay_place(plus(28), false, &[], None),
            Some(Place::Work)
        );
        assert!(
            evidence
                .stay_place(plus(28), false, &[gap(plus(29))], None)
                .is_none()
        );
        assert!(evidence.stay_place(plus(51), true, &[], None).is_none());
        assert_eq!(
            evidence.moments(plus(6), plus(7)),
            Moments {
                precondition: Some(plus(6)),
                ..Moments::default()
            }
        );
    }

    fn seconds(n: i64) -> Timestamp {
        at("2026-11-27T08:00:00Z") + SignedDuration::from_secs(n)
    }

    fn reported(flags: &[(i64, i32, bool)]) -> Evidence {
        Evidence {
            flags: flags
                .iter()
                .map(|&(t, field, active)| Flag {
                    at: seconds(t),
                    field,
                    active,
                })
                .collect(),
            ..Evidence::default()
        }
    }

    // 08:00-08:30, a stop of one minute, then 08:31-08:55.
    const FIRST: (i64, i64) = (0, 1800);
    const SECOND: (i64, i64) = (1860, 3300);

    fn origin(evidence: &Evidence, gaps: &[Gap]) -> Option<Place> {
        let arriving = (seconds(FIRST.0), seconds(FIRST.1));
        evidence.drive_origin(seconds(SECOND.0), Some(arriving), gaps, &today())
    }

    fn destination(evidence: &Evidence, drive: (i64, i64), gaps: &[Gap]) -> Option<Place> {
        let next = (drive == FIRST).then(|| seconds(SECOND.0));
        evidence.drive_destination((seconds(drive.0), seconds(drive.1)), next, gaps, &today())
    }

    #[test]
    fn a_flag_from_the_approach_names_a_short_stop_and_the_return_home() {
        let evidence = reported(&[
            (600, FAVOURITE, true),
            (690, FAVOURITE, false),
            (1680, FAVOURITE, true),
            (1980, FAVOURITE, false),
            (2700, FAVOURITE, true),
            (2760, FAVOURITE, false),
            (3210, HOME, true),
        ]);
        assert_eq!(destination(&evidence, FIRST, &[]), Some(Place::Favorite));
        assert_eq!(origin(&evidence, &[]), Some(Place::Favorite));
        assert_eq!(destination(&evidence, SECOND, &[]), Some(Place::Home));
        // Nothing repeats overnight. The car has not moved.
        let arriving = (seconds(SECOND.0), seconds(SECOND.1));
        let morning = seconds(50_000);
        let overnight = Period {
            to: seconds(50_001),
            now: seconds(50_001),
            ..today()
        };
        assert_eq!(
            evidence.drive_origin(morning, Some(arriving), &[], &overnight),
            Some(Place::Home)
        );
        assert_eq!(evidence.drive_origin(morning, None, &[], &overnight), None);
    }

    #[test]
    fn a_page_ending_mid_drive_cannot_confirm_an_approach_beyond_its_cut() {
        let midnight = at("2026-11-30T22:00:00Z");
        let minute = |n| midnight + SignedDuration::from_mins(n);
        let drive = (minute(-15), minute(5));
        let previous = Period {
            from: minute(-1440),
            to: midnight,
            now: minute(30),
            days: vec![],
        };
        let next = Period {
            from: midnight,
            to: minute(30),
            ..previous.clone()
        };
        let full = Period {
            to: next.to,
            ..previous.clone()
        };
        let flag = |at, active| {
            (
                FAVOURITE,
                SignalRow {
                    times: RowTimes {
                        created_at: at,
                        received_at: at,
                    },
                    value: crate::battery::RawValue {
                        value_type: 6,
                        bool_value: Some(active),
                        int_value: None,
                        float_value: None,
                        text_value: None,
                    },
                },
            )
        };
        let on = flag(minute(-2), true);
        let exit = flag(minute(1), false);
        let lost = gap(minute(1));
        // Both pages know the whole drive, but neither can confirm the
        // location across midnight. The later one has a pre-page sample.
        for (rows, gaps) in [(&[on, exit][..], &[][..]), (&[on][..], &[lost][..])] {
            for period in [&previous, &next, &full] {
                let evidence = Evidence::from_rows(period, rows);
                let visible: Vec<_> = gaps
                    .iter()
                    .filter(|g| g.from < period.to)
                    .copied()
                    .collect();
                assert_eq!(
                    evidence.drive_destination(drive, None, &visible, period),
                    None
                );
            }
        }
        let clear = Evidence::from_rows(&full, &[on]);
        assert_eq!(
            clear.drive_destination(drive, None, &[], &full),
            Some(Place::Favorite)
        );
        assert_eq!(
            clear.drive_destination((drive.0, midnight), None, &[], &previous),
            None
        );
    }

    #[test]
    fn an_exit_or_a_negative_reading_on_the_stay_rejects_the_approach() {
        let passed = reported(&[(1500, FAVOURITE, true), (1560, FAVOURITE, false)]);
        assert_eq!(destination(&passed, FIRST, &[]), None);
        assert_eq!(origin(&passed, &[]), None);
        let corrected = reported(&[(1680, FAVOURITE, true), (1815, FAVOURITE, false)]);
        assert_eq!(destination(&corrected, FIRST, &[]), None);
        assert_eq!(origin(&corrected, &[]), None);
        let both = reported(&[(1680, HOME, true), (1690, WORK, true)]);
        assert_eq!(destination(&both, FIRST, &[]), None);
        assert_eq!(origin(&both, &[]), None);
    }

    #[test]
    fn a_place_never_crosses_a_gap_or_comes_from_another_drive() {
        let evidence = reported(&[(1680, FAVOURITE, true)]);
        assert_eq!(destination(&evidence, FIRST, &[gap(seconds(1740))]), None);
        assert_eq!(origin(&evidence, &[gap(seconds(1740))]), None);
        // A loss during the stop leaves the arrival known.
        let lost = [gap(seconds(1830))];
        assert_eq!(destination(&evidence, FIRST, &lost), Some(Place::Favorite));
        assert_eq!(origin(&evidence, &lost), None);
        // The next drive has no reading of its own.
        assert_eq!(destination(&evidence, SECOND, &[]), None);
        // The next drive reports the place after a departure.
        let later = reported(&[(1870, FAVOURITE, true)]);
        assert_eq!(destination(&later, FIRST, &[]), None);
        assert_eq!(origin(&later, &[]), None);
        // The reading is too far from parking.
        let distant = reported(&[(500, FAVOURITE, true)]);
        assert_eq!(destination(&distant, FIRST, &[]), None);
        assert_eq!(origin(&distant, &[]), None);
    }

    #[test]
    fn a_complete_arrival_can_open_a_live_tail_but_a_gap_or_historical_cut_cannot() {
        let mut period = today();
        let end = period.from + SignedDuration::from_hours(1);
        let mut items = vec![event(Kind::Drive, period.from, end)];
        add_present_stay(
            &mut items,
            &period,
            &[gap(end + SignedDuration::from_secs(30))],
        );
        assert_eq!(items.len(), 1);
        period.now += SignedDuration::from_hours(24);
        add_present_stay(&mut items, &period, &[]);
        assert_eq!(items.len(), 1);
        period.now = period.to;
        add_present_stay(&mut items, &period, &[gap(period.from)]);
        assert_eq!(items[1].kind, Kind::Parked);
        assert_eq!(items[1].end, SessionEnd::InProgress);
        assert!(items[1].values.energy_change_kwh.is_none());
    }

    #[test]
    fn a_missing_charge_boundary_cannot_be_subtracted_from_idle_use() {
        let period = today();
        let at = |n| period.from + SignedDuration::from_mins(n);
        let items = [
            event(Kind::Charge, at(10), at(60)),
            event(Kind::Parked, at(60), at(120)),
        ];
        let report = Series {
            history: vec![
                sample(at(9), Some(36.0)),
                sample(at(61), Some(45.0)),
                sample(at(66), Some(44.0)),
            ],
            ..Series::default()
        };
        let result = energy(&period.days, &items, &report, &Evidence::default(), &[]);
        assert!(result[0].incomplete);
        let parts = &result[0].contributions;
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].assignment, Assignment::Parked(at(60)));
        assert!((parts[0].kwh - 1.0).abs() < 0.0001);
    }

    #[test]
    fn every_pair_is_counted_once_except_active_charging_and_broken_measurements() {
        let period = today();
        let at = |n| period.from + SignedDuration::from_mins(n);
        let journal = [
            event(Kind::Drive, at(0), at(10)),
            event(Kind::Parked, at(10), at(30)),
            event(Kind::Charge, at(30), at(60)),
            event(Kind::Parked, at(60), at(90)),
        ];
        let report = Series {
            history: vec![
                sample(at(0), Some(40.0)),
                sample(at(10), Some(38.0)),
                sample(at(30), Some(37.0)),
                sample(at(60), Some(42.0)),
                sample(at(80), Some(41.5)),
                sample(at(90), Some(40.5)),
                sample(at(100), Some(40.0)),
                sample(at(110), None),
                sample(at(120), Some(33.0)),
            ],
            ..Series::default()
        };
        let evidence = Evidence {
            previous_energy: Some((at(-500), 42.0)),
            ..Evidence::default()
        };
        let result = energy(&period.days, &journal, &report, &evidence, &[gap(at(83))]);
        let d = &result[0];
        assert!(d.incomplete);
        let amounts = &d.contributions;
        assert_eq!(amounts.len(), 5);
        for (index, (start, assignment, used)) in [
            (-500, Assignment::Unassigned, 2.0),
            (0, Assignment::Driving(at(0)), 2.0),
            (10, Assignment::Parked(at(10)), 1.0),
            (60, Assignment::Parked(at(60)), 0.5),
            (90, Assignment::Unassigned, 0.5),
        ]
        .into_iter()
        .enumerate()
        {
            let row = &amounts[index];
            assert_eq!(row.from, at(start));
            assert_eq!(row.assignment, assignment);
            assert!((row.kwh - used).abs() < 0.0001);
        }
    }
    #[test]
    fn one_stay_can_contribute_after_midnight_without_importing_the_previous_day() {
        let period = today();
        let at = |n| period.from + SignedDuration::from_mins(n);
        let mut totals = Energy::default();
        let stay = Assignment::Parked(at(-70));
        for (t, n) in [(-45, 2.0), (1, 0.0), (4, 0.25), (6, -0.25)] {
            totals.add(period.from, at(t), stay, n);
        }
        assert_eq!(totals.contributions.len(), 2);
        assert!(totals.contributions[1].kwh.abs() < 0.0001);
        assert_eq!(totals.contributions[1].from, at(1));
    }
}
