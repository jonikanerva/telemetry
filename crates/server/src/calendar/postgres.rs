//! A single read-only snapshot with the shared concurrency and time bounds.
//! Each field uses the vehicle/field/time primary key for three bounded
//! scans. A quiet period still has an as-of observation when one exists.

use jiff::SignedDuration;
use jiff_sqlx::ToSqlx;
use sqlx::{Connection, PgConnection};
use telemetry_web_domain::battery::{RawValue, RowTimes, SignalRow, VehicleCount};
use telemetry_web_domain::calendar::{FIELDS, MAX_HISTORY, Period, Signals};

use super::{CalendarFuture, CalendarSource, Request, Rows, journal};
use crate::battery::postgres::{
    PostgresSource, READ_TRANSACTION, close, commit, read_events, read_header, statement,
};
use crate::battery::source::SourceError;
use crate::consumption::postgres::{read_gears, read_samples};
use crate::snapshot::postgres::read_charges;
use telemetry_web_domain::consumption::{DriveSample, MAX_DRIVE_SAMPLES, ValueField};
use telemetry_web_domain::journal::Timeline;

impl CalendarSource for PostgresSource {
    fn calendar<'a>(&'a self, request: &'a Request) -> CalendarFuture<'a> {
        Box::pin(self.read_at(async move |now| {
            let period = request.period(now)?;
            let mut conn = self.connect().await?;
            let result = read_calendar(&mut conn, period).await;
            close(conn, result.is_ok()).await;
            result
        }))
    }
}

/// Reads the calendar and the independent current status.
///
/// # Errors
///
/// Returns the classified database error or a stored data violation.
pub async fn read_calendar(conn: &mut PgConnection, period: Period) -> Result<Rows, SourceError> {
    let mut tx = conn
        .begin_with(READ_TRANSACTION)
        .await
        .map_err(|error| statement(&error))?;
    let (vehicles, connectivity) = read_header(&mut tx, period.now).await?;
    let VehicleCount::One(vehicle_id) = vehicles else {
        commit(tx).await?;
        return Rows::empty(period, vehicles);
    };
    let (signals, mut values) = read_signals(&mut tx, vehicle_id, &period).await?;
    let events = read_events(&mut tx, period.from, period.to).await?;
    let (from, to) = journal::context(&period);
    let charges = read_charges(&mut tx, vehicle_id, from, to).await?;
    let gears = read_gears(&mut tx, vehicle_id, from, to).await?;
    let mut timeline = Timeline::new(&gears, &charges, period.from, period.to);
    let mut losses = None;
    if let Some((start, end)) = timeline.sample_window(period.to) {
        // The calendar already holds the in-range samples. Query only the
        // missing edges for lookback and for events crossing midnight.
        let tick = SignedDuration::from_micros(1);
        let mut edges = Vec::new();
        if start < period.from {
            edges.push((start, period.from - tick));
        }
        if end >= period.to && period.to < period.now {
            edges.push((period.to, end.min(period.now - tick)));
        }
        if !edges.is_empty() {
            let extra = read_samples(
                &mut tx,
                vehicle_id,
                &edges,
                &ValueField::ALL,
                MAX_DRIVE_SAMPLES,
            )
            .await?;
            values.extend(extra.samples);
            timeline.truncated |= extra.cut_at.is_some();
            losses = Some(read_events(&mut tx, start, (end + tick).min(period.now)).await?);
        }
    }
    commit(tx).await?;
    let journal = journal::derive(
        &period,
        &timeline,
        &values,
        losses.as_ref().unwrap_or(&events),
        &signals,
    )?;
    Ok(Rows {
        period,
        signals,
        connectivity,
        events,
        journal,
    })
}

async fn read_signals(
    conn: &mut PgConnection,
    vehicle_id: i16,
    period: &Period,
) -> Result<(Signals, Vec<DriveSample>), SourceError> {
    // One row before the start, the newest history plus one extra to
    // detect truncation, and the newest subsequent row for current status.
    // Keep one character beyond MAX_NUMBER_TEXT to reject long text.
    let rows = sqlx::query!(
        r#"
        SELECT f.field AS "field!",
               s.created_at AS "created_at!: jiff_sqlx::Timestamp",
               s.received_at AS "received_at!: jiff_sqlx::Timestamp",
               s.value_type AS "value_type!", s.int_value, s.float_value,
               left(s.text_value, 33) AS "text_value", s.bool_value
        FROM unnest($2::integer[]) AS f (field)
        CROSS JOIN LATERAL (
            (
                SELECT created_at, received_at, value_type, int_value, float_value, text_value, bool_value
                FROM vehicle_signal
                WHERE vehicle_id = $1 AND field = f.field AND created_at < $3
                ORDER BY created_at DESC LIMIT 1
            )
            UNION ALL
            (
                SELECT created_at, received_at, value_type, int_value, float_value, text_value, bool_value
                FROM vehicle_signal
                WHERE vehicle_id = $1 AND field = f.field AND created_at >= $3 AND created_at < $4
                ORDER BY created_at DESC LIMIT $6
            )
            UNION ALL
            (
                SELECT created_at, received_at, value_type, int_value, float_value, text_value, bool_value
                FROM vehicle_signal
                WHERE vehicle_id = $1 AND field = f.field AND created_at >= $4 AND created_at < $5
                ORDER BY created_at DESC LIMIT 1
            )
        ) AS s
        "#,
        vehicle_id,
        &FIELDS,
        period.from.to_sqlx() as _,
        period.to.to_sqlx() as _,
        period.now.to_sqlx() as _,
        i64::try_from(MAX_HISTORY + 1).map_err(|_| SourceError::Internal("history_limit"))?,
    )
    .fetch_all(conn)
    .await
    .map_err(|error| statement(&error))?;
    let samples: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                row.field,
                SignalRow {
                    times: RowTimes {
                        created_at: row.created_at.to_jiff(),
                        received_at: row.received_at.to_jiff(),
                    },
                    value: RawValue {
                        value_type: row.value_type,
                        int_value: row.int_value,
                        float_value: row.float_value,
                        text_value: row.text_value.as_deref(),
                        bool_value: row.bool_value,
                    },
                },
            )
        })
        .collect();
    let values = samples
        .iter()
        .filter(|(_, s)| (period.from..period.to).contains(&s.times.created_at))
        .filter_map(|(field, s)| journal::value(*field, s))
        .collect();
    Ok((Signals::from_rows(period, &samples), values))
}
