//! The summaries of the last drive and the last charge session of the
//! snapshot (ADR 0020, decision 9).
//!
//! - **Range.** The summaries look back [`HISTORY_RANGE`] (720 hours) from
//!   the time of the snapshot. A drive or a session that starts earlier is
//!   not in the snapshot. The bound keeps each statement of the read
//!   small: at most about 50 Gear rows and a few charge state rows each
//!   day.
//! - **Drive.** The last drive of `consumption::periods` in the range,
//!   with the values of `consumption::Samples::drive` and the `Soc` at
//!   its start and end by the same rule. An ongoing drive has no values.
//! - **Charge.** The last session of `charge::sessions` in the range,
//!   with the values of `charge::summary`. The pause bound of 1 hour
//!   (`charge::MAX_PAUSE`) divides the sessions.
//! - **Losses.** A summary whose span meets a recorded loss of the range
//!   gets `data_loss`, as a drive of the consumption view does.
//! - **Limits.** When a row limit cut the value rows of a summary, its
//!   values are unknown.

use jiff::Timestamp;

use crate::battery::gaps::{EventSnapshot, Gap, derive_gaps};
use crate::battery::{ContractViolation, RangeKey, Window};
use crate::charge::{ChargeInput, ChargeSummary, Session, sessions, summary};
use crate::consumption::{
    Drive, GearInput, Period, SampleInput, Samples, ValueField, meets_loss, periods,
};

/// The range of the summaries.
pub const HISTORY_RANGE: RangeKey = RangeKey::Month;

/// The stored rows of the summaries, read in the transaction of the
/// snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct History {
    /// [`HISTORY_RANGE`], ending at the time of the snapshot.
    pub window: Window,
    /// The Gear input of the range (`consumption::gear_input`).
    pub gears: GearInput,
    /// The charge state input of the range (`charge::charge_input`).
    pub charges: ChargeInput,
    /// The value rows of the window of the last drive: from
    /// `consumption::LOOKBACK` before its start to its end.
    pub drive_samples: SampleInput,
    /// The value rows of the window of the last session
    /// (`charge::sample_window`).
    pub charge_samples: SampleInput,
    /// The loss rows of the range.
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

/// The last drive of the Gear input.
#[must_use]
pub fn last_drive(gears: &GearInput) -> Option<Period> {
    periods(gears).last().copied()
}

/// The last session of the charge state input.
#[must_use]
pub fn last_session(charges: &ChargeInput, gears: &GearInput) -> Option<Session> {
    let drive_starts: Vec<Timestamp> = periods(gears).iter().map(|p| p.start).collect();
    sessions(charges, &drive_starts).last().copied()
}

/// The summary of the last drive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriveSummary {
    /// The values of the consumption rule, with `data_loss`.
    pub drive: Drive,
    /// `Soc` at the start, percent; only for an ended drive.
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
    let last_drive = last_drive(&history.gears).map(|period| {
        let samples = samples(&history.drive_samples);
        let mut drive = samples.drive(period);
        drive.data_loss = meets_loss(period, to, &gaps);
        let soc = period
            .end
            .and_then(|end| samples.change(ValueField::Soc, period.start, end));
        DriveSummary {
            drive,
            soc_start: soc.map(|(first, _)| first),
            soc_end: soc.map(|(_, last)| last),
        }
    });
    let last_charge = last_session(&history.charges, &history.gears)
        .map(|session| summary(session, &samples(&history.charge_samples), to, &gaps));
    Ok(Summaries {
        last_drive,
        last_charge,
    })
}
