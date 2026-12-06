//! The PostgreSQL read of the vehicle snapshot.
//!
//! One connection and one `REPEATABLE READ READ ONLY` transaction for each
//! request, with the read slots and deadlines of the battery source
//! (`crate::battery::postgres`). The SQL only selects rows; the rules are
//! in `telemetry_web_domain::snapshot`. Two statements read the rows:
//!
//! 1. the vehicles and the newest connectivity row (the statement of the
//!    battery read);
//! 2. the newest row before the time of the read of each allowlisted
//!    field: one lookup on the primary key `(vehicle_id, field,
//!    created_at)` for each field.
//!
//! The columns are the columns that `db/roles.sql` grants to the web
//! role. The SQL reads no `latitude`, `longitude`, or `is_resend`. It reads
//! at most 65 characters of a text and a JSON value of at most 2048 bytes,
//! so one row stays small; the domain rules cut a text to 64 bytes and
//! mark a larger JSON value as an unexpected form.

use jiff::Timestamp;
use jiff_sqlx::ToSqlx;
use sqlx::{Connection, PgConnection};
use telemetry_web_domain::battery::VehicleCount;
use telemetry_web_domain::snapshot::{
    JsonScalar, MAX_JSON_KEY_BYTES, MAX_JSON_KEYS, SnapshotField, StoredRow,
};

use super::{Rows, RowsFuture, SnapshotSource};
use crate::battery::postgres::{
    PostgresSource, READ_TRANSACTION, close, commit, read_header, statement,
};
use crate::battery::source::SourceError;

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
    let (vehicles, connectivity) = read_header(&mut tx, now).await?;
    let VehicleCount::One(vehicle_id) = vehicles else {
        commit(tx).await?;
        return Ok(Rows {
            now,
            vehicles,
            connectivity: None,
            signals: Vec::new(),
        });
    };
    let signals = read_signals(&mut tx, vehicle_id, now).await?;
    commit(tx).await?;
    Ok(Rows {
        now,
        vehicles,
        connectivity,
        signals,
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
