//! The rules of a charge session (ADR 0020, decision 9, owner rules 1 to
//! 5):
//!
//! - **State.** Only `DetailedChargeState` (field 179) with `value_type` 32
//!   (`DetailedChargeStateValue`) and a number from 1 (Disconnected) to 6
//!   (Stopped) is a reading. Unknown (0), the invalid marker (`value_type`
//!   10), and every other row are no reading: they neither start nor end
//!   anything. `ChargeState` (field 2) is a control state and never has
//!   the value Charging. The SQL of the server selects the same rows.
//! - **Interval.** A charging interval starts at the first Charging after
//!   another reading or after no reading, not at Starting (rule 1). It
//!   ends at the next reading that is not Charging.
//! - **Session.** One session is a group of charging intervals (rule 2,
//!   owner decision of 7 December 2026). The next interval joins the
//!   group when the pause from the end of one interval to the start of
//!   the next is at most [`MAX_PAUSE`] (1 hour; exactly 1 hour joins),
//!   and no Disconnected and no drive start lies between them. A longer
//!   pause starts a new session, also while the cable stays connected.
//!   The drive start is the drive rule of `crate::consumption`: the car
//!   cannot drive while it is plugged in. The session starts at its first
//!   Charging and ends at the end of its last interval. A session whose
//!   last interval has no end is in progress. An ended session can still
//!   grow: a Charging within [`MAX_PAUSE`] of its end joins it. When a
//!   drive starts while an interval has no end, a reading is lost: the
//!   end of the session is unknown, never a guessed time.
//! - **Range start.** Only sessions that start inside the range count.
//!   A session of an unknown start can be open at the range start: when
//!   the newest reading before the range is Charging, when the row limit
//!   cut the read, or when that reading is another state that is not
//!   Disconnected. In the last case, the last interval before the range
//!   ended at or before that reading, so the time of that reading is the
//!   latest possible end of the pause. The intervals of the open session
//!   are left out until a Disconnected, a drive start, or a pause longer
//!   than [`MAX_PAUSE`] (counted from that latest possible end) ends it.
//! - **Values.** The charge level is `Soc`, the field of the battery view
//!   (rule 3). The energy added is the end minus the start
//!   `EnergyRemaining` (rule 4): neither charging-energy counter is proven
//!   to reset for each session. The start value is the newest sample at
//!   or before the start, at most [`crate::consumption::LOOKBACK`] before
//!   it. The end value is the newest sample after the start and at or
//!   before the end. Without a start or an end value, the value is
//!   unknown, never 0. A negative energy stays negative. A session without
//!   an end has only start values.

use jiff::{SignedDuration, Timestamp};

use crate::battery::gaps::Gap;
use crate::battery::value::RawValue;
use crate::consumption::{Period, Samples, ValueField, lookback_start, meets_loss};

/// The field number of `DetailedChargeState`.
pub const DETAILED_CHARGE_STATE_FIELD: i32 = 179;

/// The `value_type` of `DetailedChargeStateValue` (`vehicle_data.proto`).
pub const VALUE_TYPE_DETAILED_CHARGE_STATE: i16 = 32;

/// The longest pause between two charging intervals of one session: the
/// pause from the end of one interval to the start of the next. A pause of
/// exactly this length still joins the intervals (rule 2).
pub const MAX_PAUSE: SignedDuration = SignedDuration::from_hours(1);

/// The most charge state rows of one read: the vehicle sends the state on
/// change, a few rows for each charge.
pub const MAX_CHARGE_ROWS: usize = 20_000;

/// A charge state reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeState {
    /// 1: no cable.
    Disconnected,
    /// 2: a cable without power.
    NoPower,
    /// 3: the charge starts.
    Starting,
    /// 4: the battery takes energy.
    Charging,
    /// 5: the charge reached the limit.
    Complete,
    /// 6: the charge stopped.
    Stopped,
}

/// The state of a stored `DetailedChargeState` row, or `None` when the
/// row is no reading.
#[must_use]
pub const fn charge_state(raw: &RawValue<'_>) -> Option<ChargeState> {
    if raw.value_type != VALUE_TYPE_DETAILED_CHARGE_STATE {
        return None;
    }
    match raw.int_value {
        Some(1) => Some(ChargeState::Disconnected),
        Some(2) => Some(ChargeState::NoPower),
        Some(3) => Some(ChargeState::Starting),
        Some(4) => Some(ChargeState::Charging),
        Some(5) => Some(ChargeState::Complete),
        Some(6) => Some(ChargeState::Stopped),
        _ => None,
    }
}

/// What lies before the oldest charge state reading of the read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeBefore {
    /// No reading exists before.
    Nothing,
    /// The newest reading before the range, and its time.
    Reading(Timestamp, ChargeState),
    /// The row limit cut the read: the earlier readings are not known.
    Cut,
}

/// The charge state input of the session rule after the row limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeInput {
    /// What lies before `readings`.
    pub before: ChargeBefore,
    /// The readings of the range, oldest first.
    pub readings: Vec<(Timestamp, ChargeState)>,
    /// True when the limit cut the read.
    pub truncated: bool,
}

/// Applies the row limit `max` to the readings of the range, as
/// `consumption::gear_input` does for the Gear readings.
#[must_use]
pub fn charge_input(
    before: Option<(Timestamp, ChargeState)>,
    mut newest_first: Vec<(Timestamp, ChargeState)>,
    max: usize,
) -> ChargeInput {
    let truncated = newest_first.len() > max;
    newest_first.truncate(max);
    newest_first.reverse();
    ChargeInput {
        before: match (truncated, before) {
            (true, _) => ChargeBefore::Cut,
            (false, Some((at, state))) => ChargeBefore::Reading(at, state),
            (false, None) => ChargeBefore::Nothing,
        },
        readings: newest_first,
        truncated,
    }
}

/// The end of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEnd {
    /// The end of the last charging interval.
    Ended(Timestamp),
    /// The last interval has no end yet.
    InProgress,
    /// A drive started while an interval had no end: a reading is lost.
    Unknown,
}

/// The time of one charge session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    /// The first Charging.
    pub start: Timestamp,
    /// The end.
    pub end: SessionEnd,
}

/// An event of the session rule, in time order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    State(ChargeState),
    DriveStart,
}

/// The state of an open session.
#[derive(Debug, Clone, Copy)]
enum Open {
    /// An interval has no end yet.
    Charging,
    /// The last interval ended at this time, or at the latest at this
    /// time for a session of an unknown start.
    Paused(Timestamp),
}

/// An open session: its first Charging, or `None` when the start is not
/// in the range (the rule of the module, "Range start").
type OpenSession = (Option<Timestamp>, Open);

/// The session of a closed open session, or `None` when its start is
/// not in the range.
fn close(open: OpenSession, drive_start: bool) -> Option<Session> {
    let (start, state) = open;
    let end = match state {
        Open::Charging if drive_start => SessionEnd::Unknown,
        Open::Charging => SessionEnd::InProgress,
        Open::Paused(end) => SessionEnd::Ended(end),
    };
    start.map(|start| Session { start, end })
}

/// The sessions of the readings, oldest first (the rule of the module).
/// `drive_starts` are the starts of the drives of the range.
#[must_use]
pub fn sessions(input: &ChargeInput, drive_starts: &[Timestamp]) -> Vec<Session> {
    let mut events: Vec<(Timestamp, Event)> = input
        .readings
        .iter()
        .map(|(at, state)| (*at, Event::State(*state)))
        .chain(drive_starts.iter().map(|at| (*at, Event::DriveStart)))
        .collect();
    // A stable sort keeps a reading before a drive start at one instant.
    events.sort_by_key(|(at, _)| *at);
    let mut open: Option<OpenSession> = match input.before {
        ChargeBefore::Nothing | ChargeBefore::Reading(_, ChargeState::Disconnected) => None,
        ChargeBefore::Reading(_, ChargeState::Charging) | ChargeBefore::Cut => {
            Some((None, Open::Charging))
        }
        ChargeBefore::Reading(at, _) => Some((None, Open::Paused(at))),
    };
    let mut sessions = Vec::new();
    for (at, event) in events {
        match event {
            Event::DriveStart => {
                sessions.extend(open.take().and_then(|open| close(open, true)));
            }
            Event::State(ChargeState::Charging) => {
                open = match open {
                    None => Some((Some(at), Open::Charging)),
                    Some((start, Open::Charging)) => Some((start, Open::Charging)),
                    Some((start, Open::Paused(end))) if at.duration_since(end) <= MAX_PAUSE => {
                        Some((start, Open::Charging))
                    }
                    Some(paused) => {
                        sessions.extend(close(paused, false));
                        Some((Some(at), Open::Charging))
                    }
                };
            }
            Event::State(state) => {
                if let Some((start, Open::Charging)) = open {
                    open = Some((start, Open::Paused(at)));
                }
                if state == ChargeState::Disconnected {
                    sessions.extend(open.take().and_then(|open| close(open, false)));
                }
            }
        }
    }
    sessions.extend(open.and_then(|open| close(open, false)));
    sessions
}

/// The time window of the value rows of a session, ends included: from
/// [`crate::consumption::LOOKBACK`] before the start to the end, or to
/// the start when the session has no end.
#[must_use]
pub fn sample_window(session: Session) -> (Timestamp, Timestamp) {
    let to = match session.end {
        SessionEnd::Ended(end) => end,
        SessionEnd::InProgress | SessionEnd::Unknown => session.start,
    };
    (lookback_start(session.start), to)
}

/// The summary of one session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChargeSummary {
    /// The first Charging (vehicle clock).
    pub start: Timestamp,
    /// The end.
    pub end: SessionEnd,
    /// The duration of an ended session.
    pub duration: Option<SignedDuration>,
    /// `Soc` at the start, percent.
    pub soc_start: Option<f64>,
    /// `Soc` at the end, percent; only for an ended session.
    pub soc_end: Option<f64>,
    /// The end minus the start `EnergyRemaining`, kWh; only for an ended
    /// session.
    pub energy_added_kwh: Option<f64>,
    /// True when a recorded loss meets the span of the session, ends
    /// included. A session without an end spans to `to`.
    pub data_loss: bool,
}

/// The summary of `session` from the samples of its window
/// ([`sample_window`]). `to` is the end of the range; `gaps` are the
/// recorded losses of the range.
#[must_use]
pub fn summary(session: Session, samples: &Samples, to: Timestamp, gaps: &[Gap]) -> ChargeSummary {
    let start = |field| samples.start_value(field, session.start);
    let (end, duration, soc_end, energy) = match session.end {
        SessionEnd::Ended(end) => {
            let last = |field| samples.end_value(field, session.start, end);
            let energy = start(ValueField::EnergyRemaining)
                .zip(last(ValueField::EnergyRemaining))
                .map(|(first, last)| last - first);
            (
                Some(end),
                Some(end.duration_since(session.start)),
                last(ValueField::Soc),
                energy,
            )
        }
        SessionEnd::InProgress | SessionEnd::Unknown => (None, None, None, None),
    };
    ChargeSummary {
        start: session.start,
        end: session.end,
        duration,
        soc_start: start(ValueField::Soc),
        soc_end,
        energy_added_kwh: energy,
        data_loss: meets_loss(
            Period {
                start: session.start,
                end,
            },
            to,
            gaps,
        ),
    }
}

#[cfg(test)]
mod tests;
