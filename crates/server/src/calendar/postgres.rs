//! A single read-only snapshot with the shared concurrency and time bounds.
//! Each field uses the vehicle/field/time primary key for three bounded
//! scans. A quiet period still has an as-of observation when one exists.

use jiff::SignedDuration;
use jiff_sqlx::ToSqlx;
use sqlx::{Connection, PgConnection};
use telemetry_web_domain::battery::{RawValue, RowTimes, SignalRow, VehicleCount};
use telemetry_web_domain::calendar::{FIELDS, MAX_HISTORY, Period, Signals};
use telemetry_web_domain::charge::gear_from;

use super::{CalendarFuture, CalendarSource, Request, Rows, drive, journal};
use crate::battery::postgres::{
    PostgresSource, READ_TRANSACTION, close, commit, read_events, read_header, statement,
};
use crate::battery::source::SourceError;
use crate::consumption::postgres::{read_gears, read_samples};
use crate::snapshot::postgres::read_charges;
use telemetry_web_domain::consumption::{DriveSample, MAX_DRIVE_SAMPLES, ValueField};
use telemetry_web_domain::inspection;
use telemetry_web_domain::journal::Timeline;

impl CalendarSource for PostgresSource {
    fn activity<'a>(
        &'a self,
        request: &'a Request,
        prices: bool,
    ) -> CalendarFuture<'a, super::activity::Rows> {
        Box::pin(self.read_at(async move |now| {
            let period = request.period(now)?;
            let mut conn = self.connect().await?;
            let result = read_activity(&mut conn, period, prices).await;
            close(conn, result.is_ok()).await;
            result
        }))
    }

    fn previews<'a>(
        &'a self,
        queries: &'a [drive::DriveQuery],
        _scenario: Option<&'a str>,
    ) -> CalendarFuture<'a, Vec<super::preview::RouteShape>> {
        Box::pin(self.read_at(async move |now| {
            for query in queries {
                query.bounds(now)?;
            }
            let mut conn = self.connect().await?;
            let result = read_previews(&mut conn, queries, now).await;
            close(conn, result.is_ok()).await;
            result
        }))
    }

    fn route<'a>(
        &'a self,
        query: &'a drive::DriveQuery,
        _scenario: Option<&'a str>,
    ) -> CalendarFuture<'a, super::route::DriveRoute> {
        Box::pin(self.read_at(async move |now| {
            query.bounds(now)?;
            let mut conn = self.connect().await?;
            let result = read_route(&mut conn, query, now).await;
            close(conn, result.is_ok()).await;
            result
        }))
    }

    fn tad<'a>(&'a self, request: &'a Request) -> CalendarFuture<'a, super::tad::Rows> {
        Box::pin(self.read_at(async move |now| {
            let period = request.period(now)?;
            let mut conn = self.connect().await?;
            let result = super::tad::read(&mut conn, &period).await;
            close(conn, result.is_ok()).await;
            result
        }))
    }

    fn charging<'a>(&'a self, request: &'a Request) -> CalendarFuture<'a, super::charging::Rows> {
        Box::pin(self.read_at(async move |now| {
            let period = request.period(now)?;
            let mut conn = self.connect().await?;
            let result = super::charging::read(&mut conn, &period).await;
            close(conn, result.is_ok()).await;
            result
        }))
    }

    fn since_charge<'a>(
        &'a self,
        request: &'a Request,
    ) -> CalendarFuture<'a, super::since_charge::Rows> {
        Box::pin(self.read_at(async move |now| {
            let period = request.period(now)?;
            let mut conn = self.connect().await?;
            let result = super::since_charge::read_since_charge(&mut conn, &period).await;
            close(conn, result.is_ok()).await;
            result
        }))
    }

    fn drive<'a>(
        &'a self,
        query: &'a drive::DriveQuery,
        _scenario: Option<&'a str>,
    ) -> drive::DriveFuture<'a> {
        Box::pin(self.read_at(async move |now| {
            query.bounds(now)?;
            let mut conn = self.connect().await?;
            let result = read_drive(&mut conn, query, now).await;
            close(conn, result.is_ok()).await;
            result
        }))
    }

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
    let rows = calendar_in(&mut tx, period, false).await?;
    commit(tx).await?;
    Ok(rows)
}

/// Both halves of a priced page see the same data and observation cut.
///
/// # Errors
/// A database or stored-data failure fails the page.
pub async fn read_activity(
    conn: &mut PgConnection,
    period: Period,
    prices: bool,
) -> Result<super::activity::Rows, SourceError> {
    let mut tx = conn
        .begin_with(READ_TRANSACTION)
        .await
        .map_err(|e| statement(&e))?;
    let calendar = calendar_in(&mut tx, period, true).await?;
    let charges = if prices
        && calendar
            .journal
            .items
            .iter()
            .any(|e| e.kind == telemetry_web_domain::journal::Kind::Charge)
    {
        Some(super::charging::read_in(&mut tx, &calendar.period).await?)
    } else {
        None
    };
    commit(tx).await?;
    Ok(super::activity::Rows { calendar, charges })
}

async fn calendar_in(
    conn: &mut PgConnection,
    period: Period,
    activity: bool,
) -> Result<Rows, SourceError> {
    let (vehicles, connectivity) = read_header(conn, period.now).await?;
    let VehicleCount::One(vehicle_id) = vehicles else {
        return Rows::empty(period, vehicles);
    };
    let (signals, mut values) = read_signals(conn, vehicle_id, &period, activity).await?;
    let events = read_events(conn, period.from, period.to).await?;
    let (from, to) = journal::context(&period);
    let charges = read_charges(conn, vehicle_id, from, to).await?;
    let gears = read_gears(conn, vehicle_id, gear_from(charges.before, from), to).await?;
    let mut timeline = Timeline::new(&gears, &charges, period.from, period.to, to);
    let context = if let Some((start, end)) = journal::extended_window(&timeline, &period) {
        Some(read_events(conn, start, end).await?)
    } else {
        None
    };
    if let Some((start, end)) = timeline.sample_window() {
        let tick = SignedDuration::from_micros(1);
        let last = end.min(period.now - tick);
        let mut windows = Vec::new();
        if signals.odometer_km.truncated
            || signals.energy_remaining_kwh.truncated
            || signals.soc_percent.truncated
            || signals.outside_temp_c.truncated
        {
            // A field with a cut can no longer join safely to a pre-range
            // reading. Recover the event values in one bounded, continuous read.
            values.clear();
            windows.push((start, last));
        } else {
            // Reuse the calendar samples and read only the missing edges.
            if start < period.from {
                windows.push((start, period.from - tick));
            }
            if last >= period.to {
                windows.push((period.to, last));
            }
        }
        let extra = read_samples(
            conn,
            vehicle_id,
            &windows,
            &ValueField::ALL,
            MAX_DRIVE_SAMPLES,
        )
        .await?;
        values.extend(extra.samples);
        if let Some(cut) = extra.cut_at {
            timeline.limit_values(cut);
        }
    }
    let journal = journal::derive(&period, &timeline, &values, &events, context.as_ref())?;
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
    activity: bool,
) -> Result<(Signals, Vec<DriveSample>), SourceError> {
    let mut fields = FIELDS.to_vec();
    if activity {
        fields.extend(telemetry_web_domain::calendar::activity::EXTRA_FIELDS);
    }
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
        &fields,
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

/// Read only the fields needed for one verified drive in a single snapshot.
///
/// # Errors
///
/// Returns a classified database failure or rejects a stale selection.
pub async fn read_drive(
    conn: &mut PgConnection,
    query: &drive::DriveQuery,
    now: jiff::Timestamp,
) -> Result<drive::DriveView, SourceError> {
    use telemetry_web_domain::battery::ContractViolation;
    let (from, to) = query.bounds(now)?;
    let mut tx = conn
        .begin_with(READ_TRANSACTION)
        .await
        .map_err(|error| statement(&error))?;
    let (vehicles, _) = read_header(&mut tx, now).await?;
    let vehicle_id = match vehicles {
        VehicleCount::One(id) => id,
        VehicleCount::None => return Err(SourceError::InvalidRequest),
        VehicleCount::Many => return Err(SourceError::Contract(ContractViolation::SecondVehicle)),
    };
    let start = query.start.timestamp();
    let charges = read_charges(&mut tx, vehicle_id, from, start).await?;
    let gears = read_gears(&mut tx, vehicle_id, gear_from(charges.before, from), to).await?;
    let window = inspection::Window::select(start, query.end.timestamp(), &gears)
        .ok_or(SourceError::InvalidRequest)?;
    let events = read_events(&mut tx, from, to).await?;
    let mut detail = read_history(&mut tx, vehicle_id, &inspection::FIELDS, from, to, |rows| {
        inspection::derive(window, rows)
    })
    .await?;
    commit(tx).await?;
    detail.truncated |= charges.truncated;
    drive::view(window, &detail, window.charging(&charges, &gears), &events)
}

// Keep borrowed text inside the bounded read. Both inspections use the
// same per-field row limit and SQLx statement.
pub(super) async fn read_history<T>(
    conn: &mut PgConnection,
    vehicle_id: i16,
    fields: &[i32],
    from: jiff::Timestamp,
    to: jiff::Timestamp,
    derive: impl FnOnce(&[(i32, SignalRow<'_>)]) -> T,
) -> Result<T, SourceError> {
    let rows = sqlx::query!(
        r#"
        SELECT f.field AS "field!", s.created_at AS "at!: jiff_sqlx::Timestamp",
               s.received_at AS "receipt!: jiff_sqlx::Timestamp",
               s.value_type AS "value_type!", s.int_value, s.float_value,
               left(s.text_value, 33) AS "text_value", s.bool_value
        FROM unnest($2::integer[]) AS f (field)
        CROSS JOIN LATERAL (
            SELECT created_at, received_at, value_type, int_value, float_value, text_value, bool_value
            FROM vehicle_signal
            WHERE vehicle_id = $1 AND field = f.field AND created_at >= $3 AND created_at < $4
            ORDER BY created_at LIMIT $5
        ) AS s
        "#,
        vehicle_id,
        fields,
        from.to_sqlx() as _,
        to.to_sqlx() as _,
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
                        created_at: row.at.to_jiff(),
                        received_at: row.receipt.to_jiff(),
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
    Ok(derive(&samples))
}

/// Return bounded shapes in request order from one read-only transaction.
///
/// # Errors
/// Invalid drive bounds, too many drives or a failed database read.
pub async fn read_previews(
    conn: &mut PgConnection,
    queries: &[drive::DriveQuery],
    now: jiff::Timestamp,
) -> Result<Vec<super::preview::RouteShape>, SourceError> {
    if !(1..=super::preview::MAX_DRIVES).contains(&queries.len()) {
        return Err(SourceError::InvalidRequest);
    }
    let mut tx = conn
        .begin_with(READ_TRANSACTION)
        .await
        .map_err(|e| statement(&e))?;
    let mut shapes = Vec::with_capacity(queries.len());
    for query in queries {
        let route = route_in(&mut tx, query, now).await?;
        shapes.push(super::preview::shape(&route, query));
    }
    commit(tx).await?;
    Ok(shapes)
}

/// Read positions only through the restricted function of ADR 0022.
///
/// # Errors
///
/// An invalid time range or a failed database read returns a source error.
pub async fn read_route(
    conn: &mut PgConnection,
    query: &drive::DriveQuery,
    now: jiff::Timestamp,
) -> Result<super::route::DriveRoute, SourceError> {
    query.bounds(now)?;
    let mut tx = conn
        .begin_with(READ_TRANSACTION)
        .await
        .map_err(|error| statement(&error))?;
    let result = route_in(&mut tx, query, now).await?;
    commit(tx).await?;
    Ok(result)
}

async fn route_in(
    conn: &mut PgConnection,
    query: &drive::DriveQuery,
    now: jiff::Timestamp,
) -> Result<super::route::DriveRoute, SourceError> {
    let (_, to) = query.bounds(now)?;
    let start = query.start.timestamp();
    let rows = sqlx::query!(
        r#"SELECT measured_at AS "at!: jiff_sqlx::Timestamp", latitude, longitude
           FROM drive_positions($1,$2) ORDER BY measured_at"#,
        start.to_sqlx() as _,
        query.end.timestamp().to_sqlx() as _,
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(|error| statement(&error))?;
    let events = read_events(conn, start, to).await?;
    super::route::view(
        rows.into_iter()
            .map(|r| (r.at.to_jiff(), r.latitude.zip(r.longitude))),
        &events,
    )
}
