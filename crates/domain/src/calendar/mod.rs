//! Calendar days and observed samples for the dashboard. Rolling reports
//! keep their fixed elapsed hours in `battery::Window`.

pub mod activity;
mod summary;
pub use summary::{Summary, summary};

use jiff::{Timestamp, ToSpan, civil::Date, tz::TimeZone};

use crate::battery::value::{Extracted, extract};
use crate::battery::{Field, RawValue, RowTimes, SignalRow};
use crate::consumption::MILE_IN_KM;
use crate::snapshot::SnapshotField;

/// A local date and its half-open interval of observed time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    pub date: Date,
    pub from: Timestamp,
    pub to: Timestamp,
    /// Today ends at the observation time, including at local midnight.
    pub partial: bool,
}

/// The selected calendar days, oldest first, and the independent time of
/// the current vehicle status. Both the range and each day use [from, to).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Period {
    pub from: Timestamp,
    pub to: Timestamp,
    pub days: Vec<Day>,
    pub now: Timestamp,
}

impl Period {
    /// Includes `end`. The server supplies the Europe/Helsinki rules.
    /// Returns None for an unsupported length, a future date, or dates
    /// outside the four-digit years supported on the wire.
    #[must_use]
    pub fn ending_on(end: Date, count: u8, now: Timestamp, zone: &TimeZone) -> Option<Self> {
        let today = now.to_zoned_datetime(zone.clone()).date();
        if end > today || !matches!(count, 1 | 7 | 30) {
            return None;
        }
        let mut date = end.checked_sub(i64::from(count - 1).days()).ok()?;
        if date.year() < 1 {
            return None;
        }
        let midnight = |day: Date| {
            day.to_zoned_datetime(zone.clone())
                .ok()
                .map(|z| z.timestamp())
        };
        let from = midnight(date)?;
        let mut to = from;
        let mut days = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let start = to;
            let tomorrow = date.tomorrow().ok()?;
            let partial = date == today;
            to = if partial { now } else { midnight(tomorrow)? };
            days.push(Day {
                date,
                from: start,
                to,
                partial,
            });
            date = tomorrow;
        }
        Some(Self {
            from,
            to,
            days,
            now,
        })
    }
}

/// Each field has its own budget. A frequent field cannot crowd out a
/// sparse one. This covers the planning month of
/// `docs/telemetry-usage-estimate.md` (about 18,400 energy rows).
pub const MAX_HISTORY: usize = 20_000;

const SOC: i32 = Field::Soc.number();
const ENERGY: i32 = Field::EnergyRemaining.number();
const LIMIT: i32 = SnapshotField::ChargeLimitSoc.number();
const INSIDE: i32 = SnapshotField::InsideTemp.number();
const OUTSIDE: i32 = Field::OutsideTemp.number();
const ODOMETER: i32 = SnapshotField::Odometer.number();
const LOCKED: i32 = SnapshotField::Locked.number();

/// The only vehicle signals read by the calendar.
pub const FIELDS: [i32; 7] = [SOC, ENERGY, LIMIT, INSIDE, OUTSIDE, ODOMETER, LOCKED];

/// An observed row. An invalid marker or unusable value has a time and
/// no value, so it cannot make an older value appear current.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample<T> {
    pub times: RowTimes,
    pub value: Option<T>,
}

/// The historical cut and the current cut both follow the vehicle clock.
/// A delayed receipt does not move an observation to another day.
#[derive(Debug, Default, PartialEq)]
pub struct Series<T> {
    pub as_of: Option<Sample<T>>,
    pub latest: Option<Sample<T>>,
    pub history: Vec<Sample<T>>,
    pub truncated: bool,
}

fn series<T: Copy>(
    period: &Period,
    rows: &[(i32, SignalRow<'_>)],
    field: i32,
    value: impl Fn(&RawValue<'_>) -> Option<T>,
) -> Series<T> {
    let mut history: Vec<_> = rows
        .iter()
        .filter(|(id, row)| *id == field && row.times.created_at < period.now)
        .map(|(_, row)| Sample {
            times: row.times,
            value: value(&row.value),
        })
        .collect();
    history.sort_unstable_by_key(|row| row.times.created_at);
    let latest = history.last().copied();
    history.retain(|row| row.times.created_at < period.to);
    let as_of = history.last().copied();
    history.retain(|row| row.times.created_at >= period.from);
    let omitted = history.len().saturating_sub(MAX_HISTORY);
    history.drain(..omitted);
    Series {
        latest,
        as_of,
        history,
        truncated: omitted > 0,
    }
}

fn number(raw: &RawValue<'_>) -> Option<f64> {
    match extract(raw) {
        Extracted::Usable(n) => Some(n),
        Extracted::Excluded(_) => None,
    }
}

/// Calendar series in display units.
#[derive(Debug, Default, PartialEq)]
pub struct Signals {
    pub activity: activity::Evidence,
    pub soc_percent: Series<f64>,
    pub energy_remaining_kwh: Series<f64>,
    pub charge_limit_percent: Series<f64>,
    pub inside_temp_c: Series<f64>,
    pub outside_temp_c: Series<f64>,
    pub odometer_km: Series<f64>,
    pub locked: Series<bool>,
}

impl Signals {
    /// Selects the newest row at each cut and retains the newest history
    /// per field, in chronological order. No carry-in appears in history.
    #[must_use]
    pub fn from_rows(period: &Period, rows: &[(i32, SignalRow<'_>)]) -> Self {
        Self {
            activity: activity::Evidence::from_rows(period, rows),
            soc_percent: series(period, rows, SOC, number),
            energy_remaining_kwh: series(period, rows, ENERGY, number),
            charge_limit_percent: series(period, rows, LIMIT, number),
            inside_temp_c: series(period, rows, INSIDE, number),
            outside_temp_c: series(period, rows, OUTSIDE, number),
            odometer_km: series(period, rows, ODOMETER, |raw| {
                number(raw)
                    .map(|mi| mi * MILE_IN_KM)
                    .filter(|km| km.is_finite())
            }),
            locked: series(period, rows, LOCKED, |raw| match raw.value_type {
                6 => raw.bool_value,
                _ => None,
            }),
        }
    }

    /// The newest receipt among the latest rows, as in the vehicle snapshot.
    #[must_use]
    pub fn last_received_at(&self) -> Option<Timestamp> {
        [
            self.soc_percent.latest,
            self.energy_remaining_kwh.latest,
            self.charge_limit_percent.latest,
            self.inside_temp_c.latest,
            self.outside_temp_c.latest,
            self.odometer_km.latest,
        ]
        .into_iter()
        .flatten()
        .map(|s| s.times.received_at)
        .chain(self.locked.latest.map(|s| s.times.received_at))
        .max()
    }
}

#[cfg(test)]
mod tests;
