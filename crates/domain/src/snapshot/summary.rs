//! The summaries of the last drive and the last charge session of the
//! snapshot (ADR 0020, decision 9).
//!
//! - **Range.** The summaries look back [`HISTORY_RANGE`] (720 hours) from
//!   the time of the snapshot. A drive or a session that starts earlier is
//!   not in the snapshot. The bound keeps each statement of the read
//!   small: at most about 50 Gear rows and a few charge state rows each
//!   day. The Gear input can start earlier, at the newest charge state
//!   reading before the range (`charge::gear_from`).
//! - **Drive.** The last drive of `consumption::periods` that starts in
//!   the range, with the values of `consumption::Samples::drive`. The
//!   `Soc` at the start and at the end are two independent boundary
//!   values, by the rule of the charge values: the newest sample at or
//!   before the start, at most `consumption::LOOKBACK` before it, and the
//!   newest sample after the start and at or before the end. An ongoing
//!   drive has only the `Soc` at the start.
//! - **Charge.** The last session of `charge::sessions`, with the values
//!   of `charge::summary`. The pause bound of 1 hour
//!   (`charge::MAX_PAUSE`) divides the sessions.
//! - **Losses.** A summary whose own span meets a recorded loss gets
//!   `data_loss`, as a drive of the consumption view does. The span of a
//!   drive ends at its end, or at the end of the range while it is
//!   ongoing; the span of a session is `charge::loss_span`.
//! - **Limits.** When a row limit cut the value rows of a summary, its
//!   values are unknown. A cut of the charge state or the Gear rows
//!   leaves out a session that can have started before the cut point
//!   (`charge::sessions`, "Row limits"). When the Gear cut leaves out a
//!   drive, `last_drive` is the last drive after the cut, or null.

use jiff::Timestamp;

use crate::battery::gaps::{EventRow, EventSnapshot, Gap, Limited, derive_gaps};
use crate::battery::{ContractViolation, RangeKey, Window};
use crate::charge::{ChargeInput, ChargeSummary, Session, loss_span, sessions, summary};
use crate::consumption::{
    Drive, GearInput, Period, SampleInput, Samples, ValueField, lookback_start, meets_loss, periods,
};

/// The range of the summaries.
pub const HISTORY_RANGE: RangeKey = RangeKey::Month;

/// The stored rows of the summaries, read in the transaction of the
/// snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    /// [`HISTORY_RANGE`], ending at the time of the snapshot.
    pub window: Window,
    /// The Gear input (`consumption::gear_input`) from
    /// `charge::gear_from(charges.before, window.from())` to the end of
    /// the range.
    pub gears: GearInput,
    /// The charge state input of the range (`charge::charge_input`).
    pub charges: ChargeInput,
    /// The value rows of the window of the last drive ([`drive_window`]).
    pub drive_samples: SampleInput,
    /// The value rows of the window of the last session
    /// (`charge::sample_window`).
    pub charge_samples: SampleInput,
    /// The loss rows: for each span of [`loss_spans`], at least one row
    /// that meets the span when such a row exists. Rows that meet no span
    /// change nothing.
    pub events: EventSnapshot,
}

impl History {
    /// A history without rows, for a snapshot without a vehicle.
    #[must_use]
    pub fn empty(window: Window) -> Self {
        Self {
            window,
            gears: crate::consumption::gear_input(None, Vec::new(), 0),
            charges: crate::charge::charge_input(None, Vec::new(), 0),
            drive_samples: SampleInput::default(),
            charge_samples: SampleInput::default(),
            events: EventSnapshot::default(),
        }
    }
}

/// The last drive of the Gear input that starts at or after `from`, the
/// start of the range.
#[must_use]
pub fn last_drive(gears: &GearInput, from: Timestamp) -> Option<Period> {
    periods(gears)
        .into_iter()
        .rev()
        .find(|period| period.start >= from)
}

/// The last session of the charge state input.
#[must_use]
pub fn last_session(charges: &ChargeInput, gears: &GearInput) -> Option<Session> {
    let drive_starts: Vec<Timestamp> = periods(gears).iter().map(|p| p.start).collect();
    let gear_cut = if gears.truncated {
        gears.readings.first().map(|(at, _)| *at)
    } else {
        None
    };
    sessions(charges, &drive_starts, gear_cut).last().copied()
}

/// The time window of the value rows of a drive, ends included: from
/// `consumption::LOOKBACK` before its start to its end, or to its start
/// while it is ongoing.
#[must_use]
pub fn drive_window(period: Period) -> (Timestamp, Timestamp) {
    (
        lookback_start(period.start),
        period.end.unwrap_or(period.start),
    )
}

/// The spans of the loss check, ends included: the span of the last drive
/// (to its end, or to `to` while it is ongoing) and the span of the last
/// session (`charge::loss_span`).
#[must_use]
pub fn loss_spans(
    drive: Option<Period>,
    session: Option<Session>,
    to: Timestamp,
) -> Vec<(Timestamp, Timestamp)> {
    drive
        .map(|period| (period.start, period.end.unwrap_or(to)))
        .into_iter()
        .chain(session.map(|session| loss_span(session, to)))
        .collect()
}

/// Every loss row of `all`, uncut: the reference of the loss read of the
/// summaries, which selects for each span of [`loss_spans`] the first
/// loss row that meets it.
#[must_use]
pub fn select_losses(all: &[EventRow]) -> EventSnapshot {
    EventSnapshot {
        losses: Limited {
            items: all.iter().filter(|row| row.is_loss()).cloned().collect(),
            truncated: false,
        },
        restarts: Limited::default(),
    }
}

/// The summary of the last drive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriveSummary {
    /// The values of the consumption rule, with `data_loss`.
    pub drive: Drive,
    /// `Soc` at the start, percent.
    pub soc_start: Option<f64>,
    /// `Soc` at the end, percent; only for an ended drive.
    pub soc_end: Option<f64>,
}

/// The two summaries.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Summaries {
    /// The last drive of the range, or `None` without one.
    pub last_drive: Option<DriveSummary>,
    /// The last charge session of the range, or `None` without one.
    pub last_charge: Option<ChargeSummary>,
}

/// The samples of a read, or no samples when the limit cut it.
fn samples(input: &SampleInput) -> Samples {
    if input.cut_at.is_some() {
        Samples::default()
    } else {
        Samples::new(&input.samples)
    }
}

/// Derives the summaries of a history.
///
/// # Errors
///
/// Returns the errors of `derive_gaps`.
pub fn derive_summaries(history: &History) -> Result<Summaries, ContractViolation> {
    let gaps: Vec<Gap> = derive_gaps(&history.events.losses)?.items;
    let to = history.window.to();
    let last_drive = last_drive(&history.gears, history.window.from()).map(|period| {
        let samples = samples(&history.drive_samples);
        let mut drive = samples.drive(period);
        drive.data_loss = meets_loss(period, to, &gaps);
        DriveSummary {
            drive,
            soc_start: samples.start_value(ValueField::Soc, period.start),
            soc_end: period
                .end
                .and_then(|end| samples.end_value(ValueField::Soc, period.start, end)),
        }
    });
    let last_charge = last_session(&history.charges, &history.gears)
        .map(|session| summary(session, &samples(&history.charge_samples), to, &gaps));
    Ok(Summaries {
        last_drive,
        last_charge,
    })
}
