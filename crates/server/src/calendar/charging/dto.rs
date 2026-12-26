use super::Rows;
use crate::battery::{
    dto::{BatteryStatus, Gaps},
    map::{self, MapError, instant},
};
use crate::calendar::dto::{CalendarDays, CalendarEvent, EventReading, event};
use crate::spot::Historical;
use crate::wire::Instant;
use serde::{Deserialize, Serialize};
use telemetry_web_domain::{
    battery::Sample,
    journal::charging::{self, Aligned, Detail, Mode, Place, Point},
};
use utoipa::{IntoParams, ToSchema};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct ChargesQuery {
    /// Last Helsinki date to include.
    #[param(format = Date)]
    pub end: String,
    #[param(inline)]
    pub days: CalendarDays,
    /// Optional pair of distinct journal starts for a DC comparison.
    pub first: Option<Instant>,
    pub second: Option<Instant>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChargesView {
    pub generated_at: Instant,
    #[schema(required = true)]
    pub status: Option<BatteryStatus>,
    pub sessions: Vec<ChargeDetail>,
    pub truncated: bool,
    pub gaps: Gaps,
    /// Null without a valid DC pair or when the read was cut.
    #[schema(required = true)]
    pub comparison: Option<DcComparison>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChargeMode {
    Ac,
    Dc,
    Mixed,
    Unknown,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChargePlace {
    Home,
    Work,
    Favorite,
    Away,
    Unknown,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChargeDetail {
    pub event: CalendarEvent,
    pub mode: ChargeMode,
    pub place: ChargePlace,
    pub cost: ChargeCost,
    pub pauses: u32,
    /// `EnergyRemaining` in kWh. May precede the event by up to one hour.
    #[schema(required = true)]
    pub energy_start: Option<EventReading>,
    #[schema(required = true)]
    pub energy_end: Option<EventReading>,
    /// Sum over supported intervals only. Null when there are none.
    #[schema(required = true)]
    pub grid_kwh: Option<f64>,
    pub grid_complete: bool,
    pub grid_decreased: bool,
    pub intervals: Vec<GridInterval>,
    /// Estimated battery gain over AC input on the same continuous metered interval.
    #[schema(required = true)]
    pub efficiency_percent: Option<f64>,
    /// In the same unit as the active series. Null for mixed or unknown mode.
    #[schema(required = true)]
    pub peak: Option<f64>,
    pub soc_percent: Vec<ChargePoint>,
    /// `ACChargingPower` in original units. Tesla does not specify the unit.
    pub ac_power: Vec<ChargePoint>,
    pub dc_kw: Vec<ChargePoint>,
    /// First observed module minimum and maximum. Celsius is assumed.
    #[schema(required = true)]
    pub module_min: Option<EventReading>,
    #[schema(required = true)]
    pub module_max: Option<EventReading>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GridInterval {
    pub from: Instant,
    pub to: Instant,
    pub kwh: f64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChargePoint {
    pub at: Instant,
    pub value: f64,
    /// False starts a new trace, including after pauses and losses.
    pub join: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DcComparison {
    pub first: Vec<DcPoint>,
    pub second: Vec<DcPoint>,
    /// Widest common uninterrupted rise, or null without support.
    #[schema(required = true)]
    pub shared: Option<SharedCharge>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DcPoint {
    pub at: Instant,
    pub percent: f64,
    pub kw: f64,
    pub join: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SharedCharge {
    pub from_percent: f64,
    pub to_percent: f64,
    pub first_seconds: f64,
    pub second_seconds: f64,
}

fn points(rows: &[Point]) -> Result<Vec<ChargePoint>, MapError> {
    rows.iter()
        .map(|p| {
            Ok(ChargePoint {
                at: instant(p.at)?,
                value: p.value,
                join: p.join,
            })
        })
        .collect()
}

fn reading(s: Sample) -> Result<EventReading, MapError> {
    Ok(EventReading {
        at: instant(s.at)?,
        value: s.value,
    })
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChargeCost {
    UnconfirmedHome,
    NoInput,
    Disabled,
    Unavailable,
    Missing,
    Estimate {
        euros: f64,
        priced_kwh: f64,
        /// False if either meter or tariff coverage is partial.
        complete: bool,
    },
}

fn cost(s: &Detail, history: &Historical) -> ChargeCost {
    if s.place != Place::Home {
        return ChargeCost::UnconfirmedHome;
    }
    if s.grid.intervals.is_empty() {
        return ChargeCost::NoInput;
    }
    if history.disabled {
        return ChargeCost::Disabled;
    }
    match telemetry_web_domain::pricing::estimate(&s.grid.intervals, &history.prices) {
        Some(amount) => ChargeCost::Estimate {
            euros: amount.euros,
            priced_kwh: amount.kwh,
            complete: s.grid.complete && amount.complete,
        },
        None if history.unavailable_for(&s.grid.intervals) => ChargeCost::Unavailable,
        None => ChargeCost::Missing,
    }
}

fn detail(s: &Detail, history: &Historical) -> Result<ChargeDetail, MapError> {
    let grid_kwh = s.grid.subtotal();
    if grid_kwh.is_some_and(|kwh| !kwh.is_finite()) {
        return Err(MapError);
    }
    Ok(ChargeDetail {
        event: event(&s.event)?,
        cost: cost(s, history),
        mode: match s.mode {
            Mode::Ac => ChargeMode::Ac,
            Mode::Dc => ChargeMode::Dc,
            Mode::Mixed => ChargeMode::Mixed,
            Mode::Unknown => ChargeMode::Unknown,
        },
        place: match s.place {
            Place::Home => ChargePlace::Home,
            Place::Work => ChargePlace::Work,
            Place::Favorite => ChargePlace::Favorite,
            Place::Away => ChargePlace::Away,
            Place::Unknown => ChargePlace::Unknown,
        },
        pauses: u32::try_from(s.pauses).map_err(|_| MapError)?,
        energy_start: s.energy.start.map(reading).transpose()?,
        energy_end: s.energy.end.map(reading).transpose()?,
        grid_kwh,
        grid_decreased: s.grid.decreased,
        grid_complete: s.grid.complete,
        intervals: s
            .grid
            .intervals
            .iter()
            .map(|i| {
                Ok(GridInterval {
                    from: instant(i.from)?,
                    to: instant(i.to)?,
                    kwh: i.kwh,
                })
            })
            .collect::<Result<_, MapError>>()?,
        efficiency_percent: s.grid.efficiency_percent(),
        peak: s.peak(),
        soc_percent: points(&s.soc)?,
        ac_power: points(&s.ac)?,
        dc_kw: points(&s.dc)?,
        module_min: s.module_min.map(reading).transpose()?,
        module_max: s.module_max.map(reading).transpose()?,
    })
}

fn aligned(points: &[Aligned]) -> Result<Vec<DcPoint>, MapError> {
    points
        .iter()
        .map(|p| {
            Ok(DcPoint {
                at: instant(p.soc.at)?,
                percent: p.soc.value,
                kw: p.kw,
                join: p.soc.join,
            })
        })
        .collect()
}

pub(super) fn view(
    rows: &Rows,
    query: &ChargesQuery,
    history: &Historical,
) -> Result<ChargesView, MapError> {
    let selected = query
        .first
        .zip(query.second)
        .and_then(|(a, b)| charging::compare(&rows.history, a.timestamp(), b.timestamp()));
    let comparison = if let Some(pair) = selected {
        Some(DcComparison {
            first: aligned(&pair.first)?,
            second: aligned(&pair.second)?,
            shared: pair.shared.map(|v| SharedCharge {
                from_percent: v.from_percent,
                to_percent: v.to_percent,
                first_seconds: v.first_seconds,
                second_seconds: v.second_seconds,
            }),
        })
    } else {
        None
    };
    Ok(ChargesView {
        generated_at: instant(rows.generated_at)?,
        status: rows.status.as_ref().map(map::status).transpose()?,
        sessions: rows
            .history
            .sessions
            .iter()
            .map(|s| detail(s, history))
            .collect::<Result<_, _>>()?,
        truncated: rows.history.truncated,
        gaps: map::gaps(&rows.gaps)?,
        comparison,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use telemetry_web_domain::{
        charge::SessionEnd,
        journal::{
            Entry, Kind, Measurements, Readings,
            charging::{Grid, History},
        },
    };

    fn home(from: &str, to: &str) -> Detail {
        let from = from.parse().unwrap();
        let to = to.parse().unwrap();
        Detail {
            event: Entry {
                kind: Kind::Charge,
                start: from,
                end: SessionEnd::Ended(to),
                data_loss: false,
                values: Measurements::default(),
                portions: vec![],
                drive_context: None,
            },
            energy: Readings::default(),
            mode: Mode::Ac,
            place: Place::Home,
            grid: Grid {
                intervals: vec![charging::GridInterval { from, to, kwh: 2.0 }],
                complete: true,
                ..Grid::default()
            },
            soc: vec![],
            ac: vec![],
            dc: vec![],
            module_min: None,
            module_max: None,
            pauses: 0,
        }
    }

    fn three_dates() -> History {
        let sessions = vec![
            home("2026-11-23T21:30:00Z", "2026-11-23T22:00:00Z"),
            home("2026-11-24T22:00:00Z", "2026-11-24T22:30:00Z"),
            home("2026-11-27T21:30:00Z", "2026-11-27T22:30:00Z"),
        ];
        History {
            sessions,
            truncated: false,
        }
    }

    #[tokio::test]
    async fn a_failed_range_does_not_change_missing_history_or_a_priced_subtotal() {
        let history = three_dates();
        let prices = crate::spot::Spot::fixture()
            .history(
                tokio::time::Instant::now(),
                &history,
                &crate::calendar::helsinki().unwrap(),
                Some("split-history"),
            )
            .await;
        assert!(matches!(
            cost(&history.sessions[0], &prices),
            ChargeCost::Missing
        ));
        assert!(matches!(
            cost(&history.sessions[1], &prices),
            ChargeCost::Unavailable
        ));
        assert!(matches!(
            cost(&history.sessions[2], &prices),
            ChargeCost::Estimate {
                euros: 0.25,
                priced_kwh: 1.0,
                complete: false
            }
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn timeout_only_marks_the_pending_and_unrequested_ranges_unavailable() {
        let history = three_dates();
        let prices = crate::spot::Spot::fixture()
            .history(
                tokio::time::Instant::now(),
                &history,
                &crate::calendar::helsinki().unwrap(),
                Some("history-timeout"),
            )
            .await;
        assert!(matches!(
            cost(&history.sessions[0], &prices),
            ChargeCost::Missing
        ));
        for session in &history.sessions[1..] {
            assert!(matches!(cost(session, &prices), ChargeCost::Unavailable));
        }
    }
}
