//! The rules of the vehicle snapshot (ADR 0020).
//!
//! The snapshot is the newest stored row of each field of an allowlist
//! ([`SnapshotField`]), as the vehicle sent it. The rules here choose the
//! row of each field and turn its value columns into a [`Value`]. They map
//! by the stored `value_type` (the `Value` variant of the record, ADR 0002),
//! not by an assumed type of the field: a field can change its type with
//! the vehicle software.
//!
//! - A field without a row is missing (`None`), never zero or false.
//! - The newest row is the row. The rules do not search back for an older
//!   row with a value: the invalid marker and a value that the wire cannot
//!   carry stay visible with their times.
//! - The allowlist has no location field and no field that names the
//!   vehicle or the destination. A location row (`value_type` 7) of an
//!   allowlisted field gives [`NotShownReason::Location`], never the
//!   coordinates; the SQL of the server does not read them at all.
//! - A text keeps at most [`MAX_TEXT_BYTES`] bytes, cut at a character
//!   boundary, with a mark of the cut. The size of a snapshot stays bounded.
//!
//! The snapshot also holds the summaries of the last drive and the last
//! charge session ([`summary`]).

pub mod summary;

use jiff::Timestamp;

use crate::battery::value::VALUE_TYPE_INVALID;
use crate::battery::{
    Connection, ConnectivityRow, ContractViolation, Freshness, VehicleCount, connection, freshness,
};

/// The longest text of a value in bytes.
pub const MAX_TEXT_BYTES: usize = 64;

/// The largest number of keys of a JSON value. The largest object that
/// ingest writes (`TireLocation`) has 10 keys.
pub const MAX_JSON_KEYS: usize = 16;

/// The longest key of a JSON value in bytes.
pub const MAX_JSON_KEY_BYTES: usize = 64;

/// The largest integer magnitude of a value: 2^53 - 1, the largest safe
/// integer of JSON. A larger integer is not shown. The battery rules allow
/// 2^53, because they turn the integer into a float; here the integer
/// crosses JSON as an integer, and a client accepts only a safe integer.
pub const MAX_SAFE_INT: i64 = (1 << 53) - 1;

/// Defines [`SnapshotField`] from one list: the Tesla name and the field
/// number of `vehicle_data.proto`.
macro_rules! fields {
    ($count:literal; $( $name:ident = $number:literal ),+ $(,)?) => {
        /// A field of the snapshot allowlist (ADR 0020). Each field is in
        /// `config/telemetry_config.json`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum SnapshotField {
            $(
                #[doc = concat!("`", stringify!($name), "`, number ", stringify!($number), ".")]
                $name,
            )+
        }

        impl SnapshotField {
            /// Every field of the allowlist, in the order of the response.
            pub const ALL: [Self; $count] = [$(Self::$name),+];

            /// The Tesla name of the field.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$name => stringify!($name),)+
                }
            }

            /// The number of the field in `vehicle_data.proto`.
            #[must_use]
            pub const fn number(self) -> i32 {
                match self {
                    $(Self::$name => $number,)+
                }
            }
        }
    };
}

fields! {
    44;
    BatteryLevel = 42,
    Soc = 8,
    EstBatteryRange = 40,
    RatedRange = 32,
    ChargeLimitSoc = 38,
    ChargeState = 2,
    DetailedChargeState = 179,
    ACChargingPower = 37,
    DCChargingPower = 35,
    ChargeAmps = 49,
    ChargerVoltage = 184,
    TimeToFullCharge = 43,
    Gear = 10,
    VehicleSpeed = 4,
    Odometer = 5,
    InsideTemp = 85,
    OutsideTemp = 86,
    HvacPower = 201,
    ClimateKeeperMode = 186,
    PreconditioningEnabled = 47,
    SentryMode = 65,
    Locked = 59,
    DoorState = 58,
    FdWindow = 60,
    FpWindow = 61,
    RdWindow = 62,
    RpWindow = 63,
    TpmsPressureFl = 69,
    TpmsPressureFr = 70,
    TpmsPressureRl = 71,
    TpmsPressureRr = 72,
    TpmsHardWarnings = 224,
    TpmsSoftWarnings = 225,
    Version = 68,
    SoftwareUpdateAvailable = 266,
    SoftwareUpdateVersion = 220,
    SoftwareUpdateScheduledStartTime = 219,
    SoftwareUpdateExpectedDurationMinutes = 217,
    SoftwareUpdateInProgress = 267,
    SoftwareUpdateDownloadPercentComplete = 216,
    SoftwareUpdateInstallationPercentComplete = 218,
    LocatedAtHome = 229,
    LocatedAtWork = 230,
    LocatedAtFavorite = 231,
}

impl SnapshotField {
    /// The numbers of every field, for the SQL of the server.
    #[must_use]
    pub fn numbers() -> Vec<i32> {
        Self::ALL.iter().map(|field| field.number()).collect()
    }

    /// The field of a number, or `None` for a field outside the allowlist.
    #[must_use]
    pub fn from_number(number: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.number() == number)
    }
}

/// One value of a JSON object of `json_value`, as the server decodes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonScalar {
    /// A JSON boolean.
    Bool(bool),
    /// A JSON integer that fits in 64 bits.
    Int(i64),
    /// Any other JSON value.
    Other,
}

/// The columns of one stored `raw.vehicle_signal` row that the snapshot
/// reads. The server never reads `latitude` and `longitude`.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredRow {
    /// The field number.
    pub field: i32,
    /// Vehicle clock: the time of the record.
    pub created_at: Timestamp,
    /// Ingest clock: the time that the ingest process read the record.
    pub received_at: Timestamp,
    /// The protobuf field number of the `Value` variant (ADR 0002).
    pub value_type: i16,
    /// Column `int_value`.
    pub int_value: Option<i64>,
    /// Column `float_value`.
    pub float_value: Option<f64>,
    /// Column `text_value`. The server may give only its start: at least
    /// [`MAX_TEXT_BYTES`] + 1 characters of a longer text.
    pub text_value: Option<String>,
    /// Column `bool_value`.
    pub bool_value: Option<bool>,
    /// Column `json_value` as the keys and values of an object, or `None`
    /// when the row has no JSON value, or the value is not an object of at
    /// most [`MAX_JSON_KEYS`] keys of at most [`MAX_JSON_KEY_BYTES`] bytes.
    pub json_value: Option<Vec<(String, JsonScalar)>>,
}

/// Why a stored value is not shown as a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotShownReason {
    /// A float that is NaN or infinite. JSON has no form for it.
    NotFinite,
    /// An integer beyond [`MAX_SAFE_INT`] in magnitude, which is not a
    /// safe integer of JSON (web profile §10).
    IntegerOutOfRange,
    /// A location value. The snapshot never shows coordinates.
    Location,
    /// The value columns do not have the form of the value type, or a
    /// JSON object has other keys or values than the type has.
    UnexpectedForm,
}

/// A stored value, mapped by its value type.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `value_type` 1: a text, at most [`MAX_TEXT_BYTES`] bytes.
    Text {
        /// The text, or its start.
        text: String,
        /// True when the stored text is longer than `text`.
        truncated: bool,
    },
    /// `value_type` 2 or 3: an integer of at most [`MAX_SAFE_INT`] in magnitude.
    Integer(i64),
    /// `value_type` 4 or 5: a finite float.
    Number(f64),
    /// `value_type` 6: a boolean.
    Boolean(bool),
    /// `value_type` 10: the invalid marker. The vehicle had no valid
    /// value. It is not false and not zero.
    Invalid,
    /// An enum variant: its number and the name of the number in
    /// `vehicle_data.proto`, or no name for a number or a type that the
    /// table of [`enum_label`] does not hold.
    Enum {
        /// The enum number as stored.
        number: i64,
        /// The name of the number, or `None`.
        label: Option<&'static str>,
    },
    /// `value_type` 21 (`Doors`) or 39 (`TireLocation`): the boolean
    /// fields of the message, with the field names of the proto.
    Flags(Vec<(String, bool)>),
    /// `value_type` 31 (`Time`): a time of day as the vehicle sent it.
    /// The proto fields are `int32`.
    TimeOfDay {
        /// The hour.
        hour: i32,
        /// The minute.
        minute: i32,
        /// The second.
        second: i32,
    },
    /// A stored value that the snapshot does not show, and why.
    NotShown(NotShownReason),
}

/// The newest row of a field.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// Vehicle clock: the time of the record.
    pub created_at: Timestamp,
    /// Ingest clock: the time that the ingest process read the record.
    pub received_at: Timestamp,
    /// The value.
    pub value: Value,
}

/// The snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    /// The time of the snapshot (server clock).
    pub now: Timestamp,
    /// The connection fact (ADR 0013, decision 2).
    pub connection: Connection,
    /// Ingest clock: the newest `received_at` among the readings, or
    /// `None` without a reading.
    pub last_received_at: Option<Timestamp>,
    /// The freshness of `last_received_at` (ADR 0013, decision 3), or
    /// `None` without a reading.
    pub freshness: Option<Freshness>,
    /// The reading of each field of [`SnapshotField::ALL`], in its order.
    pub readings: Vec<(SnapshotField, Option<Reading>)>,
    /// The summaries of the last drive and the last charge session.
    pub summaries: summary::Summaries,
}

impl View {
    /// The reading of `field`.
    #[must_use]
    pub fn reading(&self, field: SnapshotField) -> Option<&Reading> {
        self.readings
            .iter()
            .find(|(candidate, _)| *candidate == field)
            .and_then(|(_, reading)| reading.as_ref())
    }
}

/// Derives the snapshot at `now`.
///
/// `rows` can hold any rows: the rule takes, for each field of the
/// allowlist, the row with the newest `created_at` before `now` (the bound
/// of the battery tiles, ADR 0013). The SQL of the server selects the same
/// row. Rows of other fields are ignored. `history` gives the summaries
/// ([`summary::derive_summaries`]).
///
/// # Errors
///
/// Returns [`ContractViolation::SecondVehicle`] for more than one vehicle,
/// and the errors of `derive_gaps` for the loss rows of `history`.
pub fn derive_view(
    now: Timestamp,
    vehicles: VehicleCount,
    connectivity: Option<ConnectivityRow>,
    rows: &[StoredRow],
    history: &summary::History,
) -> Result<View, ContractViolation> {
    let readings: Vec<(SnapshotField, Option<Reading>)> = match vehicles {
        VehicleCount::Many => return Err(ContractViolation::SecondVehicle),
        VehicleCount::None => SnapshotField::ALL
            .into_iter()
            .map(|field| (field, None))
            .collect(),
        VehicleCount::One(_) => SnapshotField::ALL
            .into_iter()
            .map(|field| (field, newest(rows, field, now).map(reading)))
            .collect(),
    };
    let (connection, summaries) = match vehicles {
        VehicleCount::One(_) => (
            connection(connectivity),
            summary::derive_summaries(history)?,
        ),
        VehicleCount::None | VehicleCount::Many => {
            (Connection::None, summary::Summaries::default())
        }
    };
    let last_received_at = readings
        .iter()
        .filter_map(|(_, reading)| reading.as_ref().map(|reading| reading.received_at))
        .max();
    Ok(View {
        now,
        connection,
        last_received_at,
        freshness: last_received_at.map(|at| freshness(now, at, connection)),
        readings,
        summaries,
    })
}

/// The newest row of `field` before `now`. Two rows of one field never
/// share `created_at` (the key of the table); among rows of a test that
/// do, the first wins.
pub(crate) fn newest(
    rows: &[StoredRow],
    field: SnapshotField,
    now: Timestamp,
) -> Option<&StoredRow> {
    rows.iter()
        .filter(|row| row.field == field.number() && row.created_at < now)
        .fold(None, |best: Option<&StoredRow>, row| match best {
            Some(best) if best.created_at >= row.created_at => Some(best),
            _ => Some(row),
        })
}

/// The reading of one stored row.
#[must_use]
pub fn reading(row: &StoredRow) -> Reading {
    Reading {
        created_at: row.created_at,
        received_at: row.received_at,
        value: value(row),
    }
}

/// The value of one stored row, by its `value_type` (ADR 0002, "Value
/// representation").
#[must_use]
pub fn value(row: &StoredRow) -> Value {
    let unexpected = Value::NotShown(NotShownReason::UnexpectedForm);
    match row.value_type {
        VALUE_TYPE_INVALID => Value::Invalid,
        1 => row.text_value.as_deref().map_or(unexpected, text),
        2 | 3 => row.int_value.map_or(unexpected, |number| {
            if number.unsigned_abs() <= MAX_SAFE_INT.unsigned_abs() {
                Value::Integer(number)
            } else {
                Value::NotShown(NotShownReason::IntegerOutOfRange)
            }
        }),
        4 | 5 => row.float_value.map_or(unexpected, |number| {
            if number.is_finite() {
                Value::Number(number)
            } else {
                Value::NotShown(NotShownReason::NotFinite)
            }
        }),
        6 => row.bool_value.map_or(unexpected, Value::Boolean),
        7 => Value::NotShown(NotShownReason::Location),
        21 | 39 => row
            .json_value
            .as_deref()
            .and_then(flags)
            .unwrap_or(unexpected),
        31 => row
            .json_value
            .as_deref()
            .and_then(time_of_day)
            .unwrap_or(unexpected),
        value_type if value_type > 0 => row.int_value.map_or(unexpected, |number| {
            if number.unsigned_abs() <= MAX_SAFE_INT.unsigned_abs() {
                Value::Enum {
                    number,
                    label: enum_label(value_type, number),
                }
            } else {
                Value::NotShown(NotShownReason::IntegerOutOfRange)
            }
        }),
        _ => unexpected,
    }
}

/// A text cut to at most [`MAX_TEXT_BYTES`] bytes at a character
/// boundary.
fn text(stored: &str) -> Value {
    let mut end = stored.len().min(MAX_TEXT_BYTES);
    while !stored.is_char_boundary(end) {
        end -= 1;
    }
    Value::Text {
        text: stored[..end].to_owned(),
        truncated: end < stored.len(),
    }
}

/// The flags of a `Doors` or `TireLocation` object: every value a boolean.
fn flags(object: &[(String, JsonScalar)]) -> Option<Value> {
    if object.is_empty() || object.len() > MAX_JSON_KEYS {
        return None;
    }
    object
        .iter()
        .map(|(key, scalar)| match scalar {
            JsonScalar::Bool(flag) if key.len() <= MAX_JSON_KEY_BYTES => Some((key.clone(), *flag)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .map(Value::Flags)
}

/// The time of a `Time` object: exactly `hour`, `minute`, and `second`,
/// each a 32-bit integer.
fn time_of_day(object: &[(String, JsonScalar)]) -> Option<Value> {
    if object.len() != 3 {
        return None;
    }
    let get = |name: &str| {
        object.iter().find_map(|(key, scalar)| match scalar {
            JsonScalar::Int(number) if key == name => i32::try_from(*number).ok(),
            _ => None,
        })
    };
    Some(Value::TimeOfDay {
        hour: get("hour")?,
        minute: get("minute")?,
        second: get("second")?,
    })
}

/// The enums of the allowlisted fields with their names in
/// `vehicle_data.proto`: the `value_type` (the `Value` variant), the enum
/// name, and the name of each number from 0.
pub const ENUM_LABELS: [(i16, &str, &[&str]); 7] = [
    (
        8,
        "ChargingState",
        &[
            "ChargeStateUnknown",
            "ChargeStateDisconnected",
            "ChargeStateNoPower",
            "ChargeStateStarting",
            "ChargeStateCharging",
            "ChargeStateComplete",
            "ChargeStateStopped",
        ],
    ),
    (
        9,
        "ShiftState",
        &[
            "ShiftStateUnknown",
            "ShiftStateInvalid",
            "ShiftStateP",
            "ShiftStateR",
            "ShiftStateN",
            "ShiftStateD",
            "ShiftStateSNA",
        ],
    ),
    (
        13,
        "SentryModeState",
        &[
            "SentryModeStateUnknown",
            "SentryModeStateOff",
            "SentryModeStateIdle",
            "SentryModeStateArmed",
            "SentryModeStateAware",
            "SentryModeStatePanic",
            "SentryModeStateQuiet",
        ],
    ),
    (
        24,
        "WindowState",
        &[
            "WindowStateUnknown",
            "WindowStateClosed",
            "WindowStatePartiallyOpen",
            "WindowStateOpened",
        ],
    ),
    (
        32,
        "DetailedChargeStateValue",
        &[
            "DetailedChargeStateUnknown",
            "DetailedChargeStateDisconnected",
            "DetailedChargeStateNoPower",
            "DetailedChargeStateStarting",
            "DetailedChargeStateCharging",
            "DetailedChargeStateComplete",
            "DetailedChargeStateStopped",
        ],
    ),
    (
        37,
        "ClimateKeeperModeState",
        &[
            "ClimateKeeperModeStateUnknown",
            "ClimateKeeperModeStateOff",
            "ClimateKeeperModeStateOn",
            "ClimateKeeperModeStateDog",
            "ClimateKeeperModeStateParty",
        ],
    ),
    (
        38,
        "HvacPowerState",
        &[
            "HvacPowerStateUnknown",
            "HvacPowerStateOff",
            "HvacPowerStateOn",
            "HvacPowerStatePrecondition",
            "HvacPowerStateOverheatProtect",
        ],
    ),
];

/// The name of enum number `number` of the enum of `value_type`, or
/// `None` for an unknown number or an enum outside [`ENUM_LABELS`].
#[must_use]
pub fn enum_label(value_type: i16, number: i64) -> Option<&'static str> {
    let (_, _, labels) = ENUM_LABELS
        .iter()
        .find(|(candidate, _, _)| *candidate == value_type)?;
    usize::try_from(number)
        .ok()
        .and_then(|index| labels.get(index).copied())
}

#[cfg(test)]
mod tests;
