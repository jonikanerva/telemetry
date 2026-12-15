use serde::{Deserialize, Serialize};
use telemetry_web_domain::battery::Sample;
use telemetry_web_domain::charge::SessionEnd;
use telemetry_web_domain::journal::since_charge::{Component, total};
use utoipa::{IntoParams, ToSchema};

use super::Rows;
use crate::battery::dto::{BatteryStatus, Gaps};
use crate::battery::map::{self, MapError, instant};
use crate::calendar::dto::{CalendarEnd, EventReading};
use crate::wire::Instant;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct SinceChargeQuery {
    /// Last local date, YYYY-MM-DD, at most today in Europe/Helsinki.
    #[param(format = Date)]
    pub end: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SinceChargeView {
    pub generated_at: Instant,
    /// Exclusive end of the selected Helsinki day, capped at `generated_at`.
    pub to: Instant,
    /// Current battery status for today only.
    #[schema(required = true)]
    pub status: Option<BatteryStatus>,
    /// Latest session starting in the 720 hours before the cut.
    #[schema(required = true)]
    pub charge: Option<ChargeBoundary>,
    /// First usable `EnergyRemaining` observation at or after the charge end.
    /// For an unknown end only observations from the next drive are certain.
    #[schema(required = true)]
    pub first: Option<EventReading>,
    /// Last observation in kWh. Null without a second timestamp.
    #[schema(required = true)]
    pub last: Option<EventReading>,
    pub reading_count: u32,
    /// Last minus first, in kWh. A gain is positive in every component.
    #[schema(required = true)]
    pub net_kwh: Option<f64>,
    /// Distance of exactly the drives included in `drive_kwh`.
    #[schema(required = true)]
    pub covered_km: Option<f64>,
    /// Energy used (negative of `drive_kwh`) over the same covered kilometres.
    #[schema(required = true)]
    pub wh_per_km: Option<f64>,
    #[schema(required = true)]
    pub drive_kwh: Option<f64>,
    #[schema(required = true)]
    pub parking_kwh: Option<f64>,
    #[schema(required = true)]
    pub unassigned_kwh: Option<f64>,
    pub drives: Vec<EnergyEvent>,
    pub parking: Vec<EnergyEvent>,
    /// Contiguous spans between the assigned observations, including the tail.
    pub unassigned: Vec<EnergyEvent>,
    pub gaps: Gaps,
    pub truncated: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChargeBoundary {
    pub start: Instant,
    pub state: CalendarEnd,
    /// Never inferred from a subsequent drive.
    #[schema(required = true)]
    pub end: Option<Instant>,
    #[schema(required = true)]
    pub added_kwh: Option<f64>,
    pub data_loss: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EnergyEvent {
    pub start: Instant,
    #[schema(required = true)]
    pub end: Option<Instant>,
    /// `EnergyRemaining` in kWh. The drive estimate can start before departure.
    #[schema(required = true)]
    pub first: Option<EventReading>,
    #[schema(required = true)]
    pub last: Option<EventReading>,
    #[schema(required = true)]
    pub change_kwh: Option<f64>,
    #[schema(required = true)]
    pub distance_km: Option<f64>,
    pub included: bool,
    pub before_departure: bool,
    pub data_loss: bool,
}

fn reading(s: Sample) -> Result<EventReading, MapError> {
    Ok(EventReading {
        at: instant(s.at)?,
        value: s.value,
    })
}

fn finite(value: Option<f64>) -> Result<Option<f64>, MapError> {
    if value.is_some_and(|v| !v.is_finite()) {
        Err(MapError)
    } else {
        Ok(value)
    }
}

fn events(items: &[Component]) -> Result<Vec<EnergyEvent>, MapError> {
    items
        .iter()
        .map(|item| {
            Ok(EnergyEvent {
                start: instant(item.start)?,
                end: item.end.map(instant).transpose()?,
                first: item.energy.start.map(reading).transpose()?,
                last: item.energy.end.map(reading).transpose()?,
                change_kwh: finite(item.energy.change())?,
                distance_km: finite(item.distance_km)?,
                included: item.included,
                before_departure: item.energy.start.is_some_and(|s| s.at < item.start),
                data_loss: item.data_loss,
            })
        })
        .collect()
}

pub(super) fn view(rows: &Rows) -> Result<SinceChargeView, MapError> {
    let report = &rows.report;
    let charge = if let Some(session) = report.charge {
        let (state, end) = match session.end {
            SessionEnd::Ended(at) => (CalendarEnd::Ended, Some(instant(at)?)),
            SessionEnd::Unknown(_) => (CalendarEnd::EndUnknown, None),
            SessionEnd::InProgress => (CalendarEnd::InProgress, None),
        };
        Some(ChargeBoundary {
            start: instant(session.start)?,
            state,
            end,
            added_kwh: finite(report.charge_kwh)?,
            data_loss: report.charge_loss,
        })
    } else {
        None
    };
    Ok(SinceChargeView {
        generated_at: instant(rows.generated_at)?,
        to: instant(rows.to)?,
        status: rows.status.as_ref().map(map::status).transpose()?,
        charge,
        first: report.readings.start.map(reading).transpose()?,
        last: report.readings.end.map(reading).transpose()?,
        reading_count: u32::try_from(report.reading_count).map_err(|_| MapError)?,
        net_kwh: finite(report.readings.change())?,
        covered_km: finite(report.covered_km())?,
        wh_per_km: finite(report.wh_per_km())?,
        drive_kwh: finite(total(&report.drives))?,
        parking_kwh: finite(total(&report.parking))?,
        unassigned_kwh: finite(total(&report.unassigned))?,
        drives: events(&report.drives)?,
        parking: events(&report.parking)?,
        unassigned: events(&report.unassigned)?,
        gaps: map::gaps(&rows.gaps)?,
        truncated: report.truncated,
    })
}
