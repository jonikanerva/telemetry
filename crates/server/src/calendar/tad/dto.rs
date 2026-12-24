use super::Rows;
use crate::{
    battery::{
        dto::{BatteryStatus, Gaps},
        map::{self, MapError, instant},
    },
    wire::Instant,
};
use serde::Serialize;
use telemetry_web_domain::tad::{Drive, Evidence, Manual, Stage};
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
        /// The measured part of the drive.
        from: Instant,
        to: Instant,
        partial: bool,
        #[schema(minimum = 0)]
        assisted_km: f64,
        /// Counter distance in [from, to].
        #[schema(minimum = 0)]
        total_km: f64,
        #[schema(minimum = 0, maximum = 100)]
        share_percent: f64,
        /// Manual driving that pedal use locates, oldest first. The rest of
        /// the manual distance has no known place.
        manual: Vec<TadManual>,
    },
    Missing,
    Loss,
    Inconsistent,
    Truncated,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TadManual {
    pub stage: TadStage,
    pub from: Instant,
    pub to: Instant,
    /// Manual distance that the counters confirm.
    #[schema(minimum = 0)]
    pub km: f64,
    pub brake: bool,
    pub accelerator: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TadStage {
    Departure,
    /// The driver took over on the way.
    Takeover,
    Arrival,
}

fn manual(m: &Manual) -> Result<TadManual, MapError> {
    Ok(TadManual {
        stage: match m.stage {
            Stage::Departure => TadStage::Departure,
            Stage::Takeover => TadStage::Takeover,
            Stage::Arrival => TadStage::Arrival,
        },
        from: instant(m.from)?,
        to: instant(m.to)?,
        km: m.km,
        brake: m.brake,
        accelerator: m.accelerator,
    })
}

fn drive(d: &Drive) -> Result<TadDrive, MapError> {
    let evidence = match &d.evidence {
        Evidence::Observed {
            from,
            to,
            assisted_km,
            total_km,
            share_percent,
            manual: stretches,
        } => TadEvidence::Observed {
            from: instant(*from)?,
            to: instant(*to)?,
            partial: *from > d.span.start || *to < d.span.end,
            assisted_km: *assisted_km,
            total_km: *total_km,
            share_percent: *share_percent,
            manual: stretches.iter().map(manual).collect::<Result<_, _>>()?,
        },
        Evidence::Missing => TadEvidence::Missing,
        Evidence::Loss => TadEvidence::Loss,
        Evidence::Inconsistent => TadEvidence::Inconsistent,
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
