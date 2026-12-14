//! Shared rules for the two calendar sources.
use jiff::{SignedDuration, Timestamp};
use telemetry_web_domain::battery::{EventSnapshot, Limited, SignalRow, derive_gaps};
use telemetry_web_domain::calendar::Period;
use telemetry_web_domain::consumption::{DriveSample, ValueField, sample};
use telemetry_web_domain::journal::{Entry, Kind, Timeline};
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

/// The loss query has an exclusive upper bound. Include an event's
/// last instant, but never read past the observation cut.
pub(crate) fn extended_window(
    timeline: &Timeline,
    period: &Period,
) -> Option<(Timestamp, Timestamp)> {
    let (from, end) = timeline.sample_window()?;
    let to = end
        .checked_add(SignedDuration::from_micros(1))
        .unwrap_or(period.now)
        .min(period.now);
    (from < period.from || to > period.to).then_some((from, to))
}

pub(crate) fn derive(
    period: &Period,
    timeline: &Timeline,
    values: &[DriveSample],
    events: &EventSnapshot,
    context_events: Option<&EventSnapshot>,
) -> Result<Limited<Entry>, SourceError> {
    use telemetry_web_domain::consumption::Samples;
    let mut gaps = derive_gaps(&events.losses).map_err(SourceError::Contract)?;
    let mut context_cut = false;
    if let Some(context) = context_events {
        let extra = derive_gaps(&context.losses).map_err(SourceError::Contract)?;
        context_cut = extra.truncated;
        // A capped context can omit losses present in the selected range.
        // Overlap is a boolean test, so repeated gaps do not change it.
        gaps.items.extend(extra.items);
    }
    let days: Vec<_> = period.days.iter().map(|d| (d.from, d.to)).collect();
    let mut items = timeline.entries(&Samples::new(values), &gaps.items, &days);
    if gaps.truncated || context_cut {
        // With incomplete evidence do not infer parking. A complete
        // selected range still establishes stays wholly within it.
        items.retain(|entry| entry.kind != Kind::Parked || (!gaps.truncated
            && entry.start >= period.from
            && matches!(entry.end, telemetry_web_domain::charge::SessionEnd::Ended(at) if at < period.to)));
    }
    Ok(Limited {
        items,
        truncated: timeline.truncated || gaps.truncated || context_cut,
    })
}
