//! Wire representation of the local dates, UTC bounds, and observed samples.

use serde::{Deserialize, Serialize};
use telemetry_web_domain::battery::{Gap, Limited, connection, derive_gaps, freshness};
use telemetry_web_domain::calendar as domain;
use telemetry_web_domain::{charge::SessionEnd, journal};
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
    /// Each overlapping activity counts once across the selection.
    pub totals: CalendarTotals,
    /// Current connectivity and freshness at `generated_at`, from the latest
    /// observations of these seven signals.
    pub vehicle: Vehicle,
    pub signals: CalendarSignals,
    /// Entire recorded loss intervals overlapping the selected period.
    /// A truncated list cannot prove uninterrupted coverage.
    pub gaps: Gaps,
    /// Distinct activities overlapping the selection, oldest first.
    pub journal: CalendarJournal,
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
    /// Only the measured portions inside this day.
    pub totals: CalendarTotals,
}

/// Totals use observations in the stated bounds, never current status.
/// Missing measurements are null. A single usable Soc reading is first only.
#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarTotals {
    #[schema(required = true)]
    pub first_soc_percent: Option<f64>,
    #[schema(required = true)]
    pub last_soc_percent: Option<f64>,
    /// Difference between two distinct readings, independent of drive estimates.
    #[schema(required = true)]
    pub odometer_change_km: Option<f64>,
    pub drives: u32,
    /// Elapsed time in the selected portions, including ongoing drives.
    /// Null when no drive was observed.
    #[schema(required = true)]
    pub driving_seconds: Option<u32>,
    /// Drives with energy and at least one measured kilometre.
    pub eligible_drives: u32,
    /// Sum over eligible drives only, the denominator of Wh/km.
    #[schema(required = true)]
    pub drive_km: Option<f64>,
    /// Net energy used by those same drives. A gain is negative.
    #[schema(required = true)]
    pub drive_kwh: Option<f64>,
    #[schema(required = true)]
    pub wh_per_km: Option<f64>,
    pub charges: u32,
    pub measured_charges: u32,
    /// Signed battery change over measured charges, not grid energy.
    #[schema(required = true)]
    pub charge_kwh: Option<f64>,
}

fn totals(
    rows: &super::Rows,
    from: jiff::Timestamp,
    to: jiff::Timestamp,
) -> Result<CalendarTotals, MapError> {
    let t = domain::summary(&rows.signals, &rows.journal.items, from, to);
    if [
        t.odometer_change_km,
        t.drive_km,
        t.drive_kwh,
        t.wh_per_km,
        t.charge_kwh,
    ]
    .into_iter()
    .flatten()
    .any(|v| !v.is_finite())
    {
        return Err(MapError);
    }
    Ok(CalendarTotals {
        first_soc_percent: t.first_soc_percent,
        last_soc_percent: t.last_soc_percent,
        odometer_change_km: t.odometer_change_km,
        drives: t.drives,
        driving_seconds: (t.drives > 0)
            .then(|| u32::try_from(t.driving.as_secs()).map_err(|_| MapError))
            .transpose()?,
        eligible_drives: t.eligible_drives,
        drive_km: t.drive_km,
        drive_kwh: t.drive_kwh,
        wh_per_km: t.wh_per_km,
        charges: t.charges,
        measured_charges: t.measured_charges,
        charge_kwh: t.charge_kwh,
    })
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
        totals: totals(rows, period.from, period.to)?,
        days: period
            .days
            .iter()
            .map(|day| {
                Ok(CalendarDay {
                    date: day.date.to_string(),
                    from: instant(day.from)?,
                    to: instant(day.to)?,
                    partial: day.partial,
                    totals: totals(rows, day.from, day.to)?,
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
        journal: CalendarJournal {
            items: rows
                .journal
                .items
                .iter()
                .map(event)
                .collect::<Result<_, _>>()?,
            truncated: rows.journal.truncated,
        },
    })
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarJournal {
    pub items: Vec<CalendarEvent>,
    /// A cut of the state, value, or loss inputs limits coverage.
    pub truncated: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CalendarKind {
    Drive,
    Charge,
    Parked,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CalendarEnd {
    Ended,
    InProgress,
    EndUnknown,
}

/// The kind and start identify an event across selected dates.
/// Whole-event bounds and measurements can extend outside the selection.
#[derive(Debug, Serialize, ToSchema)]
pub struct CalendarEvent {
    pub kind: CalendarKind,
    pub start: Instant,
    #[schema(required = true)]
    pub end: Option<Instant>,
    pub state: CalendarEnd,
    pub data_loss: bool,
    pub values: EventValues,
    /// Only the part intersecting each selected date, oldest first.
    pub portions: Vec<EventPortion>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EventPortion {
    pub from: Instant,
    /// End of the visible span. For an unknown end this is only an upper bound.
    pub to: Instant,
    pub values: EventValues,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EventValues {
    #[schema(required = true)]
    pub soc_start_percent: Option<EventReading>,
    #[schema(required = true)]
    pub soc_end_percent: Option<EventReading>,
    /// Outside temperature, assumed degrees Celsius.
    #[schema(required = true)]
    pub temperature_start_c: Option<EventReading>,
    #[schema(required = true)]
    pub temperature_end_c: Option<EventReading>,
    /// Signed end minus start. Consumption uses the opposite sign.
    #[schema(required = true)]
    pub energy_change_kwh: Option<f64>,
    /// Drives only. Missing measurements are null.
    #[schema(required = true)]
    pub distance_km: Option<f64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EventReading {
    pub at: Instant,
    pub value: f64,
}

fn event_values(v: journal::Measurements) -> Result<EventValues, MapError> {
    let reading = |s: telemetry_web_domain::battery::Sample| -> Result<_, MapError> {
        Ok(EventReading {
            at: instant(s.at)?,
            value: s.value,
        })
    };
    if v.energy_change_kwh.is_some_and(|x| !x.is_finite())
        || v.distance_km.is_some_and(|x| !x.is_finite())
    {
        return Err(MapError);
    }
    Ok(EventValues {
        soc_start_percent: v.soc.start.map(reading).transpose()?,
        soc_end_percent: v.soc.end.map(reading).transpose()?,
        temperature_start_c: v.temperature.start.map(reading).transpose()?,
        temperature_end_c: v.temperature.end.map(reading).transpose()?,
        energy_change_kwh: v.energy_change_kwh,
        distance_km: v.distance_km,
    })
}

pub(super) fn event(e: &journal::Entry) -> Result<CalendarEvent, MapError> {
    let (state, end) = match e.end {
        SessionEnd::Ended(at) => (CalendarEnd::Ended, Some(instant(at)?)),
        SessionEnd::InProgress => (CalendarEnd::InProgress, None),
        SessionEnd::Unknown(_) => (CalendarEnd::EndUnknown, None),
    };
    Ok(CalendarEvent {
        kind: match e.kind {
            journal::Kind::Drive => CalendarKind::Drive,
            journal::Kind::Charge => CalendarKind::Charge,
            journal::Kind::Parked => CalendarKind::Parked,
        },
        start: instant(e.start)?,
        end,
        state,
        data_loss: e.data_loss,
        values: event_values(e.values)?,
        portions: e
            .portions
            .iter()
            .map(|p| {
                Ok(EventPortion {
                    from: instant(p.from)?,
                    to: instant(p.to)?,
                    values: event_values(p.values)?,
                })
            })
            .collect::<Result<_, MapError>>()?,
    })
}
