use super::Rows;
use crate::{
    battery::{
        dto::{BatteryStatus, Gaps},
        map::{self, MapError, instant},
    },
    wire::Instant,
};
use serde::Serialize;
use telemetry_web_domain::tad::{Drive, Evidence};
use utoipa::ToSchema;

#[derive(Debug, Serialize, ToSchema)]
pub struct TadView {
    pub generated_at: Instant,
    #[schema(required = true)]
    pub status: Option<BatteryStatus>,
    /// Newest usable pair among the latest 20,000 assisted readings before
    /// `generated_at`. Independent of the selected days. Null without a pair.
    #[schema(required = true)]
    pub latest: Option<TadCounters>,
    /// Latest `SelfDrivingSoftwareVersion` reported by the car, independent of drive history.
    #[schema(required = true, max_length = 64)]
    pub software_version: Option<String>,
    /// Whole completed drives overlapping the selection, newest first.
    pub drives: Vec<TadDrive>,
    pub gaps: Gaps,
    pub truncated: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TadCounters {
    /// Exact common vehicle timestamp. The reset date is unknown.
    pub at: Instant,
    #[schema(minimum = 0)]
    pub assisted_km: f64,
    #[schema(minimum = 0)]
    pub total_km: f64,
    #[schema(minimum = 0, maximum = 100)]
    pub share_percent: f64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TadDrive {
    pub start: Instant,
    pub end: Instant,
    /// Journal odometer estimate for the drive.
    #[schema(required = true)]
    pub distance_km: Option<f64>,
    pub evidence: TadEvidence,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TadEvidence {
    Observed {
        /// Observed counter interval. A verified parked pair may bracket either boundary.
        from: Instant,
        to: Instant,
        partial: bool,
        #[schema(minimum = 0)]
        assisted_km: f64,
        /// Only when the total distance counter covers exactly [from, to].
        #[schema(required = true)]
        total_km: Option<f64>,
        /// Null without a positive matching total.
        #[schema(required = true, minimum = 0, maximum = 100)]
        share_percent: Option<f64>,
        /// Observed assisted distance as a minimum share of the whole
        /// odometer distance. Only present without an exact counter ratio.
        #[schema(required = true, minimum = 0, maximum = 100)]
        minimum_share_percent: Option<f64>,
    },
    Missing,
    Loss,
    Inconsistent,
    MissingDistance,
    Truncated,
}

fn drive(d: &Drive) -> Result<TadDrive, MapError> {
    let evidence = match d.evidence {
        Evidence::Observed {
            from,
            to,
            assisted_km,
            total_km,
            share_percent,
        } => TadEvidence::Observed {
            from: instant(from)?,
            to: instant(to)?,
            partial: from > d.span.start || to < d.span.end,
            assisted_km,
            total_km,
            share_percent,
            minimum_share_percent: d.minimum_share_percent,
        },
        Evidence::Missing => TadEvidence::Missing,
        Evidence::Loss => TadEvidence::Loss,
        Evidence::Inconsistent => TadEvidence::Inconsistent,
        Evidence::MissingDistance => TadEvidence::MissingDistance,
        Evidence::Truncated => TadEvidence::Truncated,
    };
    Ok(TadDrive {
        start: instant(d.span.start)?,
        end: instant(d.span.end)?,
        distance_km: d.distance_km,
        evidence,
    })
}

pub(super) fn view(rows: &Rows) -> Result<TadView, MapError> {
    Ok(TadView {
        generated_at: instant(rows.generated_at)?,
        status: rows.status.as_ref().map(map::status).transpose()?,
        software_version: rows.software_version.clone(),
        latest: rows
            .latest
            .map(|c| -> Result<_, MapError> {
                Ok(TadCounters {
                    at: instant(c.at)?,
                    assisted_km: c.assisted_km,
                    total_km: c.total_km,
                    share_percent: c.share_percent,
                })
            })
            .transpose()?,
        drives: rows
            .drives
            .items
            .iter()
            .map(drive)
            .collect::<Result<_, _>>()?,
        gaps: map::gaps(&rows.gaps)?,
        truncated: rows.drives.truncated,
    })
}
