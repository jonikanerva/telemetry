//! One contribution per event. Use its whole change only when the entire
//! event fits. At a range cut, require measurements for the selected parts.

use jiff::{SignedDuration, Timestamp};

use super::{Series, Signals};
use crate::charge::SessionEnd;
use crate::consumption::MIN_DISTANCE_KM;
use crate::journal::{Entry, Kind};

#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub first_soc_percent: Option<f64>,
    pub last_soc_percent: Option<f64>,
    pub odometer_change_km: Option<f64>,
    pub drives: u32,
    pub driving: SignedDuration,
    pub eligible_drives: u32,
    pub drive_km: Option<f64>,
    pub drive_kwh: Option<f64>,
    pub wh_per_km: Option<f64>,
    pub charges: u32,
    pub measured_charges: u32,
    pub charge_kwh: Option<f64>,
}

// Use actual observations only. A lone sample is the first observation,
// never a pair that would imply a measured zero.
fn endpoints(series: &Series<f64>, from: Timestamp, to: Timestamp) -> (Option<f64>, Option<f64>) {
    let rows = &series.history;
    let start = rows.partition_point(|s| s.times.created_at < from);
    let end = rows.partition_point(|s| s.times.created_at < to);
    let mut values = rows[start..end].iter().filter_map(|s| s.value);
    (values.next(), values.next_back())
}

/// The bounds must be those of a day or the entire calendar request.
/// Distances use the same threshold as the rolling consumption report.
/// A loss keeps its mark on the event and does not erase measured values.
#[must_use]
pub fn summary(signals: &Signals, events: &[Entry], from: Timestamp, to: Timestamp) -> Summary {
    let (first_soc_percent, last_soc_percent) = endpoints(&signals.soc_percent, from, to);
    let (start, end) = endpoints(&signals.odometer_km, from, to);
    let mut result = Summary {
        first_soc_percent,
        last_soc_percent,
        odometer_change_km: start.zip(end).map(|(a, b)| b - a),
        ..Summary::default()
    };
    let (mut km, mut used, mut added) = (0.0, 0.0, 0.0);
    for event in events {
        let parts = event
            .portions
            .iter()
            .filter(|p| p.from >= from && p.to <= to);
        let Some(first) = parts.clone().next() else {
            continue;
        };
        let last = parts.clone().next_back().unwrap_or(first);
        let (distance, change) =
            if event.start >= from && matches!(event.end, SessionEnd::Ended(at) if at <= to) {
                (event.values.distance_km, event.values.energy_change_kwh)
            } else {
                (
                    parts.clone().map(|p| p.values.distance_km).sum(),
                    parts.map(|p| p.values.energy_change_kwh).sum(),
                )
            };
        match event.kind {
            Kind::Drive => {
                result.drives += 1;
                result.driving += last.to.duration_since(first.from);
                if let (Some(distance), Some(change)) = (distance, change)
                    && distance >= MIN_DISTANCE_KM
                {
                    result.eligible_drives += 1;
                    km += distance;
                    used -= change;
                }
            }
            Kind::Charge => {
                result.charges += 1;
                if let Some(change) = change {
                    result.measured_charges += 1;
                    added += change;
                }
            }
            Kind::Parked => {}
        }
    }
    if result.eligible_drives > 0 {
        result.drive_km = Some(km);
        result.drive_kwh = Some(used);
        result.wh_per_km = Some(used * 1000.0 / km);
    }
    result.charge_kwh = (result.measured_charges > 0).then_some(added);
    result
}
