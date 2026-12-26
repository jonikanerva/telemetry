//! Session-only page of compact activity facts. Images, time series and
//! coordinates never form part of this response.
use super::{
    Request, State, charging,
    dto::{self, CalendarDays, CalendarEvent},
};
use crate::{
    battery::{
        dto::Gaps,
        handler::problem,
        map::{MapError, gaps, instant},
        source::SourceError,
    },
    problem::{Problem, ProblemCode},
    spot::{Historical, Spot},
    wire::Instant,
};
use axum::{
    Json,
    extract::{Query, State as Extract, rejection::QueryRejection},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use telemetry_web_domain::{
    battery::{Gap, Limited, derive_gaps},
    calendar::{
        Day, Period,
        activity::{self, Evidence, Place},
    },
    charge::SessionEnd,
    journal::{
        Entry, Kind,
        charging::{GridInterval, Mode, Place as ChargePlace},
    },
    pricing::estimate,
};
use utoipa::{IntoParams, ToSchema};

#[derive(Debug)]
pub struct Rows {
    pub calendar: super::Rows,
    pub charges: Option<charging::Rows>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
#[serde(deny_unknown_fields)]
pub struct ActivityQuery {
    #[param(format=Date)]
    pub end: String,
    #[param(inline)]
    pub days: CalendarDays,
    /// Price reads are needed only on the cost tab.
    pub prices: bool,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum KnownPlace {
    Home,
    Work,
    Favorite,
}
impl From<Place> for KnownPlace {
    fn from(p: Place) -> Self {
        match p {
            Place::Home => Self::Home,
            Place::Work => Self::Work,
            Place::Favorite => Self::Favorite,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ActivityItem {
    pub event: CalendarEvent,
    #[schema(required = true)]
    pub origin: Option<KnownPlace>,
    #[schema(required = true)]
    pub destination: Option<KnownPlace>,
    /// Parking-side evidence only, for a stay just before this drive.
    #[schema(required = true)]
    pub parking_before: Option<KnownPlace>,
    /// Parking-side evidence only, for a stay just after this drive.
    #[schema(required = true)]
    pub parking_after: Option<KnownPlace>,
    #[schema(required = true)]
    pub mean_outside_c: Option<f64>,
    #[schema(required = true)]
    pub heater_at: Option<Instant>,
    #[schema(required = true)]
    pub hvac_at: Option<Instant>,
    #[schema(required = true)]
    pub defrost_at: Option<Instant>,
    #[schema(required = true)]
    pub sentry_at: Option<Instant>,
    #[schema(required = true)]
    pub precondition_at: Option<Instant>,
}

#[derive(Debug, Serialize, ToSchema, Default)]
pub struct DailyCharge {
    /// Observed input at confirmed AC home sessions.
    pub grid_kwh: f64,
    /// The part of `grid_kwh` with a known price. Less than `grid_kwh`
    /// means missing prices.
    pub priced_kwh: f64,
    pub euros: f64,
    /// Pairs with matched endpoints only.
    pub matched_grid_kwh: f64,
    pub matched_gain_kwh: f64,
    /// The meter readings do not cover all home charging. Missing prices
    /// do not set this.
    pub incomplete: bool,
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Allocation {
    Drive { start: Instant },
    Parked { start: Instant },
    Unknown,
}

#[derive(Serialize, ToSchema)]
pub struct EnergyUse {
    /// First contributing observation. Include only if it lies in range.
    pub from: Instant,
    pub allocation: Allocation,
    pub kwh: f64,
}

fn use_part(part: activity::Contribution) -> Result<EnergyUse, MapError> {
    let allocation = match part.assignment {
        activity::Assignment::Driving(t) => Allocation::Drive { start: instant(t)? },
        activity::Assignment::Parked(t) => Allocation::Parked { start: instant(t)? },
        activity::Assignment::Unassigned => Allocation::Unknown,
    };
    Ok(EnergyUse {
        from: instant(part.from)?,
        allocation,
        kwh: part.kwh.is_finite().then_some(part.kwh).ok_or(MapError)?,
    })
}

#[derive(Serialize, ToSchema)]
pub struct ActivityDay {
    #[schema(format=Date)]
    pub date: String,
    pub from: Instant,
    pub to: Instant,
    /// One source for the totals and ranked events. Zero is observed.
    pub usage: Vec<EnergyUse>,
    pub incomplete: bool,
    #[schema(required = true)]
    pub home: Option<DailyCharge>,
}

#[derive(Serialize, ToSchema)]
pub struct ActivityPage {
    pub generated_at: Instant,
    pub earlier: bool,
    pub days: Vec<ActivityDay>,
    pub items: Vec<ActivityItem>,
    pub gaps: Gaps,
    pub truncated: bool,
    /// Fitted energy per full display-level span. Absent without sufficient evidence.
    #[schema(required = true)]
    pub usable_kwh: Option<f64>,
}

fn entry(
    item: &Entry,
    evidence: &Evidence,
    period: &Period,
    gaps: &Limited<Gap>,
    arriving: Option<(Timestamp, Timestamp)>,
    next: Option<Timestamp>,
) -> Result<ActivityItem, MapError> {
    let losses = &gaps.items;
    let until = period.to;
    let end = match item.end {
        SessionEnd::Ended(t) => Some(t),
        _ => None,
    };
    let driving = item.kind == Kind::Drive;
    let (from, to) = if driving {
        (
            arriving
                .map_or(Timestamp::MIN, |(_, parked)| parked)
                .max(item.start - SignedDuration::from_mins(30)),
            item.start,
        )
    } else {
        (item.start, end.or(next).unwrap_or(until).min(until))
    };
    let mut activity = evidence.moments(from, to);
    // Prefer a pre-departure observation to an earlier one on the same
    // stay. A single activity name never implies an energy amount.
    if !driving && to.duration_since(from) > SignedDuration::from_mins(30) {
        let near = evidence.moments(to - SignedDuration::from_mins(30), to);
        activity.heater = near.heater.or(activity.heater);
        activity.hvac = near.hvac.or(activity.hvac);
        activity.defrost = near.defrost.or(activity.defrost);
        activity.precondition = near.precondition.or(activity.precondition);
    }
    let (origin, destination) = if driving && gaps.truncated {
        (None, None)
    } else if driving {
        (
            evidence.drive_origin(item.start, arriving, losses, period),
            end.and_then(|t| evidence.drive_destination((item.start, t), next, losses, period)),
        )
    } else {
        (
            evidence.stay_place(item.start, false, losses, end.or(next)),
            end.and_then(|t| evidence.stay_place(t, true, losses, Some(item.start))),
        )
    };
    Ok(ActivityItem {
        event: dto::event(item)?,
        origin: origin.map(Into::into),
        destination: destination.map(Into::into),
        parking_before: driving
            .then(|| evidence.stay_place(item.start, true, losses, arriving.map(|(_, t)| t)))
            .flatten()
            .map(Into::into),
        parking_after: end
            .filter(|_| driving)
            .and_then(|t| evidence.stay_place(t, false, losses, next))
            .map(Into::into),
        mean_outside_c: item
            .drive_context
            .and_then(|c| c.mean_outside_c)
            .filter(|v| v.is_finite()),
        heater_at: activity.heater.map(instant).transpose()?,
        hvac_at: activity.hvac.map(instant).transpose()?,
        defrost_at: activity.defrost.map(instant).transpose()?,
        sentry_at: activity.sentry.map(instant).transpose()?,
        precondition_at: activity.precondition.map(instant).transpose()?,
    })
}

/// Split only inside a measured counter interval. A pause and a missing
/// interval contribute no assumed input. Use each effective tariff once.
fn clipped(i: &GridInterval, day: &Day) -> Option<GridInterval> {
    let from = i.from.max(day.from);
    let to = i.to.min(day.to);
    if to <= from {
        return None;
    }
    let ratio = to.duration_since(from).as_secs_f64() / i.to.duration_since(i.from).as_secs_f64();
    Some(GridInterval {
        from,
        to,
        kwh: i.kwh * ratio,
    })
}

fn home(day: &Day, rows: &Rows, prices: Option<&Historical>) -> DailyCharge {
    let mut charge = DailyCharge {
        incomplete: rows.calendar.journal.truncated,
        ..DailyCharge::default()
    };
    let Some(data) = &rows.charges else {
        return charge;
    };
    charge.incomplete |= data.history.truncated;
    for s in &data.history.sessions {
        if s.place != ChargePlace::Home || s.mode != Mode::Ac || s.event.start >= day.to {
            continue;
        }
        if matches!(s.event.end,SessionEnd::Ended(t)|SessionEnd::Unknown(t) if t<=day.from) {
            continue;
        }
        // A missing edge in another day must not taint this day's total.
        // Only the last day of an unresolved session has an uncertain end.
        charge.incomplete |= match s.event.end {
            SessionEnd::InProgress => day.partial,
            SessionEnd::Unknown(t) => t <= day.to,
            SessionEnd::Ended(_) => false,
        } || s
            .grid
            .unmeasured
            .iter()
            .any(|&(from, to)| from < day.to && to > day.from);
        for i in s.grid.intervals.iter().filter_map(|i| clipped(i, day)) {
            charge.grid_kwh += i.kwh;
            if let Some(e) = s.grid.efficiency
                && e.percent > 0.0
                && e.from <= i.from
                && i.to <= e.to
            {
                charge.matched_grid_kwh += i.kwh;
                charge.matched_gain_kwh += i.kwh * e.percent / 100.0;
            }
            if let Some(amount) = prices.and_then(|p| estimate(&[i], &p.prices)) {
                charge.priced_kwh += amount.kwh;
                charge.euros += amount.euros;
            }
        }
    }
    charge
}

fn view(
    rows: &mut Rows,
    include_cost: bool,
    prices: Option<&Historical>,
) -> Result<ActivityPage, MapError> {
    let c = &mut rows.calendar;
    let gaps_seen = derive_gaps(&c.events.losses).map_err(|_| MapError)?;
    if !c.journal.truncated && !gaps_seen.truncated {
        activity::add_present_stay(&mut c.journal.items, &c.period, &gaps_seen.items);
    }
    let c = &rows.calendar;
    let hints = &c.signals.activity;
    let items = c
        .journal
        .items
        .iter()
        .enumerate()
        .map(|(i, event)| {
            let before = c.journal.items[..i]
                .iter()
                .rfind(|e| e.kind == Kind::Drive)
                .map(|e| match e.end {
                    SessionEnd::Ended(t) | SessionEnd::Unknown(t) => (e.start, t),
                    SessionEnd::InProgress => (e.start, event.start),
                });
            let after = c.journal.items[i + 1..]
                .iter()
                .find(|e| e.kind == Kind::Drive)
                .map(|e| e.start);
            entry(event, hints, &c.period, &gaps_seen, before, after)
        })
        .collect::<Result<_, _>>()?;
    let energy = activity::energy(
        &c.period.days,
        &c.journal.items,
        &c.signals.energy_remaining_kwh,
        hints,
        &gaps_seen.items,
    );
    let days = c
        .period
        .days
        .iter()
        .zip(energy)
        .map(|(day, e)| {
            let home = include_cost.then(|| home(day, rows, prices));
            if home.as_ref().is_some_and(|h| {
                ![
                    h.grid_kwh,
                    h.priced_kwh,
                    h.euros,
                    h.matched_gain_kwh,
                    h.matched_grid_kwh,
                ]
                .iter()
                .all(|n| n.is_finite())
            }) {
                return Err(MapError);
            }
            Ok(ActivityDay {
                date: day.date.to_string(),
                from: instant(day.from)?,
                to: instant(day.to)?,
                usage: e
                    .contributions
                    .into_iter()
                    .map(use_part)
                    .collect::<Result<_, _>>()?,
                incomplete: e.incomplete
                    || gaps_seen
                        .items
                        .iter()
                        .any(|g| g.from < day.to && g.to >= day.from),
                home,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(ActivityPage {
        generated_at: instant(c.period.now)?,
        earlier: hints.prior,
        days,
        items,
        gaps: gaps(&gaps_seen)?,
        truncated: c.journal.truncated
            || hints.truncated
            || c.signals.energy_remaining_kwh.truncated
            || rows.charges.as_ref().is_some_and(|r| r.history.truncated),
        usable_kwh: hints.usable_kwh,
    })
}

/// Compact, paged local-day evidence for the authenticated dashboard.
#[utoipa::path(
    get,path="/activity",operation_id="getActivity",tag="calendar",params(ActivityQuery),
    responses(
        (status=200,description="Event summaries and daily energy without position samples.",body=ActivityPage),
        (status=400,description="Invalid selection.",body=Problem,content_type="application/problem+json"),
        (status=413,description="Request too large.",body=Problem,content_type="application/problem+json"),
        (status=500,description="Stored data or internal failure.",body=Problem,content_type="application/problem+json"),
        (status=503,description="Database unavailable, busy, or timed out.",body=Problem,content_type="application/problem+json")
    )
)]
pub(crate) async fn get_activity(
    Extract(spot): Extract<Spot>,
    Extract(state): Extract<State>,
    headers: HeaderMap,
    query: Result<Query<ActivityQuery>, QueryRejection>,
) -> Response {
    let Query(query) = match query {
        Ok(q) => q,
        Err(e) => return Problem::from(e).into_response(),
    };
    let Some(request) = Request::parse(&query.end, query.days as u8, &headers) else {
        return Problem::new(ProblemCode::InvalidRequest).into_response();
    };
    let started = tokio::time::Instant::now();
    let answer = async {
        let zone = super::helsinki()?;
        let mut rows = state.source.activity(&request, query.prices).await?;
        let prices = if let Some(c) = &rows.charges {
            Some(
                spot.history(started, &c.history, &zone, request.scenario.as_deref())
                    .await,
            )
        } else {
            None
        };
        view(&mut rows, query.prices, prices.as_ref())
            .map_err(|_| SourceError::Internal("activity_mapping"))
    }
    .await;
    match answer {
        Ok(data) => Json(data).into_response(),
        Err(e) => problem(e).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interval_crossing_local_midnight_only_contributes_its_share_to_each_day() {
        let zone = crate::calendar::helsinki().unwrap();
        let days = Period::ending_on(
            "2026-10-26".parse().unwrap(),
            7,
            "2026-10-26T14:00:00Z".parse().unwrap(),
            &zone,
        )
        .unwrap()
        .days;
        let interval = GridInterval {
            from: "2026-10-25T21:45:00Z".parse().unwrap(),
            to: "2026-10-25T22:05:00Z".parse().unwrap(),
            kwh: 3.0,
        };
        let split: Vec<_> = days
            .iter()
            .filter_map(|day| clipped(&interval, day))
            .collect();
        assert_eq!(split.len(), 2);
        assert_eq!(split[0].to, split[1].from);
        assert!((split[0].kwh - 2.25).abs() < 0.0001);
        assert!((split[1].kwh - 0.75).abs() < 0.0001);
    }

    #[cfg(feature = "test-server")]
    async fn home_days(scenario: &str) -> Vec<DailyCharge> {
        use crate::{battery::fake::FakeSource, calendar::CalendarSource};
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../e2e/scenarios");
        let source = FakeSource::new(Some(dir.into()));
        let request = Request {
            end: "2026-11-24".parse().unwrap(),
            days: 7,
            scenario: Some(scenario.into()),
        };
        let mut rows = source.activity(&request, true).await.unwrap();
        let prices = Spot::fixture()
            .history(
                tokio::time::Instant::now(),
                &rows.charges.as_ref().unwrap().history,
                &crate::calendar::helsinki().unwrap(),
                Some(scenario),
            )
            .await;
        view(&mut rows, true, Some(&prices))
            .unwrap()
            .days
            .into_iter()
            .filter_map(|d| d.home)
            .filter(|h| h.grid_kwh > 0.0)
            .collect()
    }

    #[cfg(feature = "test-server")]
    #[tokio::test]
    async fn meter_coverage_and_price_coverage_are_independent() {
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} is not {b}");
        // A minute counter across midnight, with a tariff for each day.
        let [before, after] = home_days("home-costs").await.try_into().unwrap();
        assert!(!before.incomplete && !after.incomplete);
        near(before.grid_kwh, 0.864);
        near(before.euros, 0.0864);
        near(after.grid_kwh, 0.936);
        near(after.euros, 0.1872);
        near(after.priced_kwh, after.grid_kwh);
        // Only the inner counter readings have matching battery samples.
        near(before.matched_grid_kwh, 0.864);
        near(after.matched_grid_kwh, 0.756);
        near(before.matched_gain_kwh, 0.864 * 0.8);
        near(after.matched_gain_kwh, 0.756 * 0.8);
        // Missing readings, and a price for all measured energy.
        let [gap] = home_days("home-cost-gap").await.try_into().unwrap();
        assert!(gap.incomplete);
        near(gap.grid_kwh, 0.9);
        near(gap.priced_kwh, 0.9);
        // Only the first five seconds before midnight lack a baseline.
        let [before, after] = home_days("home-cost-overnight").await.try_into().unwrap();
        assert!(before.incomplete);
        assert!(!after.incomplete);
        near(before.grid_kwh, 0.345);
        near(after.grid_kwh, 0.36);
        near(after.priced_kwh, after.grid_kwh);
        near(after.euros, 0.072);
        // Complete readings, and no price after midnight.
        let [priced, unpriced] = home_days("charge-partial").await.try_into().unwrap();
        assert!(!priced.incomplete && !unpriced.incomplete);
        near(priced.priced_kwh, priced.grid_kwh);
        near(unpriced.priced_kwh, 0.0);
        near(unpriced.grid_kwh, 0.36);
    }
}
