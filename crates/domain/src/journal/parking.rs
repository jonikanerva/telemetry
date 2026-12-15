//! Complete parked periods inside a rolling report. The journal owns the
//! event boundaries, charge grouping and choice of observations.
use super::{Activity, Kind, Readings, Timeline, measurements};
use crate::battery::{ContractViolation, Field, Gap, Limited, SignalRow, Window};
use crate::charge::ChargeInput;
use crate::consumption::{
    GearInput, MAX_DRIVE_SAMPLES, Period, Samples, ValueField, meets_loss, sample,
};
use crate::snapshot::SnapshotField;
use jiff::Timestamp;

const HEATER: i32 = 55;
const HVAC: i32 = SnapshotField::HvacPower.number();
const SENTRY: i32 = SnapshotField::SentryMode.number();
pub const FIELDS: [i32; 5] = [
    Field::Soc.number(),
    Field::OutsideTemp.number(),
    HEATER,
    HVAC,
    SENTRY,
];

#[derive(Debug)]
pub struct Stay {
    pub start: Timestamp,
    pub end: Timestamp,
    pub soc: Readings,
    pub count: u32,
    pub outside: Readings,
    pub heater_at: Option<Timestamp>,
    pub climate_at: Option<Timestamp>,
    pub sentry_at: Option<Timestamp>,
}

/// Establish the disjoint windows before reading any value rows. A recorded
/// loss disqualifies a stay, just as in the journal.
#[must_use]
pub fn spans(
    window: Window,
    gears: &GearInput,
    charges: &ChargeInput,
    gaps: &Limited<Gap>,
) -> Limited<(Timestamp, Timestamp)> {
    if gaps.truncated {
        return Limited {
            items: Vec::new(),
            truncated: true,
        };
    }
    let timeline = Timeline::new(gears, charges, window.from(), window.to(), window.to());
    let items = timeline
        .activities
        .into_iter()
        .filter_map(|a| {
            let end = a.finish()?;
            let period = Period {
                start: a.start,
                end: Some(end),
            };
            (a.kind == Kind::Parked
                && window.contains(a.start)
                && end < window.to()
                && !meets_loss(period, window.to(), &gaps.items))
            .then_some((a.start, end))
        })
        .collect();
    Limited {
        items,
        truncated: timeline.truncated,
    }
}

/// The newest bounded rows inside the disjoint windows. The SQL supplies
/// one extra row to reveal the cut. Do not compare across a cut.
///
/// # Errors
/// Returns an error when the sample count cannot fit the wire.
pub fn observe(
    spans: Limited<(Timestamp, Timestamp)>,
    mut rows: Vec<(i32, SignalRow<'_>)>,
) -> Result<Limited<Stay>, ContractViolation> {
    rows.sort_unstable_by_key(|(_, r)| r.times.created_at);
    let omitted = rows.len().saturating_sub(MAX_DRIVE_SAMPLES);
    let rows = &rows[omitted..];
    let cut = rows
        .first()
        .filter(|_| omitted > 0)
        .map(|(_, r)| r.times.created_at);
    let samples = Samples::new(
        &rows
            .iter()
            .filter_map(|(field, row)| {
                sample(
                    ValueField::from_number(*field)?,
                    row.times.created_at,
                    &row.value,
                )
            })
            .collect::<Vec<_>>(),
    );
    let mut items = Vec::new();
    for (start, end) in spans.items.into_iter().rev() {
        if cut.is_some_and(|at| start <= at) {
            break;
        }
        let parked = Activity {
            kind: Kind::Parked,
            start,
            end: crate::charge::SessionEnd::Ended(end),
        };
        let values = measurements(&samples, parked, start, Some(end));
        let count = samples.between(ValueField::Soc, start, end).len();
        let mut stay = Stay {
            start,
            end,
            soc: values.soc,
            count: u32::try_from(count).map_err(|_| ContractViolation::CountTooLarge)?,
            outside: values.temperature,
            heater_at: None,
            climate_at: None,
            sentry_at: None,
        };
        // At the next departure or charging start an activity can already
        // belong to that event. A boundary SoC still closes the stay.
        let first = rows.partition_point(|(_, r)| r.times.created_at < start);
        for (field, row) in rows[first..]
            .iter()
            .take_while(|(_, r)| r.times.created_at < end)
        {
            let at = row.times.created_at;
            let v = &row.value;
            match (*field, v.value_type, v.int_value) {
                (HEATER, 6, _) if v.bool_value == Some(true) => {
                    stay.heater_at.get_or_insert(at);
                }
                (HVAC, 38, Some(2..=4)) => {
                    stay.climate_at.get_or_insert(at);
                }
                (SENTRY, 6, _) if v.bool_value == Some(true) => {
                    stay.sentry_at.get_or_insert(at);
                }
                (SENTRY, 13, Some(3..=6)) => {
                    stay.sentry_at.get_or_insert(at);
                }
                _ => {}
            }
        }
        items.push(stay);
    }
    Ok(Limited {
        items,
        truncated: spans.truncated || cut.is_some(),
    })
}
