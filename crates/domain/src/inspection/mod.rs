//! Observations for one confirmed journal drive. A summary can use an older
//! boundary reading, but a trace never carries that value into the drive.
use jiff::{SignedDuration, Timestamp};

use crate::battery::{
    Field, SignalRow,
    value::{Extracted, extract},
};
use crate::calendar::MAX_HISTORY;
use crate::charge::{ChargeBefore, ChargeInput, ChargeState};
use crate::consumption::{
    Before, Gear, GearInput, MILE_IN_KM, MIN_DISTANCE_KM, Samples, ValueField, lookback_start,
    periods, sample,
};
use crate::journal::{Readings, drive_pair};
use crate::snapshot::SnapshotField;

#[cfg(test)]
mod tests;

const SPEED: i32 = SnapshotField::VehicleSpeed.number();
const INSIDE: i32 = SnapshotField::InsideTemp.number();
const OUTSIDE: i32 = Field::OutsideTemp.number();
const ENERGY: i32 = Field::EnergyRemaining.number();
const SOC: i32 = Field::Soc.number();
const ODOMETER: i32 = SnapshotField::Odometer.number();
const HVAC: i32 = SnapshotField::HvacPower.number();
// Field numbers from the vehicle_data.proto pinned in crates/ingest.
const HOT: i32 = 29;
const COLD: i32 = 31;
const HEATER: i32 = 55;
const DEFROST: i32 = 187;

pub const FIELDS: [i32; 11] = [
    SPEED, SOC, ENERGY, ODOMETER, OUTSIDE, INSIDE, HOT, COLD, HEATER, DEFROST, HVAC,
];

/// Only a complete shift out of Park and back can supply drive boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub from: Timestamp,
    pub start: Timestamp,
    pub end: Timestamp,
}

impl Window {
    #[must_use]
    pub fn select(start: Timestamp, end: Timestamp, gears: &GearInput) -> Option<Self> {
        if gears.truncated
            || !periods(gears)
                .iter()
                .any(|d| d.start == start && d.end == Some(end))
        {
            return None;
        }
        let mut from = start.checked_sub(SignedDuration::from_secs(1800)).ok()?;
        // A previous drive may have started before the read. Its return
        // to P still bounds this window. Repeated P reports do not.
        let mut moving = gears.before == Before::Reading(Gear::Moving);
        for &(at, gear) in gears.readings.iter().take_while(|(at, _)| *at < start) {
            if moving && gear == Gear::Park {
                from = from.max(at);
            }
            moving = gear == Gear::Moving;
        }
        Some(Self { from, start, end })
    }

    /// A Charging observation can precede the window. An intervening
    /// drive makes that open state unreliable (ADR 0020).
    #[must_use]
    pub fn charging(self, charges: &ChargeInput, gears: &GearInput) -> bool {
        let active = |at| {
            !gears
                .readings
                .iter()
                .any(|&(t, gear)| t >= at && t < self.from && gear == Gear::Moving)
        };
        let before = match charges.before {
            ChargeBefore::Reading(at, ChargeState::Charging) => Some(at),
            _ => None,
        };
        let mut carry = before;
        for &(at, state) in &charges.readings {
            if at >= self.start {
                break;
            }
            if at < self.from {
                carry = (state == ChargeState::Charging).then_some(at);
            } else if state == ChargeState::Charging {
                return true;
            }
        }
        carry.is_some_and(active)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: Timestamp,
    /// Invalid observations break the trace.
    pub value: Option<f64>,
}

#[derive(Debug, Default)]
pub struct Signals {
    pub speed_kmh: Vec<Point>,
    pub soc_percent: Vec<Point>,
    pub energy_kwh: Vec<Point>,
    pub inside_c: Vec<Point>,
    pub outside_c: Vec<Point>,
    pub module_max_c: Vec<Point>,
    pub module_min_c: Vec<Point>,
}

#[derive(Debug, Default)]
pub struct Detail {
    pub before: Signals,
    pub during: Signals,
    pub energy: Readings,
    pub odometer: Readings,
    pub soc: Readings,
    pub heater_at: Option<Timestamp>,
    pub defrost_at: Option<Timestamp>,
    pub hvac_at: Option<Timestamp>,
    pub truncated: bool,
}

impl Detail {
    #[must_use]
    pub fn distance_km(&self) -> Option<f64> {
        self.odometer.change().map(|mi| mi * MILE_IN_KM)
    }

    #[must_use]
    pub fn wh_per_km(&self) -> Option<f64> {
        let distance = self.distance_km().filter(|v| *v >= MIN_DISTANCE_KM)?;
        Some(-self.energy.change()? * 1000.0 / distance)
    }

    fn observe(&mut self, field: i32, row: &SignalRow<'_>, before: bool) {
        let raw = &row.value;
        let at = row.times.created_at;
        let signals = if before {
            &mut self.before
        } else {
            &mut self.during
        };
        let series = match field {
            SPEED if !before => &mut signals.speed_kmh,
            SOC => &mut signals.soc_percent,
            ENERGY => &mut signals.energy_kwh,
            INSIDE => &mut signals.inside_c,
            OUTSIDE => &mut signals.outside_c,
            HOT => &mut signals.module_max_c,
            COLD => &mut signals.module_min_c,
            _ => {
                if before {
                    let enabled = raw.value_type == 6 && raw.bool_value == Some(true);
                    match field {
                        HEATER if enabled => {
                            self.heater_at.get_or_insert(at);
                        }
                        DEFROST if enabled => {
                            self.defrost_at.get_or_insert(at);
                        }
                        HVAC if raw.value_type == 38 && matches!(raw.int_value, Some(2 | 3)) => {
                            self.hvac_at.get_or_insert(at);
                        }
                        _ => {}
                    }
                }
                return;
            }
        };
        let factor = if field == SPEED { MILE_IN_KM } else { 1.0 };
        let value = match extract(raw) {
            Extracted::Usable(n) => Some(n * factor).filter(|v| v.is_finite()),
            Extracted::Excluded(_) => None,
        };
        series.push(Point { at, value });
    }
}

/// Keep each field's budget independent. A cut trace can still be inspected,
/// but cannot provide a whole-drive measurement pair.
#[must_use]
pub fn derive(window: Window, rows: &[(i32, SignalRow<'_>)]) -> Detail {
    let mut detail = Detail::default();
    let mut values = Vec::new();
    let from = lookback_start(window.start);
    for field in FIELDS {
        let mut history: Vec<_> = rows
            .iter()
            .filter(|(id, r)| *id == field && (from..=window.end).contains(&r.times.created_at))
            .collect();
        history.sort_unstable_by_key(|(_, r)| r.times.created_at);
        let cut = history.len() > MAX_HISTORY;
        detail.truncated |= cut;
        for (_, row) in history.into_iter().take(MAX_HISTORY) {
            let at = row.times.created_at;
            if !cut
                && let Some(f) = ValueField::from_number(field)
                && let Some(value) = sample(f, at, &row.value)
            {
                values.push(value);
            }
            if at >= window.from {
                detail.observe(field, row, at < window.start);
            }
        }
    }
    let samples = Samples::new(&values);
    let pair = |f| drive_pair(&samples, f, window.start, window.end);
    detail.energy = pair(ValueField::EnergyRemaining);
    detail.odometer = pair(ValueField::Odometer);
    detail.soc = pair(ValueField::Soc);
    detail
}
