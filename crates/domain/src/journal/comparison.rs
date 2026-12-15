//! Manual selection by journal identity. Route and direction are the
//! owner's judgement. No temperature sample is needed to measure energy.
use super::{Entry, Kind, Measurements};
use crate::charge::SessionEnd;
use crate::consumption::{MIN_DISTANCE_KM, Samples, ValueField, lookback_start, mean};
use jiff::Timestamp;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Context {
    pub mean_outside_c: Option<f64>,
    pub outside_samples: usize,
    pub earlier_energy_at: Option<Timestamp>,
}

impl Context {
    pub(super) fn new(
        samples: &Samples,
        start: Timestamp,
        end: Timestamp,
        values: Measurements,
    ) -> Self {
        let outside = samples.between(ValueField::OutsideTemp, start, end);
        let earlier = samples
            .between(ValueField::EnergyRemaining, lookback_start(start), start)
            .last();
        Self {
            mean_outside_c: mean(outside.iter().map(|(_, v)| *v)),
            outside_samples: outside.len(),
            earlier_energy_at: earlier
                .filter(|(at, _)| values.energy_change_kwh.is_some() && *at < start)
                .map(|(at, _)| *at),
        }
    }
}

#[derive(Debug)]
pub struct Drive {
    pub start: Timestamp,
    pub end: Timestamp,
    pub distance_km: Option<f64>,
    pub energy_kwh: Option<f64>,
    pub mean_speed_kmh: Option<f64>,
    pub wh_per_km: Option<f64>,
    pub context: Context,
    pub short: bool,
    pub included: bool,
    pub data_loss: bool,
}

#[derive(Debug, Default)]
pub struct Report {
    pub drives: Vec<Drive>,
    pub included: usize,
    pub covered_km: Option<f64>,
    pub energy_kwh: Option<f64>,
    pub wh_per_km: Option<f64>,
}

/// Each overlapping drive counts once, with its whole journal values.
/// Keep incomplete rows inspectable. A missing selection invalidates the
/// result so a changed journal cannot silently shrink the comparison.
#[must_use]
pub fn compare(entries: &[Entry], selected: &BTreeSet<Timestamp>) -> Option<Report> {
    let mut report = Report::default();
    let (mut km, mut kwh) = (0.0, 0.0);
    for entry in entries {
        if entry.kind != Kind::Drive || !selected.contains(&entry.start) {
            continue;
        }
        let SessionEnd::Ended(end) = entry.end else {
            return None;
        };
        let distance_km = entry.values.distance_km;
        let energy_kwh = entry.values.energy_change_kwh.map(|v| -v);
        let hours = end.duration_since(entry.start).as_secs_f64() / 3600.0;
        let usable = distance_km
            .filter(|d| *d >= MIN_DISTANCE_KM)
            .zip(energy_kwh);
        if let Some((distance, energy)) = usable
            && !entry.data_loss
        {
            report.included += 1;
            km += distance;
            kwh += energy;
        }
        report.drives.push(Drive {
            start: entry.start,
            end,
            distance_km,
            energy_kwh,
            mean_speed_kmh: distance_km.map(|d| d / hours),
            wh_per_km: usable.map(|(distance, energy)| energy * 1000.0 / distance),
            context: entry.drive_context?,
            included: usable.is_some() && !entry.data_loss,
            short: distance_km.is_some_and(|d| d < MIN_DISTANCE_KM),
            data_loss: entry.data_loss,
        });
    }
    if report.drives.len() != selected.len() {
        return None;
    }
    report.covered_km = (report.included > 0).then_some(km);
    report.energy_kwh = (report.included > 0).then_some(kwh);
    report.wh_per_km = (report.included > 1).then(|| kwh * 1000.0 / km);
    Some(report)
}
