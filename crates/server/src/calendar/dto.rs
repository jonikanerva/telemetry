//! Wire representation of the local dates, UTC bounds, and observed samples.

use serde::{Deserialize, Serialize};
use telemetry_web_domain::battery::{Gap, Limited, connection, derive_gaps, freshness};
use telemetry_web_domain::calendar as domain;
use utoipa::{IntoParams, ToSchema};

use crate::battery::dto::Gaps;
use crate::battery::map::{self, MapError, instant};
use crate::battery::source::SourceError;
use crate::snapshot::dto::Vehicle;
use crate::wire::Instant;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct CalendarQuery {
    /// Last local date, YYYY-MM-DD, at most today in Europe/Helsinki.
    #[param(format = Date)]
    pub end: String,
    /// Number of calendar days, including the selected end date.
    #[param(inline)]
    pub days: CalendarDays,
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[repr(u8)]
pub enum CalendarDays {
    #[serde(rename = "1")]
    Day = 1,
    #[serde(rename = "7")]
    Week = 7,
    #[serde(rename = "30")]
    Month = 30,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarView {
    /// Observation time of the request, independent of the selected date.
    pub generated_at: Instant,
    /// Inclusive UTC start of the first day.
    pub from: Instant,
    /// Exclusive UTC end of the last day, capped at `generated_at`.
    pub to: Instant,
    /// Every Europe/Helsinki calendar day, oldest first, including empty days.
    pub days: Vec<CalendarDay>,
    /// Current connectivity and freshness at `generated_at`, from the latest
    /// observations of these seven signals.
    pub vehicle: Vehicle,
    pub signals: CalendarSignals,
    /// Entire recorded loss intervals overlapping the selected period.
    /// A truncated list cannot prove uninterrupted coverage.
    pub gaps: Gaps,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarDay {
    /// Europe/Helsinki local date.
    #[schema(format = Date)]
    pub date: String,
    /// Inclusive UTC start.
    pub from: Instant,
    /// Exclusive UTC end.
    pub to: Instant,
    /// True for today, including when observed exactly at local midnight.
    pub partial: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarSignals {
    /// Usable state of charge (Soc).
    pub soc_percent: CalendarSeries,
    pub energy_remaining_kwh: CalendarSeries,
    pub charge_limit_percent: CalendarSeries,
    pub inside_temp_c: CalendarSeries,
    /// Assumed degrees Celsius, as in the battery report.
    pub outside_temp_c: CalendarSeries,
    /// Converted from the vehicle's miles.
    pub odometer_km: CalendarSeries,
    pub locked: CalendarLockSeries,
}

/// `as_of` is the newest row before `to`, even before `from`. `latest` is
/// the newest row before `generated_at` and only describes current status.
/// Missing rows are null. Invalid values keep their times and a null value.
/// History follows `created_at`. A delayed receipt can be later than the period.
#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarSeries {
    /// Newest row before the selected exclusive end. May predate the range.
    #[schema(required = true)]
    pub as_of: Option<CalendarSample>,
    /// Newest row before `generated_at`. For current status only.
    #[schema(required = true)]
    pub latest: Option<CalendarSample>,
    /// Actual rows in [from, to), oldest first. No interpolation or carry-in.
    pub history: Vec<CalendarSample>,
    /// Older rows omitted when more than 20,000 rows fall in this range.
    pub truncated: bool,
}

/// `as_of` is the newest row before `to`, even before `from`. `latest` is
/// the newest row before `generated_at` and only describes current status.
/// Missing rows are null. Invalid values keep their times and a null value.
/// History follows `created_at`. A delayed receipt can be later than the period.
#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarLockSeries {
    /// Newest row before the selected exclusive end. May predate the range.
    #[schema(required = true)]
    pub as_of: Option<CalendarLock>,
    /// Newest row before `generated_at`. For current status only.
    #[schema(required = true)]
    pub latest: Option<CalendarLock>,
    /// Actual rows in [from, to), oldest first. No interpolation or carry-in.
    pub history: Vec<CalendarLock>,
    /// Older rows omitted when more than 20,000 rows fall in this range.
    pub truncated: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarSample {
    pub created_at: Instant,
    pub received_at: Instant,
    #[schema(required = true)]
    pub value: Option<f64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarLock {
    pub created_at: Instant,
    pub received_at: Instant,
    #[schema(required = true)]
    pub value: Option<bool>,
}

fn series(input: &domain::Series<f64>) -> Result<CalendarSeries, MapError> {
    Ok(CalendarSeries {
        as_of: input.as_of.map(number).transpose()?,
        latest: input.latest.map(number).transpose()?,
        history: input
            .history
            .iter()
            .copied()
            .map(number)
            .collect::<Result<_, _>>()?,
        truncated: input.truncated,
    })
}

fn lock_series(input: &domain::Series<bool>) -> Result<CalendarLockSeries, MapError> {
    let lock = |row: domain::Sample<bool>| -> Result<_, MapError> {
        Ok(CalendarLock {
            created_at: instant(row.times.created_at)?,
            received_at: instant(row.times.received_at)?,
            value: row.value,
        })
    };
    Ok(CalendarLockSeries {
        as_of: input.as_of.map(lock).transpose()?,
        latest: input.latest.map(lock).transpose()?,
        history: input
            .history
            .iter()
            .copied()
            .map(lock)
            .collect::<Result<_, _>>()?,
        truncated: input.truncated,
    })
}

fn number(row: domain::Sample<f64>) -> Result<CalendarSample, MapError> {
    Ok(CalendarSample {
        created_at: instant(row.times.created_at)?,
        received_at: instant(row.times.received_at)?,
        value: row.value,
    })
}

pub(super) fn view(rows: &super::Rows) -> Result<CalendarView, SourceError> {
    let gaps = derive_gaps(&rows.events.losses).map_err(SourceError::Contract)?;
    map_view(rows, &gaps).map_err(|_| SourceError::Internal("calendar_mapping"))
}

fn map_view(rows: &super::Rows, gaps: &Limited<Gap>) -> Result<CalendarView, MapError> {
    let period = &rows.period;
    let signals = &rows.signals;
    let connection = connection(rows.connectivity);
    let received = signals.last_received_at();
    Ok(CalendarView {
        generated_at: instant(period.now)?,
        from: instant(period.from)?,
        to: instant(period.to)?,
        days: period
            .days
            .iter()
            .map(|day| {
                Ok(CalendarDay {
                    date: day.date.to_string(),
                    from: instant(day.from)?,
                    to: instant(day.to)?,
                    partial: day.partial,
                })
            })
            .collect::<Result<_, MapError>>()?,
        vehicle: Vehicle {
            connection: map::connection(connection)?,
            last_received_at: received.map(instant).transpose()?,
            freshness: received.map(|at| map::freshness(freshness(period.now, at, connection))),
        },
        signals: CalendarSignals {
            soc_percent: series(&signals.soc_percent)?,
            energy_remaining_kwh: series(&signals.energy_remaining_kwh)?,
            charge_limit_percent: series(&signals.charge_limit_percent)?,
            inside_temp_c: series(&signals.inside_temp_c)?,
            outside_temp_c: series(&signals.outside_temp_c)?,
            odometer_km: series(&signals.odometer_km)?,
            locked: lock_series(&signals.locked)?,
        },
        gaps: map::gaps(gaps)?,
    })
}
