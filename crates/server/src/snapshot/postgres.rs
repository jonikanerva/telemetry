//! The PostgreSQL read of the vehicle snapshot.
//!
//! One connection and one `REPEATABLE READ READ ONLY` transaction for each
//! request, with the read slots and deadlines of the battery source
//! (`crate::battery::postgres`). The SQL only selects rows; the rules are
//! in `telemetry_web_domain::snapshot`. These statements read the rows:
//!
//! 1. the vehicles and the newest connectivity row (the statement of the
//!    battery read);
//! 2. the newest row before the time of the read of each allowlisted
//!    field: one lookup on the primary key `(vehicle_id, field,
//!    created_at)` for each field;
//! 3. the `DetailedChargeState` readings of the 720 hours before the time
//!    of the read, newest first, at most `MAX_CHARGE_ROWS + 1`, and the
//!    newest reading before them;
//! 4. the Gear readings from `charge::gear_from` (the range start, or the
//!    newest charge state reading before the range) to the time of the
//!    read, at most `MAX_GEAR_ROWS + 1` (the statement of the consumption
//!    read);
//! 5. the value rows of the last drive (`summary::drive_window`), only
//!    when a drive exists;
//! 6. the value rows of the last charge session (`charge::sample_window`),
//!    only when a session exists (5 and 6: the statement of the
//!    consumption read);
//! 7. for each span of `summary::loss_spans`, the first loss row of
//!    `raw.ingest_event` that meets the span, only when a summary exists.
//!
//! So the read runs at most 7 statements. Statements 3 and 4 scan one
//! field of one vehicle on the primary key `(vehicle_id, field,
//! created_at)`, bounded by the row limit. Statement 2 makes one lookup
//! on the same key for each field of the allowlist. Statements 5 and 6
//! read the value fields of one vehicle in one window of one drive or
//! session. Statement 7 reads the loss rows of `raw.ingest_event`, a few
//! operational rows each day. So each statement stays well inside the
//! statement deadline.
//!
//! The columns are the columns that `db/roles.sql` grants to the web
//! role. The SQL reads no `latitude`, `longitude`, or `is_resend`. It reads
//! at most 65 characters of a text and a JSON value of at most 2048 bytes,
//! so one row stays small; the domain rules cut a text to 64 bytes and
//! mark a larger JSON value as an unexpected form.

use jiff::Timestamp;
use jiff_sqlx::ToSqlx;
use sqlx::{Connection, PgConnection};
use telemetry_web_domain::battery::{
    EventKind, EventRow, EventSnapshot, Limited, RawValue, VehicleCount, Window,
};
use telemetry_web_domain::charge::{
    ChargeInput, DETAILED_CHARGE_STATE_FIELD, MAX_CHARGE_ROWS, charge_input, charge_state,
    gear_from, sample_window,
};
use telemetry_web_domain::consumption::{MAX_DRIVE_SAMPLES, SampleInput, ValueField};
use telemetry_web_domain::snapshot::summary::{
    HISTORY_RANGE, History, drive_window, last_drive, last_session, loss_spans,
};
use telemetry_web_domain::snapshot::{
    JsonScalar, MAX_JSON_KEY_BYTES, MAX_JSON_KEYS, SnapshotField, StoredRow,
};

use super::{Rows, RowsFuture, SnapshotSource};
use crate::battery::postgres::{
    PostgresSource, READ_TRANSACTION, close, commit, read_header, statement,
};
use crate::battery::source::SourceError;
use crate::consumption::postgres::{read_gears, read_samples};

/// The value fields of a charge session.
const CHARGE_FIELDS: [ValueField; 2] = [ValueField::Soc, ValueField::EnergyRemaining];

impl PostgresSource {
    async fn read_snapshot_rows(&self, now: Timestamp) -> Result<Rows, SourceError> {
        let mut conn = self.connect().await?;
        let result = read_rows(&mut conn, now).await;
        close(conn, result.is_ok()).await;
        result
    }
}

impl SnapshotSource for PostgresSource {
    fn snapshot_rows<'a>(&'a self, _scenario: Option<&'a str>) -> RowsFuture<'a> {
        Box::pin(self.read_at(async |now| self.read_snapshot_rows(now).await))
    }
}

/// Reads the rows of the snapshot at `now` in one read-only transaction.
///
/// # Errors
///
/// Returns the classified [`SourceError`].
pub async fn read_rows(conn: &mut PgConnection, now: Timestamp) -> Result<Rows, SourceError> {
    let mut tx = conn
        .begin_with(READ_TRANSACTION)
        .await
        .map_err(|error| statement(&error))?;
    let window = Window::ending_at(HISTORY_RANGE, now)
        .map_err(|_| SourceError::Internal("clock_out_of_range"))?;
    let (vehicles, connectivity) = read_header(&mut tx, now).await?;
    let VehicleCount::One(vehicle_id) = vehicles else {
        commit(tx).await?;
        return Ok(Rows {
            now,
            vehicles,
            connectivity: None,
            signals: Vec::new(),
            history: History::empty(window),
        });
    };
    let signals = read_signals(&mut tx, vehicle_id, now).await?;
    let history = read_history(&mut tx, vehicle_id, window).await?;
    commit(tx).await?;
    Ok(Rows {
        now,
        vehicles,
        connectivity,
        signals,
        history,
    })
}

/// The rows of the summaries in `window`.
async fn read_history(
    conn: &mut PgConnection,
    vehicle_id: i16,
    window: Window,
) -> Result<History, SourceError> {
    let charges = read_charges(conn, vehicle_id, window.from(), window.to()).await?;
    let gear_start = gear_from(charges.before, window.from());
    let gears = read_gears(conn, vehicle_id, gear_start, window.to()).await?;
    let drive = last_drive(&gears, window.from());
    let session = last_session(&charges, &gears);
    let drive_samples = match drive {
        Some(period) => {
            let windows = [drive_window(period)];
            read_samples(
                conn,
                vehicle_id,
                &windows,
                &ValueField::ALL,
                MAX_DRIVE_SAMPLES,
            )
            .await?
        }
        None => SampleInput::default(),
    };
    let charge_samples = match session {
        Some(session) => {
            let windows = [sample_window(session)];
            read_samples(
                conn,
                vehicle_id,
                &windows,
                &CHARGE_FIELDS,
                MAX_DRIVE_SAMPLES,
            )
            .await?
        }
        None => SampleInput::default(),
    };
    let events = read_losses(conn, &loss_spans(drive, session, window.to())).await?;
    Ok(History {
        window,
        gears,
        charges,
        drive_samples,
        charge_samples,
        events,
    })
}

/// The `DetailedChargeState` readings of the range and the newest reading
/// before it.
pub(crate) async fn read_charges(
    conn: &mut PgConnection,
    vehicle_id: i16,
    from: Timestamp,
    to: Timestamp,
) -> Result<ChargeInput, SourceError> {
    let limit = i64::try_from(MAX_CHARGE_ROWS.saturating_add(1)).unwrap_or(i64::MAX);
    // The SQL filter equals `charge::charge_state`: `value_type` 32 with a
    // number from 1 to 6.
    let rows = sqlx::query!(
        r#"
        (
            SELECT true AS "before!", created_at AS "at!: jiff_sqlx::Timestamp",
                   value_type AS "value_type!", int_value
            FROM vehicle_signal
            WHERE vehicle_id = $1 AND field = $2::integer AND value_type = 32
              AND int_value BETWEEN 1 AND 6 AND created_at < $3
            ORDER BY created_at DESC
            LIMIT 1
        )
        UNION ALL
        (
            SELECT false, created_at, value_type, int_value
            FROM vehicle_signal
            WHERE vehicle_id = $1 AND field = $2::integer AND value_type = 32
              AND int_value BETWEEN 1 AND 6 AND created_at >= $3 AND created_at < $4
            ORDER BY created_at DESC
            LIMIT $5
        )
        "#,
        vehicle_id,
        DETAILED_CHARGE_STATE_FIELD,
        from.to_sqlx() as _,
        to.to_sqlx() as _,
        limit,
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|error| statement(&error))?;
    let mut before = None;
    let mut newest_first = Vec::with_capacity(rows.len());
    for row in rows {
        let raw = RawValue {
            value_type: row.value_type,
            int_value: row.int_value,
            float_value: None,
            text_value: None,
            bool_value: None,
        };
        let Some(state) = charge_state(&raw) else {
            return Err(SourceError::Internal("unexpected_charge_state"));
        };
        if row.before {
            before = Some((row.at.to_jiff(), state));
        } else {
            newest_first.push((row.at.to_jiff(), state));
        }
    }
    // UNION ALL keeps no order between its parts; each part is ordered.
    newest_first.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    Ok(charge_input(before, newest_first, MAX_CHARGE_ROWS))
}

/// For each span, ends included, the first loss row that meets it: the
/// loss rows of the battery read (`records_dropped` with the reason
/// `queue_full` or `database_refused`, and `zmq_shortfall`) whose receive
/// interval meets the span, as `consumption::meets_loss` decides.
async fn read_losses(
    conn: &mut PgConnection,
    spans: &[(Timestamp, Timestamp)],
) -> Result<EventSnapshot, SourceError> {
    if spans.is_empty() {
        return Ok(EventSnapshot::default());
    }
    let starts: Vec<jiff_sqlx::Timestamp> = spans.iter().map(|(s, _)| s.to_sqlx()).collect();
    let ends: Vec<jiff_sqlx::Timestamp> = spans.iter().map(|(_, e)| e.to_sqlx()).collect();
    let rows = sqlx::query!(
        r#"
        SELECT
            e.run_id AS "run_id!",
            e.occurred_at AS "occurred_at!: jiff_sqlx::Timestamp",
            e.kind AS "kind!",
            e.reason,
            e.dropped_count,
            e.first_received_at AS "first_received_at: jiff_sqlx::Timestamp",
            e.last_received_at AS "last_received_at: jiff_sqlx::Timestamp"
        FROM unnest($1::timestamptz[], $2::timestamptz[]) AS d (start_at, end_at)
        JOIN LATERAL (
            SELECT run_id, occurred_at, kind, reason, dropped_count,
                   first_received_at, last_received_at
            FROM ingest_event
            WHERE (kind = 'zmq_shortfall'
                   OR (kind = 'records_dropped' AND reason IN ('queue_full', 'database_refused')))
              AND first_received_at <= d.end_at AND last_received_at >= d.start_at
            ORDER BY first_received_at, last_received_at, occurred_at, run_id, kind
            LIMIT 1
        ) AS e ON true
        "#,
        starts as _,
        ends as _,
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|error| statement(&error))?;
    let losses = rows
        .into_iter()
        .map(|row| {
            Ok(EventRow {
                run_id: row.run_id.as_u128(),
                occurred_at: row.occurred_at.to_jiff(),
                kind: EventKind::parse(&row.kind).map_err(SourceError::Contract)?,
                reason: row.reason,
                dropped_count: row.dropped_count,
                first_received_at: row.first_received_at.map(jiff_sqlx::Timestamp::to_jiff),
                last_received_at: row.last_received_at.map(jiff_sqlx::Timestamp::to_jiff),
            })
        })
        .collect::<Result<Vec<_>, SourceError>>()?;
    Ok(EventSnapshot {
        losses: Limited {
            items: losses,
            truncated: false,
        },
        restarts: Limited::default(),
    })
}

/// The newest row of each allowlisted field before `now`.
async fn read_signals(
    conn: &mut PgConnection,
    vehicle_id: i16,
    now: Timestamp,
) -> Result<Vec<StoredRow>, SourceError> {
    let fields = SnapshotField::numbers();
    let rows = sqlx::query!(
        r#"
        SELECT
            f.field AS "field!",
            s.created_at AS "created_at!: jiff_sqlx::Timestamp",
            s.received_at AS "received_at!: jiff_sqlx::Timestamp",
            s.value_type AS "value_type!",
            s.int_value,
            s.float_value,
            left(s.text_value, 65) AS "text_value",
            s.bool_value,
            CASE WHEN octet_length(s.json_value::text) <= 2048 THEN s.json_value END AS "json_value"
        FROM unnest($2::integer[]) AS f (field)
        JOIN LATERAL (
            SELECT created_at, received_at, value_type, int_value, float_value,
                   text_value, bool_value, json_value
            FROM vehicle_signal
            WHERE vehicle_id = $1 AND field = f.field AND created_at < $3
            ORDER BY created_at DESC
            LIMIT 1
        ) AS s ON true
        "#,
        vehicle_id,
        &fields,
        now.to_sqlx() as _,
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|error| statement(&error))?;
    rows.into_iter()
        .map(|row| {
            if SnapshotField::from_number(row.field).is_none() {
                return Err(SourceError::Internal("unexpected_field"));
            }
            Ok(StoredRow {
                field: row.field,
                created_at: row.created_at.to_jiff(),
                received_at: row.received_at.to_jiff(),
                value_type: row.value_type,
                int_value: row.int_value,
                float_value: row.float_value,
                text_value: row.text_value,
                bool_value: row.bool_value,
                json_value: row.json_value.as_ref().and_then(json_object),
            })
        })
        .collect()
}

/// The keys and values of a JSON object of at most [`MAX_JSON_KEYS`] keys
/// of at most [`MAX_JSON_KEY_BYTES`] bytes, or `None` for any other JSON
/// value. The domain rules then mark the row as an unexpected form.
#[must_use]
pub fn json_object(value: &serde_json::Value) -> Option<Vec<(String, JsonScalar)>> {
    let object = value.as_object()?;
    if object.len() > MAX_JSON_KEYS || object.keys().any(|key| key.len() > MAX_JSON_KEY_BYTES) {
        return None;
    }
    Some(
        object
            .iter()
            .map(|(key, value)| {
                let scalar = match value {
                    serde_json::Value::Bool(flag) => JsonScalar::Bool(*flag),
                    serde_json::Value::Number(number) => {
                        number.as_i64().map_or(JsonScalar::Other, JsonScalar::Int)
                    }
                    _ => JsonScalar::Other,
                };
                (key.clone(), scalar)
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_json_object_becomes_its_keys_and_scalars() {
        assert_eq!(
            json_object(&json!({"DriverFront": true, "hour": 2, "x": 1.5, "y": "t"})),
            Some(vec![
                ("DriverFront".to_owned(), JsonScalar::Bool(true)),
                ("hour".to_owned(), JsonScalar::Int(2)),
                ("x".to_owned(), JsonScalar::Other),
                ("y".to_owned(), JsonScalar::Other),
            ])
        );
        assert_eq!(json_object(&json!([true])), None);
        assert_eq!(json_object(&json!(true)), None);
        let many: serde_json::Map<String, serde_json::Value> = (0..=MAX_JSON_KEYS)
            .map(|index| (format!("k{index}"), json!(true)))
            .collect();
        assert_eq!(json_object(&serde_json::Value::Object(many)), None);
        let long = "k".repeat(MAX_JSON_KEY_BYTES + 1);
        assert_eq!(json_object(&json!({ long: true })), None);
    }
}
