//! Shared rules for the two calendar sources.
use jiff::{SignedDuration, Timestamp};
use telemetry_web_domain::battery::{EventSnapshot, Limited, SignalRow, derive_gaps};
use telemetry_web_domain::calendar::{Period, Signals};
use telemetry_web_domain::consumption::{DriveSample, ValueField, sample};
use telemetry_web_domain::journal::{Entry, Timeline};
use telemetry_web_domain::snapshot::summary::HISTORY_RANGE;

use crate::battery::source::SourceError;

/// Use the existing snapshot horizon on either side to resolve events
/// overlapping a date. Only whole-event detail can include context.
pub(crate) fn context(period: &Period) -> (Timestamp, Timestamp) {
    let span = SignedDuration::from_hours(HISTORY_RANGE.hours());
    (
        period.from - span,
        period
            .to
            .checked_add(span)
            .unwrap_or(period.now)
            .min(period.now),
    )
}

pub(crate) fn value(field: i32, row: &SignalRow<'_>) -> Option<DriveSample> {
    sample(
        ValueField::from_number(field)?,
        row.times.created_at,
        &row.value,
    )
}

pub(crate) fn derive(
    period: &Period,
    timeline: &Timeline,
    values: &[DriveSample],
    events: &EventSnapshot,
    signals: &Signals,
) -> Result<Limited<Entry>, SourceError> {
    use telemetry_web_domain::consumption::Samples;
    let gaps = derive_gaps(&events.losses).map_err(SourceError::Contract)?;
    let days: Vec<_> = period.days.iter().map(|d| (d.from, d.to)).collect();
    let truncated = timeline.truncated
        || gaps.truncated
        || signals.odometer_km.truncated
        || signals.energy_remaining_kwh.truncated
        || signals.soc_percent.truncated
        || signals.outside_temp_c.truncated;
    Ok(Limited {
        items: timeline.entries(&Samples::new(values), &gaps.items, &days),
        truncated,
    })
}
