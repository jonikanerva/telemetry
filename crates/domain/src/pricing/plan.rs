use super::{Price, estimate};
use crate::{
    battery::{
        RawValue,
        connection::FRESHNESS_LIMIT,
        value::{Extracted, extract},
    },
    journal::charging::GridInterval,
    snapshot::{SnapshotField, StoredRow, newest},
};
use jiff::{SignedDuration, Timestamp, tz::TimeZone};

/// Reserve time for starting and finishing. The reserve consumes no energy.
pub const RESERVE_MINUTES: u32 = 15;

/// Local calendar arithmetic keeps the deadline at 07:00 across DST.
#[must_use]
pub fn deadline(now: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
    let local = now.to_zoned_datetime(zone.clone());
    let today = local.date();
    let date = if local.hour() < 7 {
        today
    } else {
        today.tomorrow().ok()?
    };
    Some(
        date.at(7, 0, 0, 0)
            .to_zoned_datetime(zone.clone())
            .ok()?
            .timestamp(),
    )
}

#[derive(Debug, Clone, Copy)]
pub struct Observation {
    pub percent: f64,
    pub at: Timestamp,
    pub fresh: bool,
}

/// The first instant at which a displayed recommendation can be misleading.
/// A reading already labelled as historical can support a new price estimate.
#[must_use]
pub fn valid_until(
    now: Timestamp,
    zone: &TimeZone,
    deadline: Timestamp,
    observations: [Option<Observation>; 2],
    starts: impl Iterator<Item = Timestamp>,
) -> Option<Timestamp> {
    let midnight = now
        .to_zoned_datetime(zone.clone())
        .date()
        .tomorrow()
        .ok()?
        .to_zoned_datetime(zone.clone())
        .ok()?
        .timestamp();
    let mut until = midnight.min(deadline);
    for reading in observations.into_iter().flatten().filter(|o| o.fresh) {
        until = until.min(reading.at.checked_add(FRESHNESS_LIMIT).ok()?);
    }
    Some(starts.fold(until, Timestamp::min))
}

#[must_use]
pub fn observe(rows: &[StoredRow], field: SnapshotField, now: Timestamp) -> Option<Observation> {
    let row = newest(rows, field, now)?;
    let Extracted::Usable(percent) = extract(&RawValue {
        value_type: row.value_type,
        int_value: row.int_value,
        float_value: row.float_value,
        text_value: row.text_value.as_deref(),
        bool_value: row.bool_value,
    }) else {
        return None;
    };
    (0.0..=100.0).contains(&percent).then_some(Observation {
        percent,
        at: row.created_at,
        fresh: now.duration_since(row.created_at) < FRESHNESS_LIMIT,
    })
}

#[derive(Debug, Clone, Copy)]
pub struct Model {
    pub capacity_kwh: f64,
    pub power_kw: f64,
    pub loss_percent: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Need {
    pub percent: f64,
    pub car_limit: bool,
    pub grid_kwh: f64,
    pub minutes: u32,
    duration: SignedDuration,
}

/// Sleeping vehicles stop reporting. Age changes how the estimate is
/// presented, not the energy needed from the last observed charge level.
/// Round up for the API query only.
#[must_use]
pub fn targets(soc: Option<Observation>, limit: Option<Observation>, model: Model) -> Vec<Need> {
    let Some(soc) = soc else {
        return vec![];
    };
    let last_limit = limit.map(|s| s.percent);
    last_limit
        .into_iter()
        .map(|p| (p, true))
        .chain(
            [80.0, 100.0]
                .into_iter()
                .chain(
                    (1..10)
                        .filter(|n| *n != 8)
                        .map(|n| f64::from(n * 10))
                        .filter(|&p| p > soc.percent),
                )
                .filter(|&p| last_limit != Some(p))
                .map(|p| (p, false)),
        )
        .filter_map(|(percent, car_limit)| {
            let grid_kwh = (percent - soc.percent).max(0.0) * model.capacity_kwh
                / (100.0 - model.loss_percent);
            let duration =
                SignedDuration::try_from_secs_f64(grid_kwh / model.power_kw * 3600.0).ok()?;
            let nanos = u64::try_from(duration.as_nanos()).ok()?;
            let minutes = u32::try_from(nanos.div_ceil(60_000_000_000)).ok()?;
            Some(Need {
                percent,
                car_limit,
                grid_kwh,
                minutes,
                duration,
            })
        })
        .collect()
}

#[derive(Debug)]
pub struct Window {
    pub from: Timestamp,
    pub to: Timestamp,
    pub average: f64,
    pub prices: Vec<Price>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Band {
    VeryCheap,
    Cheap,
    Medium,
    Expensive,
}

impl Band {
    #[must_use]
    pub fn of(average: f64) -> Self {
        if average < 7.0 {
            Self::VeryCheap
        } else if average < 10.0 {
            Self::Cheap
        } else if average < 15.0 {
            Self::Medium
        } else {
            Self::Expensive
        }
    }
}

#[derive(Debug)]
pub struct Recommendation {
    /// Actual end of energy delivery, excluding the reserve.
    pub finish: Timestamp,
    pub cents_kwh: f64,
    pub euros: f64,
    pub window_euros: f64,
    pub saving: Option<f64>,
    pub band: Band,
}

impl Need {
    #[must_use]
    pub fn search_minutes(&self) -> u32 {
        if self.minutes == 0 {
            0
        } else {
            self.minutes.saturating_add(RESERVE_MINUTES)
        }
    }

    #[must_use]
    pub fn cost(&self, from: Timestamp, prices: &[Price]) -> Option<f64> {
        let interval = GridInterval {
            from,
            to: from.checked_add(self.duration).ok()?,
            kwh: self.grid_kwh,
        };
        estimate(&[interval], prices)
            .filter(|v| v.complete)
            .map(|v| v.euros)
    }

    /// The provider selects the reserved window. Price the energy, rate,
    /// and badge over just the part in which the car draws power.
    #[must_use]
    pub fn quote(
        &self,
        now: Timestamp,
        deadline: Timestamp,
        window: &Window,
        start_now: Option<f64>,
    ) -> Option<Recommendation> {
        if window.from < now
            || window.to > deadline
            || window.to.duration_since(window.from)
                < SignedDuration::from_mins(i64::from(self.search_minutes()))
        {
            return None;
        }
        let window_euros = self.grid_kwh * window.average / 100.0;
        let euros = self.cost(window.from, &window.prices)?;
        let cents_kwh = euros * 100.0 / self.grid_kwh;
        Some(Recommendation {
            finish: window.from.checked_add(self.duration).ok()?,
            cents_kwh: cents_kwh.is_finite().then_some(cents_kwh)?,
            euros,
            window_euros: window_euros.is_finite().then_some(window_euros)?,
            // Do not recommend waiting for a saving below display precision.
            saving: start_now
                .map(|cost| ((cost - euros) * 100.0).round() / 100.0)
                .filter(|v| v.is_finite()),
            band: Band::of(cents_kwh),
        })
    }
}
