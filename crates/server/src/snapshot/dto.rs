//! The wire types of `GET /api/v1/snapshot` (ADR 0020).
//!
//! The types are output types only. The schema rules of `crate::wire`
//! apply. Three clocks are on the wire:
//!
//! - **Vehicle clock.** `Signal.created_at`: the time of the record.
//! - **Ingest clock.** `Signal.received_at` and `Vehicle.last_received_at`:
//!   the time that the ingest process read the record. The ingest process
//!   stores data at most about 15 minutes after it reads it.
//! - **Server clock.** `generated_at` and the connection time.
//!
//! The keys of `signals` are the Tesla field names. Each value is the
//! newest stored row of the field before `generated_at`, or null when the
//! field has no row. The value is as the vehicle sent it, with its unit;
//! the description of each key names the unit where Tesla documents it.
//! The type of a value comes from the stored row, so `value.kind` tells
//! the form. Compatibility: within `/api/v1` a change only adds object
//! keys; a new `kind` or `reason` is a contract change.
//!
//! `last_drive` and `last_charge` summarize the last drive and the last
//! charge session of the 720 hours before `generated_at`, on the vehicle
//! clock. Each value has its unit in its key. A null value is unknown,
//! never 0.

use std::collections::BTreeMap;

use serde::Serialize;
use telemetry_web_domain::charge::{ChargeSummary, SessionEnd};
use telemetry_web_domain::consumption::MILE_IN_KM;
use telemetry_web_domain::snapshot::summary::DriveSummary;
use telemetry_web_domain::snapshot::{
    MAX_SAFE_INT, MAX_TEXT_BYTES, NotShownReason as DomainReason, Reading, SnapshotField,
    Value as DomainValue, View,
};
use utoipa::ToSchema;

use crate::battery::dto::{Connection, Freshness};
use crate::battery::map::{MapError, connection, freshness, instant};
use crate::wire::Instant;

/// The body of a successful `GET /api/v1/snapshot`.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct VehicleSnapshot {
    /// The time of the response (server clock).
    pub generated_at: Instant,
    /// The connection and the freshness of the data.
    pub vehicle: Vehicle,
    /// The newest stored value of each field.
    pub signals: Box<SnapshotSignals>,
    /// The last drive that starts in the 720 hours before `generated_at`,
    /// or null without one. A drive is from the first R, N, or D after a
    /// P to the next P.
    #[schema(required = true)]
    pub last_drive: Option<LastDrive>,
    /// The last charge session that starts in the 720 hours before
    /// `generated_at`, or null without one.
    #[schema(required = true)]
    pub last_charge: Option<LastCharge>,
}

/// Whether a drive has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DriveState {
    /// The drive has ended; `end` holds its end.
    Ended,
    /// The drive has no end yet; only the start values exist.
    InProgress,
}

/// Whether a charge session has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChargeSessionState {
    /// The session has ended; `end` holds its end.
    Ended,
    /// The session has no end yet; only the start values exist.
    InProgress,
    /// The session ended, but a lost reading hides its end: a drive
    /// started while the car still reported charging.
    EndUnknown,
}

/// The last drive. Times are on the vehicle clock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, ToSchema)]
pub struct LastDrive {
    /// The first R, N, or D.
    pub start: Instant,
    /// `ended` or `in_progress`. A drive in progress has only `start` and
    /// `soc_start_percent`.
    pub state: DriveState,
    /// The P that ends the drive, or null while it is in progress.
    #[schema(required = true)]
    pub end: Option<Instant>,
    /// The duration in seconds.
    #[schema(required = true, minimum = 0, maximum = 4_294_967_295_u64)]
    pub duration_seconds: Option<u32>,
    /// The distance in km: the last minus the first Odometer, which the
    /// vehicle sends in miles.
    #[schema(required = true)]
    pub distance_km: Option<f64>,
    /// The energy used in kWh: the first minus the last
    /// `EnergyRemaining`. Negative when the battery gained energy.
    #[schema(required = true)]
    pub energy_used_kwh: Option<f64>,
    /// The consumption in Wh/km; only for a distance of at least 1 km.
    #[schema(required = true)]
    pub consumption_wh_per_km: Option<f64>,
    /// The charge level (`Soc`) at the start, percent of the usable pack:
    /// the newest sample at or before the start, at most 1 hour before it.
    #[schema(required = true)]
    pub soc_start_percent: Option<f64>,
    /// The charge level (`Soc`) at the end, percent of the usable pack:
    /// the newest sample after the start and at or before the end.
    #[schema(required = true)]
    pub soc_end_percent: Option<f64>,
    /// The mean of the `OutsideTemp` samples in the drive, °C (assumed:
    /// Tesla states no unit).
    #[schema(required = true)]
    pub mean_outside_temp_celsius: Option<f64>,
    /// The distance divided by the duration, km/h.
    #[schema(required = true)]
    pub mean_speed_kmh: Option<f64>,
    /// True when a recorded loss of the ingest service meets the time span
    /// of the drive: the values can be wrong.
    pub data_loss: bool,
}

/// The last charge session: a group of charging intervals. The next
/// interval joins the group when the pause between the two is at most 1
/// hour and no drive and no `Disconnected` state lies between them. An
/// ended session grows when a charge starts again within 1 hour of its
/// end. Times are on the vehicle clock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, ToSchema)]
pub struct LastCharge {
    /// The first `Charging` state of the session.
    pub start: Instant,
    /// `ended`, `in_progress`, or `end_unknown`. Only an ended session
    /// has `end` and the end values.
    pub state: ChargeSessionState,
    /// The end of the last charging interval of the session.
    #[schema(required = true)]
    pub end: Option<Instant>,
    /// The duration in seconds, pauses included.
    #[schema(required = true, minimum = 0, maximum = 4_294_967_295_u64)]
    pub duration_seconds: Option<u32>,
    /// The energy added in kWh: the end minus the start
    /// `EnergyRemaining`. Negative when the battery lost energy.
    #[schema(required = true)]
    pub energy_added_kwh: Option<f64>,
    /// The charge level (`Soc`) at the start, percent of the usable pack.
    #[schema(required = true)]
    pub soc_start_percent: Option<f64>,
    /// The charge level (`Soc`) at the end, percent of the usable pack.
    #[schema(required = true)]
    pub soc_end_percent: Option<f64>,
    /// True when a recorded loss of the ingest service meets the time span
    /// of the session: the values can be wrong.
    pub data_loss: bool,
}

/// The connection and the freshness of the data (ADR 0013, decisions 2
/// and 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct Vehicle {
    /// The newest stored connectivity event of the vehicle. `disconnected`
    /// is asleep or offline.
    pub connection: Connection,
    /// Ingest clock: the newest `received_at` among the values of
    /// `signals`, or null when no field has a value.
    #[schema(required = true)]
    pub last_received_at: Option<Instant>,
    /// Whether new data is expected and has arrived, from
    /// `last_received_at`; null when no field has a value.
    #[schema(required = true)]
    pub freshness: Option<Freshness>,
}

/// The newest stored row of one field.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Signal {
    /// Vehicle clock: the time of the record.
    pub created_at: Instant,
    /// Ingest clock: the time that the ingest process read the record.
    pub received_at: Instant,
    /// The value.
    pub value: SignalValue,
}

/// A stored value, by the type that the vehicle sent.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SignalValue {
    /// A text. Never parsed: `"12.3"` stays a text.
    Text {
        /// The text, at most 64 bytes of UTF-8.
        text: String,
        /// True when the stored text is longer and `text` is its start.
        truncated: bool,
    },
    /// An integer.
    Integer {
        /// The integer, a safe integer of JSON.
        #[schema(schema_with = safe_integer)]
        value: i64,
    },
    /// A finite number.
    Number {
        /// The number as stored.
        value: f64,
    },
    /// A boolean.
    Boolean {
        /// The boolean.
        value: bool,
    },
    /// The invalid marker: the vehicle had no valid value. It is not false
    /// and not zero.
    Invalid,
    /// An enum variant.
    Enum {
        /// The enum number as stored.
        #[schema(schema_with = safe_integer)]
        number: i64,
        /// The name of the number in Tesla's `vehicle_data.proto`, or null
        /// for a number or an enum that the server does not name.
        #[schema(required = true)]
        label: Option<String>,
    },
    /// The boolean fields of a message (`Doors` or `TireLocation`), with
    /// the field names of `vehicle_data.proto`.
    Flags {
        /// Each field name and its value.
        flags: BTreeMap<String, bool>,
    },
    /// A time of day (message `Time`), as the vehicle sent it.
    TimeOfDay {
        /// The hour.
        hour: i32,
        /// The minute.
        minute: i32,
        /// The second.
        second: i32,
    },
    /// A stored value that the response does not show.
    NotShown {
        /// Why.
        reason: NotShownReason,
    },
}

/// The schema of an integer of at most 2^53 - 1 in magnitude
/// (`telemetry_web_domain::snapshot::MAX_SAFE_INT`), without the format
/// `int64`: the client generator turns `int64` into a bigint, but the wire
/// value is a JSON number.
fn safe_integer() -> utoipa::openapi::Object {
    utoipa::openapi::ObjectBuilder::new()
        .schema_type(utoipa::openapi::Type::Integer)
        .description(Some(
            "A safe integer of JSON: at most 2^53 - 1 in magnitude.",
        ))
        .minimum(Some(-MAX_SAFE_INT))
        .maximum(Some(MAX_SAFE_INT))
        .build()
}

/// Why a stored value is not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotShownReason {
    /// A float that is NaN or infinite.
    NotFinite,
    /// An integer beyond 2^53 - 1 in magnitude: not a safe integer of JSON.
    IntegerOutOfRange,
    /// A location. The response never holds coordinates.
    Location,
    /// The stored columns do not have the form of the value type.
    UnexpectedForm,
}

/// Defines [`SnapshotSignals`] with one key for each field of
/// `SnapshotField::ALL`, in its order, and its mapping.
macro_rules! signals {
    ($( $(#[doc = $doc:literal])+ $name:ident ),+ $(,)?) => {
        /// The newest stored value of each field, keyed by the Tesla field
        /// name. A key is null when the field has no stored row. The
        /// value types of most fields are not verified against stored
        /// data, so read `value.kind`.
        #[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
        #[expect(non_snake_case, reason = "the keys are the Tesla field names")]
        pub struct SnapshotSignals {
            $(
                $(#[doc = $doc])+
                #[schema(required = true)]
                pub $name: Option<Signal>,
            )+
        }

        impl SnapshotSignals {
            fn from_view(view: &View) -> Result<Self, MapError> {
                Ok(Self {
                    $( $name: view.reading(SnapshotField::$name).map(signal).transpose()?, )+
                })
            }
        }

        /// The keys of [`SnapshotSignals`], in order.
        pub const SIGNAL_KEYS: &[&str] = &[$(stringify!($name)),+];
    };
}

signals! {
    /// Charge level of the whole pack. Unit: percent of the total pack (Tesla).
    BatteryLevel,
    /// Usable state of charge. Unit: percent of the usable pack (Tesla).
    Soc,
    /// Estimated range. No documented unit.
    EstBatteryRange,
    /// Rated range. No documented unit.
    RatedRange,
    /// Charge limit. No documented unit.
    ChargeLimitSoc,
    /// Charge state; the enum `ChargingState` when the vehicle sends it.
    ChargeState,
    /// Detailed charge state; the enum `DetailedChargeStateValue` when the vehicle sends it.
    DetailedChargeState,
    /// AC charging power. Tesla states no unit.
    ACChargingPower,
    /// DC charging power. Unit: kW (Tesla).
    DCChargingPower,
    /// Charge current. No documented unit.
    ChargeAmps,
    /// Charger voltage. No documented unit.
    ChargerVoltage,
    /// Time to a full charge. No documented unit.
    TimeToFullCharge,
    /// Gear; the enum `ShiftState` when the vehicle sends it.
    Gear,
    /// Speed. Unit: mph (Tesla).
    VehicleSpeed,
    /// Odometer. Unit: miles (Tesla).
    Odometer,
    /// Cabin temperature. Unit: degree Celsius (Tesla).
    InsideTemp,
    /// Outside temperature. Tesla states no unit.
    OutsideTemp,
    /// Climate power state; the enum `HvacPowerState` when the vehicle sends it.
    HvacPower,
    /// Climate keeper mode; the enum `ClimateKeeperModeState` when the vehicle sends it.
    ClimateKeeperMode,
    /// Preconditioning.
    PreconditioningEnabled,
    /// Sentry Mode; a boolean or the enum `SentryModeState`.
    SentryMode,
    /// Locked.
    Locked,
    /// Doors and trunks; flags of the message `Doors` when the vehicle sends it.
    DoorState,
    /// Driver front window; the enum `WindowState` when the vehicle sends it.
    FdWindow,
    /// Passenger front window; the enum `WindowState` when the vehicle sends it.
    FpWindow,
    /// Driver rear window; the enum `WindowState` when the vehicle sends it.
    RdWindow,
    /// Passenger rear window; the enum `WindowState` when the vehicle sends it.
    RpWindow,
    /// Tyre pressure, front left. Unit: bar (Tesla).
    TpmsPressureFl,
    /// Tyre pressure, front right. Unit: bar (Tesla).
    TpmsPressureFr,
    /// Tyre pressure, rear left. Unit: bar (Tesla).
    TpmsPressureRl,
    /// Tyre pressure, rear right. Unit: bar (Tesla).
    TpmsPressureRr,
    /// Hard tyre pressure warnings; flags of the message `TireLocation` when the vehicle sends it.
    TpmsHardWarnings,
    /// Soft tyre pressure warnings; flags of the message `TireLocation` when the vehicle sends it.
    TpmsSoftWarnings,
    /// The installed software version.
    Version,
    /// Whether a software update is available.
    SoftwareUpdateAvailable,
    /// The version of the available software update.
    SoftwareUpdateVersion,
    /// The scheduled start of the software update, in the form that the vehicle sends.
    SoftwareUpdateScheduledStartTime,
    /// The expected duration of the software update, in minutes by the field name.
    SoftwareUpdateExpectedDurationMinutes,
    /// Whether a software update installs now.
    SoftwareUpdateInProgress,
    /// The download progress of the software update, in percent by the field name.
    SoftwareUpdateDownloadPercentComplete,
    /// The installation progress of the software update, in percent by the field name.
    SoftwareUpdateInstallationPercentComplete,
    /// The car is at the home location of the Tesla account. The response holds no coordinates.
    LocatedAtHome,
    /// The car is at the work location of the Tesla account.
    LocatedAtWork,
    /// The car is at a favourite location of the Tesla account.
    LocatedAtFavorite,
}

/// Maps a snapshot view.
///
/// # Errors
///
/// Returns [`MapError`] for a time below one microsecond or a text above
/// the bound. Neither occurs for a stored row.
pub fn snapshot(view: &View) -> Result<VehicleSnapshot, MapError> {
    Ok(VehicleSnapshot {
        generated_at: instant(view.now)?,
        vehicle: Vehicle {
            connection: connection(view.connection)?,
            last_received_at: view.last_received_at.map(instant).transpose()?,
            freshness: view.freshness.map(freshness),
        },
        signals: Box::new(SnapshotSignals::from_view(view)?),
        last_drive: view
            .summaries
            .last_drive
            .as_ref()
            .map(last_drive)
            .transpose()?,
        last_charge: view
            .summaries
            .last_charge
            .as_ref()
            .map(last_charge)
            .transpose()?,
    })
}

fn seconds(duration: Option<jiff::SignedDuration>) -> Result<Option<u32>, MapError> {
    duration
        .map(|d| u32::try_from(d.as_secs()).map_err(|_| MapError))
        .transpose()
}

/// A finite number, or `None` for a value that JSON cannot hold.
fn finite(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite())
}

fn last_drive(summary: &DriveSummary) -> Result<LastDrive, MapError> {
    let drive = &summary.drive;
    Ok(LastDrive {
        start: instant(drive.start)?,
        state: if drive.end.is_some() {
            DriveState::Ended
        } else {
            DriveState::InProgress
        },
        end: drive.end.map(instant).transpose()?,
        duration_seconds: seconds(drive.duration)?,
        distance_km: finite(drive.distance_mi.map(|mi| mi * MILE_IN_KM)),
        energy_used_kwh: finite(drive.energy_kwh),
        consumption_wh_per_km: finite(drive.wh_per_km),
        soc_start_percent: finite(summary.soc_start),
        soc_end_percent: finite(summary.soc_end),
        mean_outside_temp_celsius: finite(drive.mean_outside_temp_c),
        mean_speed_kmh: finite(drive.mean_speed_kmh),
        data_loss: drive.data_loss,
    })
}

fn last_charge(summary: &ChargeSummary) -> Result<LastCharge, MapError> {
    let (state, end) = match summary.end {
        SessionEnd::Ended(end) => (ChargeSessionState::Ended, Some(instant(end)?)),
        SessionEnd::InProgress => (ChargeSessionState::InProgress, None),
        // The drive start is only the latest possible end: no end.
        SessionEnd::Unknown(_) => (ChargeSessionState::EndUnknown, None),
    };
    Ok(LastCharge {
        start: instant(summary.start)?,
        state,
        end,
        duration_seconds: seconds(summary.duration)?,
        energy_added_kwh: finite(summary.energy_added_kwh),
        soc_start_percent: finite(summary.soc_start),
        soc_end_percent: finite(summary.soc_end),
        data_loss: summary.data_loss,
    })
}

fn signal(reading: &Reading) -> Result<Signal, MapError> {
    Ok(Signal {
        created_at: instant(reading.created_at)?,
        received_at: instant(reading.received_at)?,
        value: value(&reading.value)?,
    })
}

fn value(value: &DomainValue) -> Result<SignalValue, MapError> {
    Ok(match value {
        DomainValue::Text { text, truncated } => {
            if text.len() > MAX_TEXT_BYTES {
                return Err(MapError);
            }
            SignalValue::Text {
                text: text.clone(),
                truncated: *truncated,
            }
        }
        DomainValue::Integer(value) => SignalValue::Integer { value: *value },
        DomainValue::Number(value) => {
            if !value.is_finite() {
                return Err(MapError);
            }
            SignalValue::Number { value: *value }
        }
        DomainValue::Boolean(value) => SignalValue::Boolean { value: *value },
        DomainValue::Invalid => SignalValue::Invalid,
        DomainValue::Enum { number, label } => SignalValue::Enum {
            number: *number,
            label: label.map(str::to_owned),
        },
        DomainValue::Flags(flags) => SignalValue::Flags {
            flags: flags.iter().cloned().collect(),
        },
        DomainValue::TimeOfDay {
            hour,
            minute,
            second,
        } => SignalValue::TimeOfDay {
            hour: *hour,
            minute: *minute,
            second: *second,
        },
        DomainValue::NotShown(reason) => SignalValue::NotShown {
            reason: match reason {
                DomainReason::NotFinite => NotShownReason::NotFinite,
                DomainReason::IntegerOutOfRange => NotShownReason::IntegerOutOfRange,
                DomainReason::Location => NotShownReason::Location,
                DomainReason::UnexpectedForm => NotShownReason::UnexpectedForm,
            },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_charge_end_has_no_end_on_the_wire() {
        let start: jiff::Timestamp = "2026-12-06T22:00:00Z".parse().unwrap();
        let drive_start: jiff::Timestamp = "2026-12-06T23:00:00Z".parse().unwrap();
        let charge = last_charge(&ChargeSummary {
            start,
            end: SessionEnd::Unknown(drive_start),
            duration: None,
            soc_start: Some(40.0),
            soc_end: None,
            energy_added_kwh: None,
            data_loss: false,
        })
        .unwrap();
        assert_eq!(charge.state, ChargeSessionState::EndUnknown);
        assert_eq!(charge.end, None);
        assert_eq!(charge.duration_seconds, None);
    }
}
