//! Database tests of the PostgreSQL sources of the battery, consumption,
//! and snapshot views.
//!
//! Each test makes its own schema and roles with `db/roles.sql` (as the
//! production procedure does), applies `migrations/` as the migrator
//! role, writes rows as the migrator role, and reads them as the web
//! role. The tests compare the snapshot of the SQL with the reference
//! rules of `telemetry_web_domain` on the same rows, so the fake source
//! of the browser tests and production give the same view.
//!
//! The tests need `TEST_DATABASE_URL`: the owner role of the test server
//! that `scripts/test-postgres.sh` starts (`mise run test`, or CI). A
//! missing URL fails the test.

//!
//! The `cfg(test)` attribute marks the helper functions as test code for
//! the Clippy settings of `clippy.toml` (unwrap, expect, panic, print).
#![cfg(test)]

use std::future::Future;
use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx;
use sqlx::{AssertSqlSafe, Connection, PgConnection};
use telemetry_web_domain::battery::gaps::GapKind;
use telemetry_web_domain::battery::{
    ConnectivityRow, EventKind, EventRow, Field, PerField, RangeKey, RawValue, RowTimes,
    SeriesPair, SignalRow, Snapshot, VehicleCount, Window, derive_gaps, newest_connectivity,
    select_events, series_snapshot, tile_snapshot,
};
use telemetry_web_domain::snapshot::{
    NotShownReason, SnapshotField, Value as SnapshotValue, derive_view,
};
use telemetry_web_server::battery::postgres::{
    DatabaseOptions, PostgresSource, READ_TRANSACTION, read_snapshot, read_snapshot_with,
};
use telemetry_web_server::battery::source::{BatterySource, SourceError, SourceRequest};
use telemetry_web_server::snapshot::SnapshotSource;
use telemetry_web_server::snapshot::postgres::read_rows;

/// The Neon endpoints that hold production data (`STACK.md` §15).
const PRODUCTION_ENDPOINTS: [&str; 2] = ["ep-aged-bar-bgrle4tp", "ep-young-dawn-bgyaj83l"];
const ROLES_SQL: &str = include_str!("../../../db/roles.sql");
/// The migrations, in order. A new migration file joins this list.
const MIGRATIONS: [&str; 2] = [
    include_str!("../../../migrations/0001_raw_tables.sql"),
    include_str!("../../../migrations/0002_drive_positions.sql"),
];

fn test_url() -> String {
    let url = std::env::var("TEST_DATABASE_URL").expect(
        "TEST_DATABASE_URL is not set. The database tests need the test database (README.md, Verification).",
    );
    assert!(
        !PRODUCTION_ENDPOINTS
            .iter()
            .any(|endpoint| url.to_ascii_lowercase().contains(endpoint)),
        "TEST_DATABASE_URL names the production endpoint; the tests refuse it"
    );
    url
}

async fn execute(conn: &mut PgConnection, sql: &str) {
    sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
        .execute(conn)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

async fn admin() -> PgConnection {
    let options = DatabaseOptions::with_schema(&test_url(), "public").unwrap();
    let mut conn = PgConnection::connect_with(options.options()).await.unwrap();
    // The role script waits for an advisory lock that parallel tests share.
    execute(&mut conn, "SET statement_timeout = '5min'").await;
    conn
}

fn new_prefix() -> String {
    let mut bytes = [0_u8; 6];
    getrandom::fill(&mut bytes).unwrap();
    let value = bytes
        .iter()
        .fold(0_u64, |acc, byte| (acc << 8) | u64::from(*byte));
    format!("wtest_{value:012x}")
}

async fn run_roles(conn: &mut PgConnection, prefix: &str) {
    run_roles_with(conn, prefix, "").await;
}

/// Runs the role script; a non-empty `web_password` gives the web role
/// LOGIN and that password.
async fn run_roles_with(conn: &mut PgConnection, prefix: &str, web_password: &str) {
    sqlx::query(
        "SELECT set_config('telemetry.ingest_role', $1 || '_ingest', false),
                set_config('telemetry.migrator_role', $1 || '_migrator', false),
                set_config('telemetry.web_role', $1 || '_web', false),
                set_config('telemetry.schema', $1, false),
                set_config('telemetry.web_password', $2, false)",
    )
    .bind(prefix)
    .bind(web_password)
    .execute(&mut *conn)
    .await
    .unwrap();
    execute(conn, &format!("BEGIN; {ROLES_SQL}; COMMIT")).await;
}

/// The rows of one test.
#[derive(Debug, Clone, Default)]
struct Rows {
    vehicles: usize,
    signals: Vec<Signal>,
    connectivity: Vec<ConnectivityRow>,
    events: Vec<EventRow>,
}

#[derive(Debug, Clone)]
struct Signal {
    field: i32,
    created_at: Timestamp,
    value_type: i16,
    int_value: Option<i64>,
    float_value: Option<f64>,
    text_value: Option<String>,
    bool_value: Option<bool>,
    /// The JSON text of `json_value`.
    json_value: Option<String>,
    /// `latitude` and `longitude`.
    location: Option<(f64, f64)>,
}

/// A row with no value; each test sets the column of its `value_type`.
fn bare(field: i32, created_at: Timestamp, value_type: i16) -> Signal {
    Signal {
        field,
        created_at,
        value_type,
        int_value: None,
        float_value: None,
        text_value: None,
        bool_value: None,
        json_value: None,
        location: None,
    }
}

impl Signal {
    fn raw(&self) -> SignalRow<'_> {
        SignalRow {
            times: RowTimes {
                created_at: self.created_at,
                received_at: received(self.created_at),
            },
            value: RawValue {
                value_type: self.value_type,
                int_value: self.int_value,
                float_value: self.float_value,
                text_value: self.text_value.as_deref(),
                bool_value: self.bool_value,
            },
        }
    }
}

fn received(created_at: Timestamp) -> Timestamp {
    created_at + SignedDuration::from_secs(3)
}

/// Runs `body` with a migrated schema that holds `rows`, on a connection
/// that has the privileges of the web role. Cleans up in every case.
async fn with_rows<F, Fut>(rows: &Rows, body: F)
where
    F: FnOnce(PgConnection, Rows) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let prefix = new_prefix();
    let mut conn = admin().await;
    // The setup and the body run on their own tasks, so a panic becomes a
    // join error and the cleanup still runs.
    let task_rows = rows.clone();
    let task_prefix = prefix.clone();
    let mut setup_conn = admin().await;
    let outcome = tokio::spawn(async move {
        setup(&mut setup_conn, &task_prefix, &task_rows).await;
        setup_conn.close().await.ok();
    })
    .await;
    let result = match outcome {
        Ok(()) => {
            let mut reader = admin().await;
            execute(
                &mut reader,
                &format!("GRANT {prefix}_web TO CURRENT_USER WITH INHERIT FALSE, SET TRUE"),
            )
            .await;
            execute(&mut reader, &format!("SET ROLE {prefix}_web; SET search_path = {prefix}; SET statement_timeout = '10s'")).await;
            tokio::spawn(body(reader, rows.clone())).await
        }
        Err(error) => Err(error),
    };
    cleanup(&mut conn, &prefix).await;
    conn.close().await.ok();
    if let Err(error) = result {
        std::panic::resume_unwind(error.into_panic());
    }
}

#[test]
fn the_migration_list_holds_every_migration() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../migrations");
    let files = std::fs::read_dir(dir).unwrap().filter(|entry| {
        entry
            .as_ref()
            .unwrap()
            .path()
            .extension()
            .is_some_and(|ext| ext == "sql")
    });
    assert_eq!(files.count(), MIGRATIONS.len());
}

async fn setup(conn: &mut PgConnection, prefix: &str, rows: &Rows) {
    run_roles(conn, prefix).await;
    let migrator = format!("{prefix}_migrator");
    execute(
        conn,
        &format!("GRANT {migrator} TO CURRENT_USER WITH INHERIT FALSE, SET TRUE"),
    )
    .await;
    execute(
        conn,
        &format!("SET ROLE {migrator}; SET search_path = {prefix}"),
    )
    .await;
    // `ingest migrate` creates `_sqlx_migrations` before the first
    // migration, which changes its privileges; a stand-in table does here.
    execute(
        conn,
        "CREATE TABLE _sqlx_migrations (version bigint PRIMARY KEY)",
    )
    .await;
    for migration in MIGRATIONS {
        execute(conn, migration).await;
    }
    execute(conn, "RESET ROLE").await;
    // A second run grants the web role the tables that now exist.
    run_roles(conn, prefix).await;
    execute(
        conn,
        &format!("GRANT {migrator} TO CURRENT_USER WITH INHERIT FALSE, SET TRUE"),
    )
    .await;
    execute(
        conn,
        &format!("SET ROLE {migrator}; SET search_path = {prefix}"),
    )
    .await;
    let started = std::time::Instant::now();
    insert(conn, rows).await;
    eprintln!("insert: {:?}", started.elapsed());
    execute(conn, "RESET ROLE; SET search_path = public").await;
}

async fn insert(conn: &mut PgConnection, rows: &Rows) {
    let first_seen = "2026-01-01T00:00:00Z"
        .parse::<Timestamp>()
        .unwrap()
        .to_sqlx();
    for index in 0..rows.vehicles {
        sqlx::query("INSERT INTO vehicle (vin, first_seen_at) VALUES ($1, $2)")
            .bind(format!("TESTVIN000000000{index}"))
            .bind(first_seen)
            .execute(&mut *conn)
            .await
            .unwrap();
    }
    // One statement for each 10,000 rows: the challenge rows hold more
    // than 80,000 signals.
    for chunk in rows.signals.chunks(10_000) {
        let created: Vec<_> = chunk.iter().map(|s| s.created_at.to_sqlx()).collect();
        let received_at: Vec<_> = chunk
            .iter()
            .map(|s| received(s.created_at).to_sqlx())
            .collect();
        let ints: Vec<Option<i64>> = chunk.iter().map(|s| s.int_value).collect();
        let floats: Vec<Option<f64>> = chunk.iter().map(|s| s.float_value).collect();
        let fields: Vec<i32> = chunk.iter().map(|s| s.field).collect();
        let types: Vec<i16> = chunk.iter().map(|s| s.value_type).collect();
        let bools: Vec<Option<bool>> = chunk.iter().map(|s| s.bool_value).collect();
        let texts: Vec<Option<String>> = chunk.iter().map(|s| s.text_value.clone()).collect();
        let jsons: Vec<Option<String>> = chunk.iter().map(|s| s.json_value.clone()).collect();
        let latitudes: Vec<Option<f64>> = chunk.iter().map(|s| s.location.map(|l| l.0)).collect();
        let longitudes: Vec<Option<f64>> = chunk.iter().map(|s| s.location.map(|l| l.1)).collect();
        sqlx::query(
            "INSERT INTO vehicle_signal (created_at, received_at, int_value, float_value, field,
                vehicle_id, value_type, is_resend, bool_value, text_value, json_value, latitude,
                longitude)
             SELECT c, r, i, f, fi, 1, t, false, b, x, j::jsonb, la, lo
             FROM unnest($1::timestamptz[], $2::timestamptz[], $3::bigint[], $4::float8[],
                         $5::integer[], $6::smallint[], $7::boolean[], $8::text[], $9::text[],
                         $10::float8[], $11::float8[])
                  AS u (c, r, i, f, fi, t, b, x, j, la, lo)",
        )
        .bind(created)
        .bind(received_at)
        .bind(ints)
        .bind(floats)
        .bind(fields)
        .bind(types)
        .bind(bools)
        .bind(texts)
        .bind(jsons)
        .bind(latitudes)
        .bind(longitudes)
        .execute(&mut *conn)
        .await
        .unwrap();
    }
    let ids: Vec<uuid::Uuid> = rows
        .connectivity
        .iter()
        .map(|row| uuid::Uuid::from_u128(row.connection_id))
        .collect();
    let created: Vec<_> = rows
        .connectivity
        .iter()
        .map(|row| row.created_at.to_sqlx())
        .collect();
    let received_at: Vec<_> = rows
        .connectivity
        .iter()
        .map(|row| received(row.created_at).to_sqlx())
        .collect();
    let statuses: Vec<i32> = rows.connectivity.iter().map(|row| row.status).collect();
    sqlx::query(
        "INSERT INTO connectivity_event (connection_id, created_at, received_at, status,
            vehicle_id, network_interface)
         SELECT i, c, r, s, 1, 'wifi'
         FROM unnest($1::uuid[], $2::timestamptz[], $3::timestamptz[], $4::integer[]) AS u (i, c, r, s)",
    )
    .bind(ids)
    .bind(created)
    .bind(received_at)
    .bind(statuses)
    .execute(&mut *conn)
    .await
    .unwrap();
    insert_events(conn, &rows.events).await;
}

async fn insert_events(conn: &mut PgConnection, events: &[EventRow]) {
    sqlx::query(
        "INSERT INTO ingest_event (run_id, occurred_at, kind, reason, dropped_count,
            first_received_at, last_received_at)
         SELECT * FROM unnest($1::uuid[], $2::timestamptz[], $3::text[], $4::text[],
                              $5::bigint[], $6::timestamptz[], $7::timestamptz[])",
    )
    .bind(
        events
            .iter()
            .map(|event| uuid::Uuid::from_u128(event.run_id))
            .collect::<Vec<_>>(),
    )
    .bind(
        events
            .iter()
            .map(|event| event.occurred_at.to_sqlx())
            .collect::<Vec<_>>(),
    )
    .bind(
        events
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
    )
    .bind(
        events
            .iter()
            .map(|event| event.reason.clone())
            .collect::<Vec<_>>(),
    )
    .bind(
        events
            .iter()
            .map(|event| event.dropped_count)
            .collect::<Vec<_>>(),
    )
    .bind(
        events
            .iter()
            .map(|event| event.first_received_at.map(ToSqlx::to_sqlx))
            .collect::<Vec<_>>(),
    )
    .bind(
        events
            .iter()
            .map(|event| event.last_received_at.map(ToSqlx::to_sqlx))
            .collect::<Vec<_>>(),
    )
    .execute(&mut *conn)
    .await
    .unwrap();
}

async fn cleanup(conn: &mut PgConnection, prefix: &str) {
    execute(conn, "RESET ROLE").await;
    execute(conn, "SELECT pg_advisory_lock(hashtext('telemetry.roles'))").await;
    // The migrator owns the schema and every table; dropping its objects
    // first removes the privileges of the other roles on them.
    for suffix in ["migrator", "ingest", "web"] {
        let role = format!("{prefix}_{suffix}");
        for sql in [
            format!("GRANT {role} TO CURRENT_USER WITH INHERIT FALSE, SET TRUE"),
            format!("SET ROLE {role}"),
            format!("DROP OWNED BY {role} CASCADE"),
            "RESET ROLE".to_owned(),
            format!(
                "DO $$ BEGIN EXECUTE format('REVOKE ALL ON DATABASE %I FROM {role}', current_database()); END $$"
            ),
            format!("DROP ROLE IF EXISTS {role}"),
        ] {
            if let Err(error) = sqlx::raw_sql(AssertSqlSafe(sql.clone()))
                .execute(&mut *conn)
                .await
            {
                eprintln!("cleanup step failed: {sql}: {error}");
            }
        }
    }
    execute(
        conn,
        "SELECT pg_advisory_unlock(hashtext('telemetry.roles'))",
    )
    .await;
    execute(conn, &format!("DROP SCHEMA IF EXISTS {prefix} CASCADE")).await;
    let left: Vec<String> =
        sqlx::query_scalar("SELECT rolname::text FROM pg_roles WHERE rolname LIKE $1 || '%'")
            .bind(prefix)
            .fetch_all(&mut *conn)
            .await
            .unwrap();
    assert!(left.is_empty(), "cleanup left roles: {left:?}");
}

/// The snapshot of the reference rules for the same rows.
fn expected(rows: &Rows, window: Window) -> Snapshot {
    let vehicles = match rows.vehicles {
        0 => VehicleCount::None,
        1 => VehicleCount::One(1),
        _ => VehicleCount::Many,
    };
    if rows.vehicles != 1 {
        return Snapshot {
            window,
            vehicles,
            tiles: PerField::default(),
            series: SeriesPair::default(),
            events: telemetry_web_domain::battery::EventSnapshot::default(),
            connectivity: None,
        };
    }
    let of = |field: Field| -> Vec<SignalRow<'_>> {
        rows.signals
            .iter()
            .filter(|signal| signal.field == field.number())
            .map(Signal::raw)
            .collect()
    };
    let mut tiles = PerField::default();
    for field in Field::ALL {
        *tiles.get_mut(field) = tile_snapshot(&window, &of(field));
    }
    let events = select_events(&window, &rows.events);
    Snapshot {
        window,
        vehicles,
        tiles,
        series: SeriesPair {
            soc: series_snapshot(&window, &of(Field::Soc)).unwrap(),
            nominal_full_pack_energy: series_snapshot(&window, &of(Field::NominalFullPackEnergy))
                .unwrap(),
        },
        connectivity: newest_connectivity(&rows.connectivity, window.to()),
        events,
    }
}

const NOW: &str = "2026-11-27T12:00:00Z";

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn float(field: Field, created_at: Timestamp, value: f64) -> Signal {
    Signal {
        float_value: Some(value),
        ..bare(field.number(), created_at, 5)
    }
}

/// A row of the invalid marker (10) or a boolean (6).
fn other(field: Field, created_at: Timestamp, value_type: i16) -> Signal {
    Signal {
        value_type,
        float_value: None,
        bool_value: Some(true),
        ..float(field, created_at, 0.0)
    }
}

// The run ids of the challenge rows do not follow the start order (R1, R2,
// R3 start in this order; their ids sort as R2, R3, R1).
const R1: u128 = 0x9a1;
const R2: u128 = 0x172;
const R3: u128 = 0x553;

#[expect(
    clippy::too_many_lines,
    reason = "one list of challenge rows reads better than parts in several helpers"
)]
/// Rows with every value form, bucket edges, rows outside the window,
/// gaps, and many short connections.
fn challenge_rows() -> Rows {
    let now = at(NOW);
    let mut signals = Vec::new();
    // Soc every 7 minutes for 400 days, so every range has rows at its
    // start, inside, and at its end.
    for step in 1..(400 * 24 * 60 / 7) {
        let created = now - SignedDuration::from_mins(7 * step) - SignedDuration::from_micros(step);
        let value = 50.0 + f64::from(i32::try_from(step % 50).unwrap()) * 0.5;
        signals.push(float(Field::Soc, created, value));
    }
    // A row exactly at a bucket start and one at the window end.
    signals.push(float(Field::Soc, at("2026-11-27T11:00:00.5Z"), 12.25));
    signals.push(float(Field::Soc, now, 99.0));
    // The other value forms of Soc.
    let forms = [
        (
            at("2026-11-27T10:00:30Z"),
            1,
            None,
            None,
            Some("61.5"),
            None,
        ),
        (
            at("2026-11-27T10:07:30Z"),
            1,
            None,
            None,
            Some("1234567890.1234567890123"),
            None,
        ),
        (
            at("2026-11-27T10:01:30Z"),
            1,
            None,
            None,
            Some("-0012.50"),
            None,
        ),
        (at("2026-11-27T10:02:30Z"), 1, None, None, Some("1e5"), None),
        (at("2026-11-27T10:03:30Z"), 1, None, None, Some("5\n"), None),
        (at("2026-11-27T10:04:30Z"), 1, None, None, Some(" 5"), None),
        (at("2026-11-27T10:05:30Z"), 1, None, None, Some("NaN"), None),
        (
            at("2026-11-27T10:06:30Z"),
            1,
            None,
            None,
            Some("123456789012345678901234567890123"),
            None,
        ),
        (at("2026-11-27T10:08:30Z"), 2, Some(62), None, None, None),
        (
            at("2026-11-27T10:09:30Z"),
            3,
            Some(9_007_199_254_740_993),
            None,
            None,
            None,
        ),
        (
            at("2026-11-27T10:10:30Z"),
            3,
            Some(-9_007_199_254_740_992),
            None,
            None,
            None,
        ),
        (
            at("2026-11-27T10:11:30Z"),
            5,
            None,
            Some(f64::NAN),
            None,
            None,
        ),
        (
            at("2026-11-27T10:12:30Z"),
            5,
            None,
            Some(f64::INFINITY),
            None,
            None,
        ),
        (
            at("2026-11-27T10:13:30Z"),
            4,
            None,
            Some(f64::NEG_INFINITY),
            None,
            None,
        ),
        (at("2026-11-27T10:14:30Z"), 10, None, None, None, Some(true)),
        (at("2026-11-27T10:15:30Z"), 6, None, None, None, Some(false)),
        (at("2026-11-27T10:16:30Z"), 8, Some(3), None, None, None),
    ];
    for (created, value_type, int_value, float_value, text_value, bool_value) in forms {
        signals.push(Signal {
            int_value,
            float_value,
            text_value: text_value.map(str::to_owned),
            bool_value,
            ..bare(Field::Soc.number(), created, value_type)
        });
    }
    // The capacity: one value long before every range, a few in the
    // year, the invalid marker as the newest row.
    for (created, value) in [
        (at("2024-01-01T00:00:00Z"), 80.0),
        (at("2026-03-01T00:00:00Z"), 79.2),
        (at("2026-11-01T00:00:00Z"), 78.9),
        (at("2026-11-27T09:00:00Z"), 78.8),
    ] {
        signals.push(float(Field::NominalFullPackEnergy, created, value));
    }
    signals.push(other(
        Field::NominalFullPackEnergy,
        at("2026-11-27T11:30:00Z"),
        10,
    ));
    signals.push(float(
        Field::EnergyRemaining,
        at("2026-11-27T11:40:00Z"),
        41.5,
    ));
    signals.push(other(Field::OutsideTemp, at("2026-11-27T11:41:00Z"), 10));
    // Another field: never read.
    signals.push(float(Field::Soc, at("2026-11-27T11:42:00Z"), 1.0));
    signals.last_mut().unwrap().field = 42;

    let mut connectivity = Vec::new();
    for index in 0..250_u128 {
        let start = at("2026-11-27T08:00:00Z")
            + SignedDuration::from_secs(i64::try_from(index).unwrap() * 50);
        connectivity.push(ConnectivityRow {
            connection_id: index + 1,
            created_at: start,
            status: 1,
        });
        let end = start + SignedDuration::from_secs(20);
        connectivity.push(ConnectivityRow {
            connection_id: index + 1,
            created_at: end,
            status: 2,
        });
    }
    connectivity.push(ConnectivityRow {
        connection_id: 999,
        created_at: at("2026-11-27T11:58:00Z"),
        status: 1,
    });
    // A row at the same instant with a lower connection id, another
    // status, and a row at the window end: the newest fact stays the row
    // 999.
    // One connection with CONNECTED and DISCONNECTED at one instant,
    // before the newest fact: not the fact.
    for status in [1, 2] {
        connectivity.push(ConnectivityRow {
            connection_id: 997,
            created_at: at("2026-11-27T11:57:00Z"),
            status,
        });
    }
    connectivity.push(ConnectivityRow {
        connection_id: 998,
        created_at: at("2026-11-27T11:58:00Z"),
        status: 2,
    });
    connectivity.push(ConnectivityRow {
        connection_id: 1_000,
        created_at: at("2026-11-27T11:59:00Z"),
        status: 0,
    });
    connectivity.push(ConnectivityRow {
        connection_id: 1_001,
        created_at: at(NOW),
        status: 2,
    });

    let event = |run_id: u128, occurred: &str, kind: EventKind, reason: Option<&str>| EventRow {
        run_id,
        occurred_at: at(occurred),
        kind,
        reason: reason.map(str::to_owned),
        dropped_count: None,
        first_received_at: None,
        last_received_at: None,
    };
    let lost =
        |run_id: u128, kind: EventKind, reason: Option<&str>, first: &str, last: &str| EventRow {
            dropped_count: Some(12),
            first_received_at: Some(at(first)),
            last_received_at: Some(at(last)),
            ..event(run_id, last, kind, reason)
        };
    let mut events = vec![
        event(R1, "2025-10-01T08:00:00Z", EventKind::Started, None),
        event(R2, "2026-11-20T08:00:00Z", EventKind::Started, None),
        event(R3, "2026-11-27T07:00:00Z", EventKind::Started, None),
        // Two starts at one instant: the run id orders them.
        event(R1, "2026-11-27T07:00:00Z", EventKind::Started, None),
        // A start at the window end: in no range.
        event(R2, NOW, EventKind::Started, None),
        event(
            R2,
            "2026-11-27T07:00:07Z",
            EventKind::Stopped,
            Some("SIGTERM"),
        ),
        event(
            R3,
            "2026-11-27T09:00:00Z",
            EventKind::GateClosed,
            Some("child_not_running"),
        ),
        event(
            R3,
            "2026-11-27T09:00:00.000001Z",
            EventKind::ChildExited,
            Some("exit code 1"),
        ),
    ];
    events.extend([
        lost(
            R3,
            EventKind::RecordsDropped,
            Some("queue_full"),
            "2026-11-27T10:00:00Z",
            "2026-11-27T10:05:00Z",
        ),
        lost(
            R2,
            EventKind::RecordsDropped,
            Some("database_refused"),
            "2026-11-27T10:00:00Z",
            "2026-11-27T10:05:00Z",
        ),
        lost(
            R3,
            EventKind::ZmqShortfall,
            None,
            "2026-11-27T11:00:00Z",
            "2026-11-27T11:00:30Z",
        ),
        // No recorded loss: refused connections, and a reason that this
        // version does not know.
        lost(
            R3,
            EventKind::GateFull,
            None,
            "2026-11-27T11:10:00Z",
            "2026-11-27T11:10:30Z",
        ),
        lost(
            R3,
            EventKind::RecordsDropped,
            Some("new_reason"),
            "2026-11-27T11:20:00Z",
            "2026-11-27T11:20:30Z",
        ),
        // Starts one microsecond before the window end: in every range;
        // starts at the window end: in none.
        lost(
            R1,
            EventKind::ZmqShortfall,
            None,
            "2026-11-27T11:59:59.999999Z",
            "2026-11-27T11:59:59.999999Z",
        ),
        lost(
            R2,
            EventKind::ZmqShortfall,
            None,
            "2026-11-27T12:00:00Z",
            "2026-11-27T12:00:00Z",
        ),
    ]);
    let mut rows = Rows {
        vehicles: 1,
        signals,
        connectivity,
        events,
    };
    edge_rows(&mut rows);
    rows
}

/// Rows at the edges of the SQL bounds, for each range: signals exactly
/// at the window start and one microsecond before and after it, unusable
/// rows as the nearest candidates of the carry-in and the first value,
/// loss rows whose interval ends at the window start or one microsecond
/// before it, and starts at the window start or one microsecond before it.
fn edge_rows(rows: &mut Rows) {
    let tick = SignedDuration::from_micros(1);
    let minute = SignedDuration::from_mins(1);
    for (index, key) in RangeKey::ALL.into_iter().enumerate() {
        let from = Window::ending_at(key, at(NOW)).unwrap().from();
        let value = 70.0 + f64::from(u8::try_from(index).unwrap());
        for created in [from - tick, from, from + tick] {
            rows.signals.push(float(Field::Soc, created, value));
        }
        // The capacity: an unusable row is the newest row before the
        // start and the first row in the range.
        rows.signals
            .push(float(Field::NominalFullPackEnergy, from - minute, value));
        rows.signals
            .push(other(Field::NominalFullPackEnergy, from - tick, 10));
        rows.signals
            .push(other(Field::NominalFullPackEnergy, from, 10));
        rows.signals.push(float(
            Field::NominalFullPackEnergy,
            from + minute,
            value + 0.5,
        ));
        let run = 0x0e0 + u128::try_from(index).unwrap();
        for last in [from - tick, from] {
            rows.events.push(EventRow {
                run_id: run,
                occurred_at: last + tick,
                kind: EventKind::RecordsDropped,
                reason: Some("queue_full".to_owned()),
                dropped_count: Some(2),
                first_received_at: Some(last - minute),
                last_received_at: Some(last),
            });
            rows.events.push(EventRow {
                run_id: run,
                occurred_at: last,
                kind: EventKind::Started,
                reason: None,
                dropped_count: None,
                first_received_at: None,
                last_received_at: None,
            });
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sql_equals_the_reference_rules_for_every_range() {
    let rows = challenge_rows();
    with_rows(&rows, async move |mut conn: PgConnection, rows: Rows| {
        for key in RangeKey::ALL {
            let window = Window::ending_at(key, at(NOW)).unwrap();
            let started = std::time::Instant::now();
            let snapshot = read_snapshot(&mut conn, window).await.unwrap();
            eprintln!("read {key:?}: {:?}", started.elapsed());
            assert_eq!(snapshot, expected(&rows, window), "{key:?}");
        }
        // The rows exercise each rule; the values are written out.
        let window = Window::ending_at(RangeKey::Day, at(NOW)).unwrap();
        let snapshot = read_snapshot(&mut conn, window).await.unwrap();
        assert_eq!(snapshot.series.soc.excluded.invalid_marker, 1);
        assert_eq!(snapshot.series.soc.excluded.not_numeric, 11);
        assert_eq!(
            snapshot.connectivity,
            Some(ConnectivityRow {
                connection_id: 999,
                created_at: at("2026-11-27T11:58:00Z"),
                status: 1,
            })
        );
        assert_eq!(
            snapshot.events.restarts.items,
            [
                window.from(),
                at("2026-11-27T07:00:00Z"),
                at("2026-11-27T07:00:00Z")
            ]
        );
        let gaps = derive_gaps(&snapshot.events.losses).unwrap();
        assert!(!gaps.truncated);
        assert_eq!(
            gaps.items
                .iter()
                .map(|gap| (gap.kind, gap.from, gap.to))
                .collect::<Vec<_>>(),
            [
                (
                    GapKind::QueueFull,
                    window.from() - SignedDuration::from_mins(1),
                    window.from()
                ),
                (
                    GapKind::DatabaseRefused,
                    at("2026-11-27T10:00:00Z"),
                    at("2026-11-27T10:05:00Z")
                ),
                (
                    GapKind::QueueFull,
                    at("2026-11-27T10:00:00Z"),
                    at("2026-11-27T10:05:00Z")
                ),
                (
                    GapKind::ZmqShortfall,
                    at("2026-11-27T11:00:00Z"),
                    at("2026-11-27T11:00:30Z")
                ),
                (
                    GapKind::ZmqShortfall,
                    at("2026-11-27T11:59:59.999999Z"),
                    at("2026-11-27T11:59:59.999999Z")
                ),
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_vehicle_and_two_vehicles_read_as_the_reference_rules() {
    for vehicles in [0, 2] {
        let rows = Rows {
            vehicles,
            ..Rows::default()
        };
        with_rows(&rows, async move |mut conn: PgConnection, rows: Rows| {
            let window = Window::ending_at(RangeKey::Week, at(NOW)).unwrap();
            assert_eq!(
                read_snapshot(&mut conn, window).await.unwrap(),
                expected(&rows, window)
            );
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_vehicle_reads_as_the_reference_rules() {
    let rows = Rows {
        vehicles: 1,
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, rows: Rows| {
        let window = Window::ending_at(RangeKey::Year, at(NOW)).unwrap();
        assert_eq!(
            read_snapshot(&mut conn, window).await.unwrap(),
            expected(&rows, window)
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_read_transaction_is_one_read_only_snapshot() {
    let rows = Rows {
        vehicles: 1,
        signals: vec![float(Field::Soc, at("2026-11-27T10:00:00Z"), 50.0)],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, rows: Rows| {
        // The transaction of a read: repeatable read, read only. A write in
        // it fails with 25006 before the privilege check.
        execute(&mut conn, READ_TRANSACTION).await;
        let settings: (String, String) = sqlx::query_as(
            "SELECT current_setting('transaction_isolation'), current_setting('transaction_read_only')",
        )
        .fetch_one(&mut conn)
        .await
        .unwrap();
        assert_eq!(settings, ("repeatable read".to_owned(), "on".to_owned()));
        let error = sqlx::query("DELETE FROM ingest_event")
            .execute(&mut conn)
            .await
            .unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("25006")
        );
        execute(&mut conn, "ROLLBACK").await;

        // A write that commits after the first statement of the read is
        // not in the snapshot of the later statements.
        let schema: String = sqlx::query_scalar("SELECT current_setting('search_path')")
            .fetch_one(&mut conn)
            .await
            .unwrap();
        let window = Window::ending_at(RangeKey::Day, at(NOW)).unwrap();
        let snapshot = read_snapshot_with(&mut conn, window, async || {
            let mut writer = admin().await;
            execute(
                &mut writer,
                &format!(
                    "SET ROLE {schema}_migrator; SET search_path = {schema};
                     INSERT INTO vehicle_signal (created_at, received_at, float_value, field,
                         vehicle_id, value_type, is_resend)
                     VALUES ('2026-11-27T11:00:00Z', '2026-11-27T11:00:03Z', 60, 8, 1, 5, false);
                     INSERT INTO connectivity_event (connection_id, created_at, received_at,
                         status, vehicle_id, network_interface)
                     VALUES (gen_random_uuid(), '2026-11-27T11:00:00Z', '2026-11-27T11:00:01Z',
                         1, 1, 'wifi')"
                ),
            )
            .await;
            writer.close().await.ok();
        })
        .await
        .unwrap();
        assert_eq!(snapshot, expected(&rows, window));
        // A new read sees the write.
        assert_ne!(read_snapshot(&mut conn, window).await.unwrap(), snapshot);
    })
    .await;
}

/// The URL of `TEST_DATABASE_URL` with another user and password.
fn url_for(user: &str, password: &str) -> String {
    let url = test_url();
    let (scheme, rest) = url.split_once("://").unwrap();
    let host = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
    format!("{scheme}://{user}:{password}@{host}")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_source_reads_as_the_web_role_over_its_own_login() {
    let rows = Rows {
        vehicles: 1,
        signals: vec![float(Field::Soc, at("2026-11-27T10:00:00Z"), 50.0)],
        // One connection with CONNECTED and DISCONNECTED at one instant:
        // the fact is DISCONNECTED (the status orders them).
        connectivity: [1, 2]
            .into_iter()
            .map(|status| ConnectivityRow {
                connection_id: 7,
                created_at: at("2026-11-27T10:00:00Z"),
                status,
            })
            .collect(),
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, rows: Rows| {
        let schema: String = sqlx::query_scalar("SELECT current_setting('search_path')")
            .fetch_one(&mut conn)
            .await
            .unwrap();
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).unwrap();
        let password = bytes
            .iter()
            .fold(String::new(), |text, byte| text + &format!("{byte:02x}"));
        let mut owner = admin().await;
        run_roles_with(&mut owner, &schema, &password).await;
        owner.close().await.ok();
        let options =
            DatabaseOptions::with_schema(&url_for(&format!("{schema}_web"), &password), &schema)
                .unwrap();
        let source = PostgresSource::with_clock(options, Arc::new(|| at(NOW)));
        let request = SourceRequest {
            key: RangeKey::Day,
            scenario: None,
        };
        let window = Window::ending_at(RangeKey::Day, at(NOW)).unwrap();
        let snapshot = source.snapshot(&request).await.unwrap();
        assert_eq!(snapshot, expected(&rows, window));
        assert_eq!(
            snapshot.connectivity,
            Some(ConnectivityRow {
                connection_id: 7,
                created_at: at("2026-11-27T10:00:00Z"),
                status: 2,
            })
        );
        // The snapshot read of the same source, over the same login.
        let snapshot_rows = source.snapshot_rows(None).await.unwrap();
        assert_eq!(snapshot_rows.vehicles, VehicleCount::One(1));
        let fields: Vec<i32> = snapshot_rows.signals.iter().map(|row| row.field).collect();
        assert_eq!(fields, [SnapshotField::Soc.number()]);
    })
    .await;
}

/// The limits: 502 losses and 501 starts in the range give 500 of each
/// and the mark that the limit cut the list; the cut keeps the oldest.
/// The losses 499 to 502 share their times. The SQL reads 501 rows, so
/// its order by run id decides which rows reach the cut, and the order of
/// the reference rules (run id, then kind) decides items 499 and 500. A
/// tie of kinds within one run cannot change the result of the SQL cut:
/// both rows of that run are among the 501 rows.
#[tokio::test(flavor = "multi_thread")]
async fn a_limit_cuts_the_lists_and_says_so() {
    let start = at("2026-11-27T00:00:00Z");
    let loss = |run_id: u128, kind: EventKind, time: Timestamp| EventRow {
        run_id,
        occurred_at: time,
        kind,
        reason: (kind == EventKind::RecordsDropped).then(|| "queue_full".to_owned()),
        dropped_count: Some(1),
        first_received_at: Some(time),
        last_received_at: Some(time),
    };
    let mut events = Vec::new();
    for index in 0..=500_i64 {
        let time = start + SignedDuration::from_secs(index);
        if index < 498 {
            events.push(loss(7, EventKind::ZmqShortfall, time));
        }
        events.push(EventRow {
            run_id: 8,
            occurred_at: time,
            kind: EventKind::Started,
            reason: None,
            dropped_count: None,
            first_received_at: None,
            last_received_at: None,
        });
    }
    let tie = start + SignedDuration::from_secs(498);
    events.extend([
        loss(0x30, EventKind::ZmqShortfall, tie),
        loss(0x20, EventKind::ZmqShortfall, tie),
        loss(0x10, EventKind::ZmqShortfall, tie),
        loss(0x10, EventKind::RecordsDropped, tie),
    ]);
    let rows = Rows {
        vehicles: 1,
        signals: vec![float(Field::Soc, at("2026-11-27T10:00:00Z"), 50.0)],
        events,
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, rows: Rows| {
        let window = Window::ending_at(RangeKey::Day, at(NOW)).unwrap();
        let snapshot = read_snapshot(&mut conn, window).await.unwrap();
        assert_eq!(snapshot, expected(&rows, window));
        let losses = &snapshot.events.losses;
        assert_eq!(losses.items.len(), 500);
        assert!(losses.truncated);
        assert_eq!(losses.items[0].first_received_at, Some(start));
        // Items 499 and 500: run 0x10 `records_dropped`, then run 0x10
        // `zmq_shortfall`; runs 0x20 and 0x30 are cut.
        let tail: Vec<(u128, EventKind)> = losses.items[498..]
            .iter()
            .map(|row| (row.run_id, row.kind))
            .collect();
        assert_eq!(
            tail,
            [
                (0x10, EventKind::RecordsDropped),
                (0x10, EventKind::ZmqShortfall)
            ]
        );
        assert_eq!(snapshot.events.restarts.items.len(), 500);
        assert!(snapshot.events.restarts.truncated);
        assert_eq!(snapshot.events.restarts.items[0], start);
        // At the limit, no cut: a window that starts one second after the
        // first start holds 500 starts, and one that starts two seconds
        // after the first loss holds 500 losses.
        let later = |seconds| {
            Window::ending_at(
                RangeKey::Day,
                start + SignedDuration::from_hours(24) + SignedDuration::from_secs(seconds),
            )
            .unwrap()
        };
        let snapshot = read_snapshot(&mut conn, later(1)).await.unwrap();
        assert_eq!(snapshot, expected(&rows, later(1)));
        assert_eq!(snapshot.events.restarts.items.len(), 500);
        assert!(!snapshot.events.restarts.truncated);
        let snapshot = read_snapshot(&mut conn, later(2)).await.unwrap();
        assert_eq!(snapshot, expected(&rows, later(2)));
        assert_eq!(snapshot.events.losses.items.len(), 500);
        assert!(!snapshot.events.losses.truncated);
    })
    .await;
}

/// Removes the schemas and roles of earlier runs that a failed cleanup
/// left. Run it on request only: `TEST_SWEEP=1`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "manual cleanup of the test branch"]
async fn sweep_left_prefixes() {
    let mut conn = admin().await;
    let prefixes: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT substring(rolname from '^(wtest_[0-9a-f]{12})_') FROM pg_roles WHERE rolname LIKE 'wtest\\_%'",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    for prefix in prefixes {
        cleanup(&mut conn, &prefix).await;
    }
}

#[tokio::test]
async fn an_unreachable_database_is_unavailable_not_empty() {
    // Port 1 on the loopback interface refuses the connection at once.
    let options =
        DatabaseOptions::from_url("postgresql://telemetry_web:x@127.0.0.1:1/neondb").unwrap();
    let source = PostgresSource::with_clock(options, Arc::new(|| at(NOW)));
    let request = SourceRequest {
        key: RangeKey::Day,
        scenario: None,
    };
    let error = source.snapshot(&request).await.unwrap_err();
    assert!(matches!(error, SourceError::Unavailable(_)), "{error:?}");
}

/// A Gear, Odometer, `EnergyRemaining`, `OutsideTemp`, or `VehicleSpeed`
/// row of the consumption tests.
fn row(field: i32, created_at: &str, value_type: i16, value: f64) -> Signal {
    bare(field, at(created_at), value_type).with_value(value)
}

impl Signal {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the test passes whole numbers for the integer types"
    )]
    fn with_value(mut self, value: f64) -> Self {
        match self.value_type {
            4 | 5 => self.float_value = Some(value),
            1 => self.text_value = Some(value.to_string()),
            6 | 10 => self.bool_value = Some(true),
            _ => self.int_value = Some(value as i64),
        }
        self
    }
}

/// The SQL of the consumption view selects the rows of the rules of
/// `telemetry_web_domain::consumption`, as the web role, on boundary rows:
/// a drive across the range start, invalid Gear readings, samples exactly
/// at the drive ends and just after, a text value, a value row of another
/// field, and an ongoing drive at the range end.
#[tokio::test(flavor = "multi_thread")]
async fn the_consumption_read_selects_the_rows_of_the_drive_rules() {
    use telemetry_web_domain::consumption::derive_view;
    use telemetry_web_server::consumption::postgres::read_consumption;
    // The window of the week that ends at NOW starts at 2026-11-20T12:00Z.
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            // The newest reading before the range is D: the drive that
            // ends at 12:10 in the range is left out.
            row(10, "2026-11-20T11:50:00Z", 9, 5.0),
            row(10, "2026-11-20T12:10:00Z", 9, 2.0),
            row(5, "2026-11-20T12:05:00Z", 5, 1.0),
            // Drive 1: D at 08:00, invalid readings, P at 08:30.
            row(10, "2026-11-25T08:00:00Z", 9, 5.0),
            row(10, "2026-11-25T08:10:00Z", 10, 0.0),
            row(10, "2026-11-25T08:11:00Z", 9, 1.0),
            row(10, "2026-11-25T08:12:00Z", 9, 6.0),
            row(10, "2026-11-25T08:30:00Z", 9, 2.0),
            // Values at the exact ends count; one after the end does not.
            row(5, "2026-11-25T08:00:00Z", 5, 100.0),
            row(5, "2026-11-25T08:30:00Z", 1, 112.5),
            row(5, "2026-11-25T08:30:00.000001Z", 5, 999.0),
            // The lookback: the newest sample within one hour before the
            // start is the start value; an older one is not read.
            row(158, "2026-11-25T07:50:00Z", 5, 61.0),
            row(5, "2026-11-25T06:59:59Z", 5, 50.0),
            row(158, "2026-11-25T08:00:30Z", 5, 60.0),
            row(158, "2026-11-25T08:15:00Z", 10, 0.0),
            row(158, "2026-11-25T08:30:00Z", 5, 56.0),
            row(86, "2026-11-25T08:05:00Z", 5, -3.0),
            row(86, "2026-11-25T08:10:00Z", 5, -1.0),
            // A field that the view does not read.
            row(4, "2026-11-25T08:20:00Z", 5, 80.0),
            // An ongoing drive at the range end.
            row(10, "2026-11-27T11:55:00Z", 9, 4.0),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _rows: Rows| {
        let window = Window::ending_at(RangeKey::Week, at(NOW)).unwrap();
        let snapshot = read_consumption(&mut conn, window).await.unwrap();
        assert!(!snapshot.gears.truncated);
        assert_eq!(snapshot.gears.readings.len(), 4);
        assert_eq!(snapshot.samples.samples.len(), 7);
        let view = derive_view(&snapshot).unwrap();
        let starts: Vec<_> = view.drives.iter().map(|d| d.start).collect();
        assert_eq!(
            starts,
            [at("2026-11-27T11:55:00Z"), at("2026-11-25T08:00:00Z")]
        );
        let drive = view.drives[1];
        assert_eq!(drive.end, Some(at("2026-11-25T08:30:00Z")));
        assert_eq!(drive.distance_mi, Some(12.5));
        assert_eq!(drive.energy_kwh, Some(5.0));
        assert_eq!(drive.mean_outside_temp_c, Some(-2.0));
        assert_eq!(view.drives[0].end, None);
        assert_eq!(view.totals.drives, 1);
    })
    .await;
}

/// A recorded loss that meets a drive marks it, and the response has the
/// status of the battery view, from the same statements.
#[tokio::test(flavor = "multi_thread")]
async fn the_consumption_read_marks_a_drive_with_a_recorded_loss() {
    use telemetry_web_domain::battery::Freshness;
    use telemetry_web_domain::consumption::derive_view;
    use telemetry_web_server::consumption::postgres::read_consumption;
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(10, "2026-11-27T08:00:00Z", 9, 5.0),
            row(10, "2026-11-27T08:30:00Z", 9, 2.0),
            row(5, "2026-11-27T08:00:00Z", 5, 100.0),
            row(5, "2026-11-27T08:30:00Z", 5, 110.0),
            row(158, "2026-11-27T08:00:00Z", 5, 60.0),
            row(158, "2026-11-27T08:30:00Z", 5, 57.0),
        ],
        connectivity: vec![ConnectivityRow {
            connection_id: 0x77,
            created_at: at("2026-11-27T07:59:00Z"),
            status: 2,
        }],
        events: vec![EventRow {
            run_id: 0x91,
            occurred_at: at("2026-11-27T08:20:00Z"),
            kind: EventKind::RecordsDropped,
            reason: Some("queue_full".to_owned()),
            dropped_count: Some(4),
            first_received_at: Some(at("2026-11-27T08:10:00Z")),
            last_received_at: Some(at("2026-11-27T08:11:00Z")),
        }],
    };
    with_rows(&rows, async move |mut conn: PgConnection, _rows: Rows| {
        let window = Window::ending_at(RangeKey::Day, at(NOW)).unwrap();
        let view = derive_view(&read_consumption(&mut conn, window).await.unwrap()).unwrap();
        assert_eq!(view.gaps.items.len(), 1);
        assert!(view.drives[0].data_loss);
        assert_eq!(view.drives[0].distance_mi, Some(10.0));
        assert_eq!(view.totals.with_data_loss, 1);
        let status = view.status.unwrap();
        assert_eq!(status.latest_data_at, at("2026-11-27T08:30:00Z"));
        assert_eq!(status.freshness, Freshness::NotExpected);
    })
    .await;
}

/// The production state today: one vehicle, a P reading and an invalid
/// Gear reading, and no drive. The second statement gets empty arrays.
#[tokio::test(flavor = "multi_thread")]
async fn the_consumption_read_without_a_drive_gives_no_drive() {
    use telemetry_web_domain::consumption::derive_view;
    use telemetry_web_server::consumption::postgres::read_consumption;
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(10, "2026-11-27T08:00:00Z", 9, 2.0),
            row(10, "2026-11-27T09:00:00Z", 10, 0.0),
            row(5, "2026-11-27T08:00:00Z", 5, 1000.0),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _rows: Rows| {
        let window = Window::ending_at(RangeKey::Day, at(NOW)).unwrap();
        let snapshot = read_consumption(&mut conn, window).await.unwrap();
        assert_eq!(snapshot.gears.readings.len(), 1);
        assert_eq!(snapshot.samples.samples, Vec::new());
        let view = derive_view(&snapshot).unwrap();
        assert_eq!(view.drives, Vec::new());
        assert_eq!(view.totals.drives, 0);
    })
    .await;
}

/// No vehicle reads as no drive; two vehicles are a contract violation.
#[tokio::test(flavor = "multi_thread")]
async fn the_consumption_read_of_no_vehicle_and_two_vehicles() {
    use telemetry_web_domain::consumption::derive_view;
    use telemetry_web_server::consumption::postgres::read_consumption;
    for (vehicles, drives) in [(0, Some(0)), (2, None)] {
        let rows = Rows {
            vehicles,
            ..Rows::default()
        };
        with_rows(&rows, async move |mut conn: PgConnection, _rows: Rows| {
            let window = Window::ending_at(RangeKey::Day, at(NOW)).unwrap();
            let snapshot = read_consumption(&mut conn, window).await.unwrap();
            assert_eq!(
                derive_view(&snapshot).ok().map(|view| view.drives.len()),
                drives
            );
        })
        .await;
    }
}

/// Two drives less than one hour apart, with value rows at the P instant
/// between them (the vehicle sends the fields of one payload with one
/// `created_at`): D 08:00, P 08:30, D 08:40, P 09:00; Odometer 100, 105,
/// 110, 120 mi and `EnergyRemaining` 60, 58.5, 57, 54 kWh at 08:00,
/// 08:15, 08:30, 09:00. Eight distinct value rows.
fn adjacent_drives() -> Rows {
    let mut signals = vec![
        row(10, "2026-11-27T08:00:00Z", 9, 5.0),
        row(10, "2026-11-27T08:30:00Z", 9, 2.0),
        row(10, "2026-11-27T08:40:00Z", 9, 5.0),
        row(10, "2026-11-27T09:00:00Z", 9, 2.0),
    ];
    for (time, miles, kwh) in [
        ("2026-11-27T08:00:00Z", 100.0, 60.0),
        ("2026-11-27T08:15:00Z", 105.0, 58.5),
        ("2026-11-27T08:30:00Z", 110.0, 57.0),
        ("2026-11-27T09:00:00Z", 120.0, 54.0),
    ] {
        signals.push(row(5, time, 5, miles));
        signals.push(row(158, time, 5, kwh));
    }
    Rows {
        vehicles: 1,
        signals,
        ..Rows::default()
    }
}

/// Each value row comes back once, also the rows at the shared P instant,
/// and the P sample is the end value of one drive and the start value of
/// the next.
#[tokio::test(flavor = "multi_thread")]
async fn the_value_rows_of_adjacent_drives_come_back_once() {
    use telemetry_web_domain::consumption::derive_view;
    use telemetry_web_server::consumption::postgres::read_consumption_with;
    with_rows(
        &adjacent_drives(),
        async move |mut conn: PgConnection, _rows: Rows| {
            let window = Window::ending_at(RangeKey::Day, at(NOW)).unwrap();
            // At a limit of exactly the eight distinct rows, nothing is cut.
            let snapshot = read_consumption_with(&mut conn, window, 8).await.unwrap();
            assert_eq!(snapshot.samples.samples.len(), 8);
            assert_eq!(snapshot.samples.cut_at, None);
            let view = derive_view(&snapshot).unwrap();
            assert!(!view.truncated);
            let values: Vec<_> = view
                .drives
                .iter()
                .map(|d| (d.start, d.distance_mi, d.energy_kwh))
                .collect();
            assert_eq!(
                values,
                [
                    (at("2026-11-27T08:40:00Z"), Some(10.0), Some(3.0)),
                    (at("2026-11-27T08:00:00Z"), Some(10.0), Some(3.0)),
                ]
            );
        },
    )
    .await;
}

/// A limit of seven cuts one of the eight distinct rows: the read says so,
/// and the drives that can miss rows are left out.
#[tokio::test(flavor = "multi_thread")]
async fn a_cut_of_a_distinct_row_at_a_shared_instant_is_truncated() {
    use telemetry_web_domain::consumption::derive_view;
    use telemetry_web_server::consumption::postgres::read_consumption_with;
    with_rows(
        &adjacent_drives(),
        async move |mut conn: PgConnection, _rows: Rows| {
            let window = Window::ending_at(RangeKey::Day, at(NOW)).unwrap();
            let snapshot = read_consumption_with(&mut conn, window, 7).await.unwrap();
            assert_eq!(snapshot.samples.cut_at, Some(at("2026-11-27T08:00:00Z")));
            let view = derive_view(&snapshot).unwrap();
            assert!(view.truncated);
            // Both drives have a lookback start (07:00, 07:40) at or before
            // the cut, so both can miss rows and are left out: no wrong
            // value is shown.
            assert_eq!(view.drives, Vec::new());
        },
    )
    .await;
}

// --- Snapshot ----------------------------------------------------------

/// The rows of the snapshot tests: older and newer rows of one field, a
/// row at the time of the read, every value form, one bad row among valid
/// rows, and location rows of an allowlisted field and of `Location`.
fn snapshot_rows() -> Rows {
    use SnapshotField as F;
    let text = |field: F, time: &str, value: &str| Signal {
        text_value: Some(value.to_owned()),
        ..bare(field.number(), at(time), 1)
    };
    let json = |field: F, time: &str, value_type: i16, value: &str| Signal {
        json_value: Some(value.to_owned()),
        ..bare(field.number(), at(time), value_type)
    };
    let flag = |field: F, time: &str, value_type: i16| Signal {
        bool_value: Some(true),
        ..bare(field.number(), at(time), value_type)
    };
    let long_value = format!(r#"{{"front_left": "{}"}}"#, "x".repeat(3000));
    Rows {
        vehicles: 1,
        connectivity: vec![ConnectivityRow {
            connection_id: 3,
            created_at: at("2026-11-27T09:00:00Z"),
            status: 1,
        }],
        signals: vec![
            text(F::Version, "2026-11-27T08:00:00Z", "2026.38.4"),
            text(F::Version, "2026-11-27T11:00:00Z", "2026.44.25"),
            // At the time of the read: not read (`created_at < now`).
            text(F::Version, NOW, "2026.50.1"),
            text(
                F::SoftwareUpdateVersion,
                "2026-11-27T11:00:00Z",
                &"9".repeat(100),
            ),
            flag(F::SoftwareUpdateAvailable, "2026-11-27T11:00:00Z", 6),
            // The newer invalid marker hides the older `true`.
            flag(F::Locked, "2026-11-27T10:00:00Z", 6),
            flag(F::Locked, "2026-11-27T11:00:00Z", 10),
            json(
                F::DoorState,
                "2026-11-27T11:00:00Z",
                21,
                r#"{"DriverFront": true, "DriverRear": false, "PassengerFront": false,
                    "PassengerRear": false, "TrunkFront": false, "TrunkRear": false}"#,
            ),
            json(
                F::SoftwareUpdateScheduledStartTime,
                "2026-11-27T11:00:00Z",
                31,
                r#"{"hour": 2, "minute": 30, "second": 0}"#,
            ),
            // The bad row: a flag that is not a boolean.
            json(
                F::TpmsHardWarnings,
                "2026-11-27T11:00:00Z",
                39,
                r#"{"front_left": "yes"}"#,
            ),
            // A JSON value above 2048 bytes: the SQL does not return it.
            json(F::TpmsSoftWarnings, "2026-11-27T11:00:00Z", 39, &long_value),
            Signal {
                int_value: Some(2),
                ..bare(F::Gear.number(), at("2026-11-27T11:00:00Z"), 9)
            },
            Signal {
                float_value: Some(80.5),
                ..bare(F::Soc.number(), at("2026-11-27T11:30:00Z"), 5)
            },
            Signal {
                location: Some((60.1699, 24.9384)),
                ..bare(F::LocatedAtHome.number(), at("2026-11-27T11:00:00Z"), 7)
            },
            // `Location` (21) is not in the allowlist.
            Signal {
                location: Some((60.1699, 24.9384)),
                ..bare(21, at("2026-11-27T11:00:00Z"), 7)
            },
        ],
        ..Rows::default()
    }
}

/// The allowlisted fields of [`snapshot_rows`], sorted by number.
fn snapshot_fields() -> Vec<i32> {
    use SnapshotField as F;
    let mut fields: Vec<i32> = [
        F::Version,
        F::SoftwareUpdateVersion,
        F::SoftwareUpdateAvailable,
        F::Locked,
        F::DoorState,
        F::SoftwareUpdateScheduledStartTime,
        F::TpmsHardWarnings,
        F::TpmsSoftWarnings,
        F::Gear,
        F::Soc,
        F::LocatedAtHome,
    ]
    .into_iter()
    .map(SnapshotField::number)
    .collect();
    fields.sort_unstable();
    fields
}

/// The SQL of the snapshot reads, as the web role, the newest row before
/// the time of the read of each allowlisted field, and nothing else. The
/// web role has no grant on `latitude` and `longitude`, so a query that
/// read them would fail.
#[tokio::test(flavor = "multi_thread")]
async fn the_snapshot_read_gives_the_newest_row_of_each_allowlisted_field() {
    use SnapshotField as F;
    assert_eq!(SnapshotField::from_number(21), None);
    with_rows(&snapshot_rows(), async move |mut conn: PgConnection, _| {
        let rows = read_rows(&mut conn, at(NOW)).await.unwrap();
        assert_eq!(rows.now, at(NOW));
        assert_eq!(rows.vehicles, VehicleCount::One(1));
        let mut fields: Vec<i32> = rows.signals.iter().map(|row| row.field).collect();
        fields.sort_unstable();
        assert_eq!(
            fields,
            snapshot_fields(),
            "one row for each field with rows"
        );
        let row_of = |field: F| {
            rows.signals
                .iter()
                .find(|row| row.field == field.number())
                .unwrap()
        };
        assert_eq!(row_of(F::TpmsSoftWarnings).json_value, None);
        assert_eq!(
            row_of(F::SoftwareUpdateVersion)
                .text_value
                .as_deref()
                .map(str::len),
            Some(65)
        );

        let view = derive_view(
            rows.now,
            rows.vehicles,
            rows.connectivity,
            &rows.signals,
            &rows.history,
        )
        .unwrap();
        let value = |field: F| view.reading(field).map(|reading| reading.value.clone());
        let version = view.reading(F::Version).unwrap();
        assert_eq!(version.created_at, at("2026-11-27T11:00:00Z"));
        assert_eq!(version.received_at, at("2026-11-27T11:00:03Z"));
        assert_eq!(
            version.value,
            SnapshotValue::Text {
                text: "2026.44.25".to_owned(),
                truncated: false
            }
        );
        assert_eq!(
            value(F::SoftwareUpdateVersion),
            Some(SnapshotValue::Text {
                text: "9".repeat(64),
                truncated: true
            })
        );
        assert_eq!(
            value(F::SoftwareUpdateAvailable),
            Some(SnapshotValue::Boolean(true))
        );
        assert_eq!(value(F::Locked), Some(SnapshotValue::Invalid));
        let Some(SnapshotValue::Flags(mut doors)) = value(F::DoorState) else {
            panic!("DoorState is not flags");
        };
        doors.sort();
        assert_eq!(doors.len(), 6);
        assert_eq!(doors[0], ("DriverFront".to_owned(), true));
        assert_eq!(
            value(F::SoftwareUpdateScheduledStartTime),
            Some(SnapshotValue::TimeOfDay {
                hour: 2,
                minute: 30,
                second: 0
            })
        );
        for field in [F::TpmsHardWarnings, F::TpmsSoftWarnings] {
            assert_eq!(
                value(field),
                Some(SnapshotValue::NotShown(NotShownReason::UnexpectedForm)),
                "{field:?}"
            );
        }
        assert_eq!(
            value(F::Gear),
            Some(SnapshotValue::Enum {
                number: 2,
                label: Some("ShiftStateP")
            })
        );
        assert_eq!(value(F::Soc), Some(SnapshotValue::Number(80.5)));
        assert_eq!(
            value(F::LocatedAtHome),
            Some(SnapshotValue::NotShown(NotShownReason::Location))
        );
        assert_eq!(value(F::BatteryLevel), None);
        assert_eq!(view.last_received_at, Some(at("2026-11-27T11:30:03Z")));
    })
    .await;
}

/// A newer `Version` row is the value of the next read.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_version_row_is_the_value_of_the_next_read() {
    with_rows(&snapshot_rows(), async move |mut conn: PgConnection, _| {
        let version = |rows: &telemetry_web_server::snapshot::Rows| {
            rows.signals
                .iter()
                .find(|row| row.field == SnapshotField::Version.number())
                .and_then(|row| row.text_value.clone())
        };
        let before = read_rows(&mut conn, at(NOW)).await.unwrap();
        assert_eq!(version(&before).as_deref(), Some("2026.44.25"));
        let after = read_rows(&mut conn, at(NOW) + SignedDuration::from_secs(1))
            .await
            .unwrap();
        assert_eq!(version(&after).as_deref(), Some("2026.50.1"));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_snapshot_read_of_no_vehicle_and_two_vehicles_reads_no_signal() {
    // Without a vehicle no row can exist (foreign key); two vehicles keep
    // the rows of vehicle 1.
    let no_vehicle = Rows::default();
    let two_vehicles = Rows {
        vehicles: 2,
        ..snapshot_rows()
    };
    for (rows, expected) in [
        (no_vehicle, VehicleCount::None),
        (two_vehicles, VehicleCount::Many),
    ] {
        with_rows(&rows, async move |mut conn: PgConnection, _| {
            let rows = read_rows(&mut conn, at(NOW)).await.unwrap();
            assert_eq!(rows.vehicles, expected);
            assert_eq!(rows.signals.len(), 0);
            assert_eq!(rows.connectivity, None);
        })
        .await;
    }
}

#[tokio::test]
async fn an_unreachable_database_gives_no_empty_snapshot() {
    let options =
        DatabaseOptions::from_url("postgresql://telemetry_web:x@127.0.0.1:1/neondb").unwrap();
    let source = PostgresSource::with_clock(options, Arc::new(|| at(NOW)));
    let error = source.snapshot_rows(None).await.unwrap_err();
    assert!(matches!(error, SourceError::Unavailable(_)), "{error:?}");
}

/// The history of the summaries through the reference rules: every row of
/// `rows`, as the fake source of the test server gives it. The rules read
/// only the rows of the windows that the SQL selects.
fn reference_history(
    rows: &Rows,
    window: Window,
) -> telemetry_web_domain::snapshot::summary::History {
    use telemetry_web_domain::charge::{
        DETAILED_CHARGE_STATE_FIELD, MAX_CHARGE_ROWS, charge_input, charge_state, gear_from,
    };
    use telemetry_web_domain::consumption::{
        GEAR_FIELD, MAX_GEAR_ROWS, SampleInput, ValueField, gear, gear_input, sample,
    };
    use telemetry_web_domain::snapshot::summary::select_losses;
    /// The newest reading before `from` with its time, and the readings
    /// from `from` to the window end.
    type ReadingsOf<T> = (Option<(Timestamp, T)>, Vec<(Timestamp, T)>);
    fn split<T: Copy>(
        rows: &Rows,
        from: Timestamp,
        to: Timestamp,
        field: i32,
        reading: impl Fn(&RawValue<'_>) -> Option<T>,
    ) -> ReadingsOf<T> {
        let mut all: Vec<_> = rows
            .signals
            .iter()
            .filter(|s| s.field == field && s.created_at < to)
            .filter_map(|s| reading(&s.raw().value).map(|r| (s.created_at, r)))
            .collect();
        all.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        let before = all.iter().find(|(at, _)| *at < from).copied();
        (
            before,
            all.into_iter().filter(|(at, _)| *at >= from).collect(),
        )
    }
    let (before, newest_first) = split(
        rows,
        window.from(),
        window.to(),
        DETAILED_CHARGE_STATE_FIELD,
        charge_state,
    );
    let charges = charge_input(before, newest_first, MAX_CHARGE_ROWS);
    let gear_start = gear_from(charges.before, window.from());
    let (before, newest_first) = split(rows, gear_start, window.to(), GEAR_FIELD, gear);
    let gears = gear_input(before.map(|(_, r)| r), newest_first, MAX_GEAR_ROWS);
    let samples = SampleInput {
        samples: rows
            .signals
            .iter()
            .filter_map(|s| {
                sample(
                    ValueField::from_number(s.field)?,
                    s.created_at,
                    &s.raw().value,
                )
            })
            .collect(),
        cut_at: None,
    };
    telemetry_web_domain::snapshot::summary::History {
        window,
        gears,
        charges,
        drive_samples: samples.clone(),
        charge_samples: samples,
        events: select_losses(&rows.events),
    }
}

/// Charge state, Gear, and value rows of the summary tests. The range of
/// the summaries is the 720 hours before NOW: from 2026-10-28T12:00Z.
fn summary_rows() -> Rows {
    let signals = vec![
        // Before the range: Disconnected, so nothing is open at its start.
        row(179, "2026-10-28T11:00:00Z", 32, 1.0),
        // Session 1 in the range.
        row(179, "2026-11-20T22:00:00Z", 32, 4.0),
        row(179, "2026-11-20T23:00:00Z", 32, 5.0),
        // A drive divides the sessions.
        row(10, "2026-11-25T08:00:00Z", 9, 5.0),
        row(10, "2026-11-25T08:30:00Z", 9, 2.0),
        row(5, "2026-11-25T07:59:00Z", 5, 1000.0),
        row(5, "2026-11-25T08:30:00Z", 5, 1012.5),
        row(158, "2026-11-25T07:59:00Z", 5, 60.0),
        row(158, "2026-11-25T08:30:00Z", 5, 57.0),
        row(8, "2026-11-25T07:59:00Z", 5, 80.0),
        row(8, "2026-11-25T08:29:00Z", 5, 76.0),
        row(86, "2026-11-25T08:10:00Z", 5, -2.0),
        // A top-up of 5 minutes. The pause of more than one hour to
        // session 2 divides the two, with the cable connected.
        row(179, "2026-11-26T10:00:00Z", 32, 4.0),
        row(179, "2026-11-26T10:05:00Z", 32, 5.0),
        // Session 2: Starting, Charging, Stopped, Charging, Complete. The
        // pause of 45 minutes joins the two intervals.
        row(179, "2026-11-26T21:59:30Z", 32, 3.0),
        row(179, "2026-11-26T22:00:00Z", 32, 4.0),
        // No reading: Unknown, the invalid marker, and the other enum.
        row(179, "2026-11-26T22:30:00Z", 32, 0.0),
        row(179, "2026-11-26T22:31:00Z", 10, 0.0),
        row(179, "2026-11-26T22:32:00Z", 8, 6.0),
        row(179, "2026-11-26T23:00:00Z", 32, 6.0),
        row(179, "2026-11-26T23:45:00Z", 32, 4.0),
        row(179, "2026-11-27T02:00:00Z", 32, 5.0),
        // The values of session 2: the newest at or before the start, the
        // newest at the end; one after the end and one before the
        // lookback do not count. A text row is a usable value.
        row(8, "2026-11-26T20:59:59Z", 5, 10.0),
        row(8, "2026-11-26T21:58:00Z", 5, 50.0),
        row(158, "2026-11-26T21:58:00Z", 1, 37.5),
        row(8, "2026-11-27T01:59:00Z", 5, 80.0),
        row(158, "2026-11-27T02:00:00Z", 5, 60.0),
        row(158, "2026-11-27T02:00:00.000001Z", 5, 99.0),
    ];
    Rows {
        vehicles: 1,
        signals,
        ..Rows::default()
    }
}

/// The SQL of the summaries selects, as the web role, the rows of the
/// reference rules of `telemetry_web_domain::snapshot::summary`, and the
/// summaries have the hand-written values.
#[tokio::test(flavor = "multi_thread")]
async fn the_snapshot_summaries_equal_the_reference_rules() {
    use telemetry_web_domain::charge::SessionEnd;
    use telemetry_web_domain::snapshot::summary::{HISTORY_RANGE, derive_summaries};
    with_rows(
        &summary_rows(),
        async move |mut conn: PgConnection, rows: Rows| {
            let read = read_rows(&mut conn, at(NOW)).await.unwrap();
            let window = Window::ending_at(HISTORY_RANGE, at(NOW)).unwrap();
            assert_eq!(read.history.window, window);
            assert_eq!(read.history.gears, reference_history(&rows, window).gears);
            assert_eq!(
                read.history.charges,
                reference_history(&rows, window).charges
            );
            // Only the rows of the two windows: the drive window holds 7 value
            // rows, the session window 4.
            assert_eq!(read.history.drive_samples.samples.len(), 7);
            assert_eq!(read.history.charge_samples.samples.len(), 4);
            let summaries = derive_summaries(&read.history).unwrap();
            assert_eq!(
                summaries,
                derive_summaries(&reference_history(&rows, window)).unwrap()
            );
            let drive = summaries.last_drive.unwrap();
            assert_eq!(drive.drive.start, at("2026-11-25T08:00:00Z"));
            assert_eq!(drive.drive.distance_mi, Some(12.5));
            assert_eq!(drive.drive.energy_kwh, Some(3.0));
            assert_eq!(drive.drive.mean_outside_temp_c, Some(-2.0));
            assert_eq!((drive.soc_start, drive.soc_end), (Some(80.0), Some(76.0)));
            let charge = summaries.last_charge.unwrap();
            assert_eq!(charge.start, at("2026-11-26T22:00:00Z"));
            assert_eq!(charge.end, SessionEnd::Ended(at("2026-11-27T02:00:00Z")));
            assert_eq!((charge.soc_start, charge.soc_end), (Some(50.0), Some(80.0)));
            assert_eq!(charge.energy_added_kwh, Some(22.5));
            assert!(!charge.data_loss);
        },
    )
    .await;
}

/// A session in progress reads only its start window, and a recorded loss
/// inside it marks it.
#[tokio::test(flavor = "multi_thread")]
async fn a_charge_in_progress_reads_its_start_values_and_marks_a_loss() {
    use telemetry_web_domain::charge::SessionEnd;
    use telemetry_web_domain::snapshot::summary::{HISTORY_RANGE, derive_summaries};
    let mut rows = Rows {
        vehicles: 1,
        signals: vec![
            row(179, "2026-11-27T10:00:00Z", 32, 4.0),
            row(8, "2026-11-27T09:59:00Z", 5, 40.0),
            row(158, "2026-11-27T09:59:00Z", 5, 30.0),
            row(8, "2026-11-27T11:00:00Z", 5, 60.0),
        ],
        ..Rows::default()
    };
    rows.events.push(EventRow {
        run_id: R1,
        occurred_at: at("2026-11-27T10:40:00Z"),
        kind: EventKind::RecordsDropped,
        reason: Some("queue_full".to_owned()),
        dropped_count: Some(3),
        first_received_at: Some(at("2026-11-27T10:30:00Z")),
        last_received_at: Some(at("2026-11-27T10:31:00Z")),
    });
    with_rows(&rows, async move |mut conn: PgConnection, rows: Rows| {
        let read = read_rows(&mut conn, at(NOW)).await.unwrap();
        let window = Window::ending_at(HISTORY_RANGE, at(NOW)).unwrap();
        assert_eq!(read.history.charge_samples.samples.len(), 2);
        let summaries = derive_summaries(&read.history).unwrap();
        assert_eq!(
            summaries,
            derive_summaries(&reference_history(&rows, window)).unwrap()
        );
        assert_eq!(summaries.last_drive, None);
        let charge = summaries.last_charge.unwrap();
        assert_eq!(charge.end, SessionEnd::InProgress);
        assert_eq!((charge.soc_start, charge.soc_end), (Some(40.0), None));
        assert_eq!(charge.energy_added_kwh, None);
        assert!(charge.data_loss);
    })
    .await;
}

/// Without rows of the summaries, the read gives an empty history; a
/// session open at the range start is left out.
#[tokio::test(flavor = "multi_thread")]
async fn no_history_rows_give_no_summary() {
    use telemetry_web_domain::snapshot::summary::{Summaries, derive_summaries};
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            // Charging before the range; the pause of 30 minutes joins
            // the next interval to it.
            row(179, "2026-10-28T11:00:00Z", 32, 4.0),
            row(179, "2026-10-28T12:30:00Z", 32, 5.0),
            row(179, "2026-10-28T13:00:00Z", 32, 4.0),
            row(179, "2026-10-28T13:30:00Z", 32, 5.0),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let read = read_rows(&mut conn, at(NOW)).await.unwrap();
        assert_eq!(read.history.charges.readings.len(), 3);
        assert_eq!(
            derive_summaries(&read.history).unwrap(),
            Summaries::default()
        );
        assert_eq!(read.history.charge_samples.samples.len(), 0);
        assert_eq!(read.history.drive_samples.samples.len(), 0);
    })
    .await;
}

/// A `Soc` sample exactly at a boundary of the last drive is its boundary
/// value. The read reads the start window of a drive in progress too.
#[tokio::test(flavor = "multi_thread")]
async fn the_drive_soc_at_a_boundary_instant_is_read() {
    use telemetry_web_domain::snapshot::summary::{HISTORY_RANGE, derive_summaries};
    let ended = Rows {
        vehicles: 1,
        signals: vec![
            row(10, "2026-11-27T10:00:00Z", 9, 5.0),
            row(10, "2026-11-27T10:30:00Z", 9, 2.0),
            row(8, "2026-11-27T10:30:00Z", 5, 48.0),
        ],
        ..Rows::default()
    };
    with_rows(&ended, async move |mut conn: PgConnection, rows: Rows| {
        let read = read_rows(&mut conn, at(NOW)).await.unwrap();
        let window = Window::ending_at(HISTORY_RANGE, at(NOW)).unwrap();
        let summaries = derive_summaries(&read.history).unwrap();
        assert_eq!(
            summaries,
            derive_summaries(&reference_history(&rows, window)).unwrap()
        );
        let drive = summaries.last_drive.unwrap();
        assert_eq!((drive.soc_start, drive.soc_end), (None, Some(48.0)));
    })
    .await;
    let ongoing = Rows {
        vehicles: 1,
        signals: vec![
            row(10, "2026-11-27T11:30:00Z", 9, 2.0),
            row(10, "2026-11-27T11:50:00Z", 9, 5.0),
            row(8, "2026-11-27T11:50:00Z", 5, 48.0),
            row(8, "2026-11-27T11:55:00Z", 5, 47.0),
        ],
        ..Rows::default()
    };
    with_rows(&ongoing, async move |mut conn: PgConnection, rows: Rows| {
        let read = read_rows(&mut conn, at(NOW)).await.unwrap();
        let window = Window::ending_at(HISTORY_RANGE, at(NOW)).unwrap();
        // Only the start window of the drive: the sample at its start.
        assert_eq!(read.history.drive_samples.samples.len(), 1);
        let summaries = derive_summaries(&read.history).unwrap();
        assert_eq!(
            summaries,
            derive_summaries(&reference_history(&rows, window)).unwrap()
        );
        let drive = summaries.last_drive.unwrap();
        assert_eq!(drive.drive.end, None);
        assert_eq!((drive.soc_start, drive.soc_end), (Some(48.0), None));
    })
    .await;
}

/// A drive between the newest charge state reading before the range and
/// the range start ends the session of that reading: a Charging exactly
/// at the range start starts a new session.
#[tokio::test(flavor = "multi_thread")]
async fn a_drive_before_the_range_start_divides_a_charge_at_the_range_start() {
    use telemetry_web_domain::charge::SessionEnd;
    use telemetry_web_domain::snapshot::summary::{HISTORY_RANGE, derive_summaries};
    // The range starts at 2026-10-28T12:00:00Z.
    let charges = vec![
        row(179, "2026-10-28T11:55:00Z", 32, 5.0),
        row(179, "2026-10-28T12:00:00Z", 32, 4.0),
        row(179, "2026-10-28T12:30:00Z", 32, 5.0),
    ];
    let mut signals = charges.clone();
    signals.extend([
        row(10, "2026-10-28T11:00:00Z", 9, 2.0),
        row(10, "2026-10-28T11:58:00Z", 9, 5.0),
        row(10, "2026-10-28T11:59:00Z", 9, 2.0),
    ]);
    let with_drive = Rows {
        vehicles: 1,
        signals,
        ..Rows::default()
    };
    with_rows(
        &with_drive,
        async move |mut conn: PgConnection, rows: Rows| {
            let read = read_rows(&mut conn, at(NOW)).await.unwrap();
            let window = Window::ending_at(HISTORY_RANGE, at(NOW)).unwrap();
            assert_eq!(window.from(), at("2026-10-28T12:00:00Z"));
            // The Gear input starts at the charge state reading before the
            // range.
            assert_eq!(read.history.gears, reference_history(&rows, window).gears);
            assert_eq!(read.history.gears.readings.len(), 2);
            let summaries = derive_summaries(&read.history).unwrap();
            assert_eq!(
                summaries,
                derive_summaries(&reference_history(&rows, window)).unwrap()
            );
            let charge = summaries.last_charge.unwrap();
            assert_eq!(charge.start, at("2026-10-28T12:00:00Z"));
            assert_eq!(charge.end, SessionEnd::Ended(at("2026-10-28T12:30:00Z")));
            assert_eq!(summaries.last_drive, None);
        },
    )
    .await;
    let without_drive = Rows {
        vehicles: 1,
        signals: charges,
        ..Rows::default()
    };
    with_rows(&without_drive, async move |mut conn: PgConnection, _| {
        let read = read_rows(&mut conn, at(NOW)).await.unwrap();
        assert_eq!(derive_summaries(&read.history).unwrap().last_charge, None);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gear_limit_keeps_the_same_drive_as_consumption_at_the_range_start() {
    use telemetry_web_domain::consumption::derive_view;
    use telemetry_web_domain::snapshot::summary::{HISTORY_RANGE, derive_summaries};
    use telemetry_web_server::consumption::postgres::read_consumption;

    let window = Window::ending_at(HISTORY_RANGE, at(NOW)).unwrap();
    let mut rows = Rows {
        vehicles: 1,
        signals: vec![
            // Complete extends the Gear read to five minutes before the range.
            row(179, "2026-10-28T11:55:00Z", 32, 5.0),
            row(10, "2026-10-28T11:59:00Z", 9, 2.0),
            row(10, "2026-10-28T12:00:00Z", 9, 5.0),
        ],
        ..Rows::default()
    };
    rows.signals.extend((1..20_000).map(|second| {
        bare(10, window.from() + SignedDuration::from_secs(second), 9).with_value(2.0)
    }));
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let consumption = read_consumption(&mut conn, window).await.unwrap();
        let view = derive_view(&consumption).unwrap();
        assert_eq!(view.drives.len(), 1);
        let drive = view.drives[0];
        assert_eq!(drive.start, window.from());
        assert_eq!(drive.end, Some(at("2026-10-28T12:00:01Z")));

        let read = read_rows(&mut conn, at(NOW)).await.unwrap();
        let summaries = derive_summaries(&read.history).unwrap();
        assert_eq!(
            summaries.last_drive.map(|summary| summary.drive),
            Some(drive)
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gear_limit_keeps_a_charge_after_disconnected_and_starting() {
    use telemetry_web_domain::charge::SessionEnd;
    use telemetry_web_domain::snapshot::summary::derive_summaries;

    let mut rows = Rows {
        vehicles: 1,
        signals: vec![
            row(179, "2026-11-26T09:55:00Z", 32, 1.0),
            row(10, "2026-11-26T09:56:00Z", 9, 2.0),
            row(179, "2026-11-26T09:58:00Z", 32, 3.0),
            row(179, "2026-11-26T10:02:00Z", 32, 4.0),
            row(179, "2026-11-26T10:07:00Z", 32, 5.0),
        ],
        ..Rows::default()
    };
    let cut = at("2026-11-26T10:00:00Z");
    rows.signals.extend(
        (0..20_000)
            .map(|second| bare(10, cut + SignedDuration::from_secs(second), 9).with_value(2.0)),
    );
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let read = read_rows(&mut conn, at(NOW)).await.unwrap();
        assert!(read.history.gears.truncated);
        assert!(!read.history.charges.truncated);
        let summaries = derive_summaries(&read.history).unwrap();
        assert_eq!(
            summaries
                .last_charge
                .map(|charge| (charge.start, charge.end)),
            Some((
                at("2026-11-26T10:02:00Z"),
                SessionEnd::Ended(at("2026-11-26T10:07:00Z"))
            ))
        );
    })
    .await;
}

/// The loss read checks the span of each summary itself: after 500 older
/// losses, a loss inside the session or inside the drive marks only that
/// summary, ends included, and a loss outside both marks neither.
#[tokio::test(flavor = "multi_thread")]
async fn a_loss_inside_a_summary_marks_it_after_500_older_losses() {
    use telemetry_web_domain::snapshot::summary::{HISTORY_RANGE, derive_summaries};
    let loss = |run_id: u128, first: &str, last: &str| EventRow {
        run_id,
        occurred_at: at(last),
        kind: EventKind::RecordsDropped,
        reason: Some("queue_full".to_owned()),
        dropped_count: Some(3),
        first_received_at: Some(at(first)),
        last_received_at: Some(at(last)),
    };
    let older: Vec<EventRow> = (0..500_u128)
        .map(|run| loss(run + 1, "2026-11-01T10:00:00Z", "2026-11-01T10:01:00Z"))
        .collect();
    // The session is 22:00 to 23:00, the drive 08:00 to 08:30 of the next
    // day. The expected marks are (drive, session).
    for (last, marked) in [
        (
            ("2026-11-26T22:10:00Z", "2026-11-26T22:11:00Z"),
            (false, true),
        ),
        (
            ("2026-11-26T23:00:01Z", "2026-11-26T23:01:00Z"),
            (false, false),
        ),
        (
            ("2026-11-27T08:10:00Z", "2026-11-27T08:11:00Z"),
            (true, false),
        ),
        (
            ("2026-11-27T07:59:00Z", "2026-11-27T08:00:00Z"),
            (true, false),
        ),
        (
            ("2026-11-27T07:59:00Z", "2026-11-27T07:59:59.999999Z"),
            (false, false),
        ),
    ] {
        let mut events = older.clone();
        events.push(loss(R1, last.0, last.1));
        let rows = Rows {
            vehicles: 1,
            signals: vec![
                row(179, "2026-11-26T22:00:00Z", 32, 4.0),
                row(179, "2026-11-26T23:00:00Z", 32, 5.0),
                row(10, "2026-11-27T08:00:00Z", 9, 5.0),
                row(10, "2026-11-27T08:30:00Z", 9, 2.0),
            ],
            events,
            ..Rows::default()
        };
        with_rows(&rows, async move |mut conn: PgConnection, rows: Rows| {
            let read = read_rows(&mut conn, at(NOW)).await.unwrap();
            let window = Window::ending_at(HISTORY_RANGE, at(NOW)).unwrap();
            let summaries = derive_summaries(&read.history).unwrap();
            assert_eq!(
                summaries,
                derive_summaries(&reference_history(&rows, window)).unwrap()
            );
            assert_eq!(
                (
                    summaries.last_drive.unwrap().drive.data_loss,
                    summaries.last_charge.unwrap().data_loss
                ),
                marked,
                "{last:?}"
            );
        })
        .await;
    }
}

fn calendar_period(end: &str) -> telemetry_web_domain::calendar::Period {
    journal_range(end, 1)
}

fn journal_range(end: &str, days: u8) -> telemetry_web_domain::calendar::Period {
    telemetry_web_server::calendar::Request {
        end: end.parse().unwrap(),
        days,
        scenario: None,
    }
    .period(at(NOW))
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn calendar_reads_historical_and_current_values_as_the_web_role() {
    use telemetry_web_domain::calendar::Signals;
    use telemetry_web_server::calendar::postgres::read_calendar;
    let start = "2026-10-24T21:00:00Z";
    let end = "2026-10-25T22:00:00Z";
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(8, "2026-10-24T20:59:59Z", 5, 65.0),
            row(8, start, 5, 60.0),
            // Both occurrences of 03:30 on the autumn transition.
            row(8, "2026-10-25T00:30:00Z", 5, 58.0),
            row(8, "2026-10-25T01:30:00Z", 1, 57.0),
            row(8, "2026-10-25T21:59:59.999999Z", 5, 55.0),
            row(8, end, 5, 80.0),
            row(8, NOW, 5, 99.0),
            row(158, start, 5, 42.0),
            row(38, "2026-10-24T08:00:00Z", 2, 70.0),
            row(85, start, 5, 20.0),
            row(86, start, 5, -2.0),
            row(86, end, 10, 0.0),
            row(5, start, 5, 1000.0),
            Signal {
                bool_value: Some(false),
                ..bare(59, at(start), 6)
            },
            row(59, end, 10, 0.0),
            row(4, start, 5, 70.0),
        ],
        connectivity: vec![ConnectivityRow {
            connection_id: R1,
            created_at: at("2026-11-27T11:10:00Z"),
            status: 2,
        }],
        events: vec![
            EventRow {
                run_id: R1,
                occurred_at: at(start),
                kind: EventKind::ZmqShortfall,
                reason: None,
                dropped_count: Some(2),
                first_received_at: Some(at(start) - SignedDuration::from_secs(30)),
                last_received_at: Some(at(start)),
            },
            EventRow {
                run_id: R1,
                occurred_at: at(end),
                kind: EventKind::RecordsDropped,
                reason: Some("queue_full".to_owned()),
                dropped_count: Some(1),
                first_received_at: Some(at(end)),
                last_received_at: Some(at(end)),
            },
        ],
    };
    with_rows(&rows, async move |mut conn: PgConnection, rows: Rows| {
        let period = calendar_period("2026-10-25");
        let all: Vec<_> = rows.signals.iter().map(|s| (s.field, s.raw())).collect();
        let expected = Signals::from_rows(&period, &all);
        let read = read_calendar(&mut conn, period).await.unwrap();
        assert_eq!(read.connectivity, Some(rows.connectivity[0]));
        assert_eq!(read.events.losses.items, rows.events[..1]);
        let signals = read.signals;
        assert_eq!(signals, expected);
        let soc = signals.soc_percent;
        assert_eq!(soc.history.len(), 4);
        assert_eq!(soc.history[0].times.created_at, at(start));
        assert_eq!(soc.as_of.unwrap().value, Some(55.0));
        assert_eq!(soc.latest.unwrap().value, Some(80.0));
        assert_eq!(
            signals.energy_remaining_kwh.as_of.unwrap().value,
            Some(42.0)
        );
        assert_eq!(signals.charge_limit_percent.history, Vec::new());
        assert_eq!(
            signals.charge_limit_percent.as_of.unwrap().value,
            Some(70.0)
        );
        assert_eq!(signals.inside_temp_c.as_of.unwrap().value, Some(20.0));
        assert_eq!(signals.outside_temp_c.as_of.unwrap().value, Some(-2.0));
        assert_eq!(signals.outside_temp_c.latest.unwrap().value, None);
        assert_eq!(signals.odometer_km.as_of.unwrap().value, Some(1609.344));
        assert_eq!(signals.locked.as_of.unwrap().value, Some(false));
        assert_eq!(signals.locked.latest.unwrap().value, None);

        let empty = read_calendar(&mut conn, calendar_period("2026-10-20"))
            .await
            .unwrap();
        assert_eq!(empty.signals.soc_percent.history, Vec::new());
        assert_eq!(empty.signals.soc_percent.as_of, None);
        assert_eq!(empty.signals.soc_percent.latest.unwrap().value, Some(80.0));
        assert_eq!(empty.events.losses.items, Vec::new());
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn calendar_limits_each_field_without_changing_the_as_of_cut() {
    use telemetry_web_domain::calendar::MAX_HISTORY;
    use telemetry_web_server::calendar::postgres::read_calendar;
    let period = calendar_period("2026-11-27");
    let start = period.from;
    let mut signals: Vec<_> = (0..=i64::try_from(MAX_HISTORY).unwrap())
        .map(|s| float(Field::Soc, start + SignedDuration::from_secs(s), 60.0))
        .collect();
    signals.push(float(Field::EnergyRemaining, start, 42.0));
    signals.push(float(Field::Soc, period.to, 99.0));
    let rows = Rows {
        vehicles: 1,
        signals,
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _rows: Rows| {
        let read = read_calendar(&mut conn, period).await.unwrap();
        let soc = read.signals.soc_percent;
        assert_eq!(soc.history.len(), MAX_HISTORY);
        assert!(soc.truncated);
        assert_eq!(
            soc.history[0].times.created_at,
            start + SignedDuration::from_secs(1)
        );
        assert_eq!(soc.as_of.unwrap().value, Some(60.0));
        assert_eq!(soc.latest, soc.as_of);
        assert!(!read.signals.energy_remaining_kwh.truncated);
        assert_eq!(read.signals.energy_remaining_kwh.history.len(), 1);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn calendar_partitions_one_charge_at_local_midnight_and_preserves_the_whole_event() {
    use telemetry_web_domain::journal::Kind;
    use telemetry_web_domain::snapshot::summary::derive_summaries;
    use telemetry_web_server::calendar::postgres::read_calendar;
    let start = "2026-11-26T21:40:00Z";
    let mid = "2026-11-26T21:59:30Z";
    let end = "2026-11-26T22:30:00Z";
    let drive = "2026-11-26T23:15:00Z";
    let park = "2026-11-26T23:30:00Z";
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(10, start, 9, 2.0),
            row(179, start, 32, 4.0),
            row(8, start, 5, 50.0),
            row(158, start, 5, 35.0),
            row(158, mid, 5, 38.0),
            row(8, mid, 5, 54.0),
            row(179, end, 32, 5.0),
            row(8, end, 5, 61.0),
            row(158, end, 5, 43.0),
            row(86, end, 5, -4.0),
            row(10, drive, 9, 3.0),
            row(10, "2026-11-26T23:16:00Z", 9, 5.0),
            row(5, drive, 5, 100.0),
            row(158, drive, 5, 42.0),
            row(10, park, 9, 2.0),
            row(5, park, 5, 106.0),
            row(158, park, 5, 40.0),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let first = read_calendar(&mut conn, calendar_period("2026-11-26"))
            .await
            .unwrap();
        let second = read_calendar(&mut conn, calendar_period("2026-11-27"))
            .await
            .unwrap();
        let snapshot = read_rows(&mut conn, at(NOW)).await.unwrap();
        let summaries = derive_summaries(&snapshot.history).unwrap();
        assert_eq!(first.signals.soc_percent.as_of.unwrap().value, Some(54.0));
        assert_eq!(first.journal.items.len(), 1);
        assert_eq!(second.journal.items.len(), 3);
        assert!(!first.journal.truncated && !second.journal.truncated);
        let a = &first.journal.items[0];
        let b = &second.journal.items[0];
        assert_eq!(a.kind, Kind::Charge);
        assert_eq!(a.start, b.start);
        assert_eq!(a.end, b.end);
        assert_eq!(a.values, b.values);
        assert_eq!(a.values.energy_change_kwh, Some(8.0));
        assert_eq!(
            a.values.energy_change_kwh,
            summaries.last_charge.unwrap().energy_added_kwh
        );
        assert_eq!(a.portions[0].to, second.period.from);
        assert_eq!(b.portions[0].from, second.period.from);
        assert_eq!(a.portions[0].values.energy_change_kwh, Some(3.0));
        assert_eq!(b.portions[0].values.energy_change_kwh, Some(5.0));
        assert_eq!(second.journal.items[1].kind, Kind::Parked);
        assert_eq!(
            second.journal.items[1].values.temperature.start.unwrap().at,
            at(end)
        );
        let trip = &second.journal.items[2];
        assert_eq!(trip.kind, Kind::Drive);
        assert_eq!(trip.values.energy_change_kwh, Some(-2.0));
        assert_eq!(
            trip.values.distance_km,
            summaries
                .last_drive
                .unwrap()
                .drive
                .distance_mi
                .map(|mi| mi * telemetry_web_domain::consumption::MILE_IN_KM)
        );
    })
    .await;
}

fn journal_gap(t: Timestamp) -> EventRow {
    EventRow {
        run_id: R1,
        occurred_at: t,
        kind: EventKind::ZmqShortfall,
        reason: None,
        dropped_count: Some(1),
        first_received_at: Some(t),
        last_received_at: Some(t),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn journal_open_charge_yesterday_has_the_same_portion_and_loss_as_the_week() {
    use telemetry_web_domain::charge::SessionEnd;
    use telemetry_web_server::calendar::postgres::read_calendar;
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(179, "2026-11-26T21:40:00Z", 32, 4.0),
            row(158, "2026-11-26T21:40:00Z", 5, 35.0),
            row(158, "2026-11-26T21:59:30Z", 5, 38.0),
        ],
        events: vec![journal_gap(at("2026-11-26T22:05:00Z"))],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let day = read_calendar(&mut conn, calendar_period("2026-11-26"))
            .await
            .unwrap();
        let week = read_calendar(&mut conn, journal_range("2026-11-27", 7))
            .await
            .unwrap();
        let one = &day.journal.items[0];
        let many = &week.journal.items[0];
        assert_eq!(one.end, SessionEnd::InProgress);
        assert_eq!(one.values.energy_change_kwh, None);
        assert_eq!(one.portions[0].values.energy_change_kwh, Some(3.0));
        assert_eq!(one.portions[0], many.portions[0]);
        assert!(one.data_loss && many.data_loss);
        assert_eq!(day.events.losses.items, []);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn journal_history_limit_cannot_replace_the_start_with_a_stale_predecessor() {
    use telemetry_web_domain::calendar::MAX_HISTORY;
    use telemetry_web_server::calendar::postgres::read_calendar;
    let period = journal_range("2026-11-27", 30);
    let midnight = period.from;
    let mut rows = Rows {
        vehicles: 1,
        signals: vec![
            float(
                Field::EnergyRemaining,
                midnight - SignedDuration::from_secs(300),
                50.0,
            ),
            float(
                Field::EnergyRemaining,
                midnight + SignedDuration::from_secs(60),
                45.0,
            ),
            bare(179, midnight + SignedDuration::from_secs(300), 32).with_value(4.0),
            bare(179, midnight + SignedDuration::from_secs(900), 32).with_value(5.0),
            float(
                Field::EnergyRemaining,
                midnight + SignedDuration::from_secs(900),
                47.0,
            ),
        ],
        ..Rows::default()
    };
    let next = period.days[1].from;
    rows.signals
        .extend((0..i64::try_from(MAX_HISTORY).unwrap()).map(|i| {
            float(
                Field::EnergyRemaining,
                next + SignedDuration::from_secs(i),
                48.0,
            )
        }));
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let day = read_calendar(&mut conn, calendar_period("2026-10-29"))
            .await
            .unwrap();
        let month = read_calendar(&mut conn, period).await.unwrap();
        assert!(month.signals.energy_remaining_kwh.truncated);
        assert_eq!(day.journal.items[0].values.energy_change_kwh, Some(2.0));
        assert_eq!(month.journal.items[0].values.energy_change_kwh, Some(2.0));
        assert_eq!(month.journal.items[0], day.journal.items[0]);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn journal_keeps_a_drive_separator_before_the_state_context() {
    use telemetry_web_domain::journal::Kind;
    use telemetry_web_server::calendar::postgres::read_calendar;
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(179, "2026-10-27T21:00:00Z", 32, 4.0),
            row(10, "2026-10-27T21:20:00Z", 9, 5.0),
            row(10, "2026-10-27T21:30:00Z", 9, 2.0),
            row(179, "2026-11-27T06:00:00Z", 32, 3.0),
            row(179, "2026-11-27T06:02:00Z", 32, 4.0),
            row(179, "2026-11-27T06:10:00Z", 32, 5.0),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        for days in [1, 7] {
            let view = read_calendar(&mut conn, journal_range("2026-11-27", days))
                .await
                .unwrap();
            let charge = view
                .journal
                .items
                .iter()
                .find(|e| e.kind == Kind::Charge)
                .unwrap();
            assert_eq!(charge.start, at("2026-11-27T06:02:00Z"));
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn journal_context_loss_limit_cannot_hide_a_selected_loss_or_confirm_parking() {
    use telemetry_web_domain::battery::gaps::MAX_GAPS;
    use telemetry_web_domain::journal::Kind;
    use telemetry_web_server::calendar::postgres::read_calendar;
    let mut rows = Rows {
        vehicles: 1,
        signals: vec![
            row(179, "2026-11-26T21:00:00Z", 32, 4.0),
            row(179, "2026-11-26T22:10:00Z", 32, 5.0),
            row(10, "2026-11-26T22:55:00Z", 9, 5.0),
            row(10, "2026-11-26T23:00:00Z", 9, 2.0),
        ],
        ..Rows::default()
    };
    rows.events.extend(
        (0..i64::try_from(MAX_GAPS).unwrap())
            .map(|i| journal_gap(at("2026-11-26T21:00:00Z") + SignedDuration::from_secs(i))),
    );
    rows.events.push(journal_gap(at("2026-11-26T22:15:00Z")));
    rows.events.push(journal_gap(at("2026-11-26T22:56:00Z")));
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let view = read_calendar(&mut conn, calendar_period("2026-11-27"))
            .await
            .unwrap();
        assert_eq!(view.events.losses.items.len(), 2);
        assert!(view.journal.truncated);
        assert!(!view.journal.items.iter().any(|e| e.kind == Kind::Parked));
        assert!(
            view.journal
                .items
                .iter()
                .find(|e| e.kind == Kind::Drive)
                .unwrap()
                .data_loss
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn since_charge_rebuilds_the_session_and_pairs_at_the_exclusive_end() {
    use telemetry_web_domain::charge::SessionEnd;
    use telemetry_web_domain::journal::since_charge::total;
    use telemetry_web_server::calendar::since_charge::read_since_charge;
    let midnight = "2026-11-26T22:00:00Z";
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(179, "2026-11-26T21:59:56Z", 32, 4.0),
            row(158, "2026-11-26T21:59:57Z", 5, 39.0),
            row(179, midnight, 32, 6.0),
            row(158, "2026-11-26T22:00:10Z", 5, 40.0),
            row(158, "2026-11-26T22:00:11Z", 10, 0.0),
            row(158, "2026-11-27T07:58:00Z", 5, 40.5),
            row(10, "2026-11-27T08:00:00Z", 9, 5.0),
            row(5, "2026-11-27T08:00:00Z", 5, 100.0),
            row(158, "2026-11-27T08:22:00Z", 5, 38.0),
            row(5, "2026-11-27T08:22:00Z", 5, 107.0),
            row(10, "2026-11-27T08:23:00Z", 9, 2.0),
            row(158, "2026-11-27T11:59:59.999999Z", 5, 37.5),
            row(179, NOW, 32, 4.0),
            row(158, NOW, 5, 41.0),
        ],
        events: vec![
            journal_gap(at("2026-11-27T07:59:00Z")),
            journal_gap(at(NOW)),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let past = read_since_charge(&mut conn, &calendar_period("2026-11-26"))
            .await
            .unwrap();
        assert_eq!(past.report.charge.unwrap().end, SessionEnd::InProgress);
        assert_eq!(past.gaps.items, []);
        assert_eq!(past.report.reading_count, 0);
        let today = read_since_charge(&mut conn, &calendar_period("2026-11-27"))
            .await
            .unwrap();
        let r = today.report;
        assert_eq!(r.charge.unwrap().end, SessionEnd::Ended(at(midnight)));
        assert_eq!(r.charge_kwh, None);
        assert_eq!(r.reading_count, 4);
        assert_eq!(r.readings.change(), Some(-2.5));
        assert_eq!(today.gaps.items.len(), 1);
        assert_eq!(r.drives.len(), 1);
        assert!(r.drives[0].data_loss);
        assert_eq!(total(&r.drives), Some(-2.5));
        assert!(r.parking.is_empty());
        assert_eq!(total(&r.unassigned), Some(0.0));
        assert_eq!(r.unassigned.len(), 2);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn drive_detail_confirms_the_gear_pair_and_reads_only_its_observations() {
    use telemetry_web_server::calendar::{drive::DriveQuery, postgres::read_drive};
    let start = "2026-11-24T18:00:00.123456Z";
    let end = "2026-11-24T18:10:00Z";
    let pre = "2026-11-24T17:59:00Z";
    let prev_end = "2026-11-24T17:52:00Z";
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(10, "2026-11-24T16:00:00Z", 9, 5.0),
            row(10, prev_end, 9, 2.0),
            row(10, start, 9, 3.0),
            row(10, "2026-11-24T18:00:02Z", 9, 5.0),
            row(10, end, 9, 2.0),
            row(179, "2026-11-24T17:54:00Z", 32, 4.0),
            row(179, "2026-11-24T17:55:00Z", 32, 5.0),
            row(85, "2026-11-24T17:51:59Z", 5, 15.0),
            row(85, pre, 5, 20.0),
            row(55, pre, 6, 1.0),
            row(187, pre, 6, 1.0),
            row(188, "2026-11-24T17:58:00Z", 36, 3.0),
            row(255, "2026-11-24T17:57:00Z", 6, 1.0),
            row(201, pre, 38, 3.0),
            row(158, pre, 5, 55.0),
            row(158, end, 5, 53.0),
            row(5, start, 5, 400.0),
            row(5, end, 5, 410.0),
            row(4, pre, 5, 50.0),
            row(4, start, 1, 25.0),
            row(4, end, 5, 0.0),
            row(4, "2026-11-24T18:10:00.000001Z", 5, 10.0),
            row(8, start, 10, 0.0),
            row(8, end, 5, 60.0),
            row(86, end, 5, -2.5),
            row(29, end, 5, 13.0),
            row(31, end, 5, 10.0),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let mut query = DriveQuery {
            start: start.parse().unwrap(),
            end: end.parse().unwrap(),
        };
        let view = read_drive(&mut conn, &query, at(NOW)).await.unwrap();
        assert_eq!(view.from.timestamp(), at(prev_end));
        assert_eq!(view.before.inside_c.len(), 1);
        assert_eq!(view.before.speed_kmh.len(), 0);
        assert_eq!(view.during.speed_kmh.len(), 2);
        assert_eq!(view.during.speed_kmh[0].value, Some(25.0 * 1.609_344));
        assert_eq!(view.during.speed_kmh[1].value, Some(0.0));
        assert_eq!(view.during.module_min_c[0].value, Some(10.0));
        assert_eq!(view.during.module_max_c[0].value, Some(13.0));
        assert_eq!(view.during.soc_percent[0].value, None);
        assert_eq!(view.during.outside_c[0].value, Some(-2.5));
        assert!(view.soc_percent.start.is_none());
        assert_eq!(view.energy_kwh.start.unwrap().at.timestamp(), at(pre));
        assert!((view.wh_per_km.unwrap() - 2000.0 / 16.093_44).abs() < 1e-8);
        assert!(view.charging_observed);
        assert_eq!(
            view.defrost_at.unwrap().timestamp(),
            at("2026-11-24T17:57:00Z")
        );
        assert!((view.duration_seconds - 599.876_544).abs() < 1e-8);
        assert!(view.includes_pre_departure);
        assert_eq!(view.before_energy_change_kwh, None);
        assert_eq!(view.energy_used_kwh, Some(2.0));
        assert_eq!(view.mean_outside_c, Some(-2.5));
        assert_eq!(view.soc_change_points, None);
        for t in [view.heater_at, view.hvac_at] {
            assert_eq!(t.unwrap().timestamp(), at(pre));
        }
        query.start = "2026-11-24T18:00:02Z".parse().unwrap();
        assert!(matches!(
            read_drive(&mut conn, &query, at(NOW)).await,
            Err(SourceError::InvalidRequest)
        ));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn route_reads_only_location_within_the_confirmed_drive() {
    use telemetry_web_server::calendar::{
        drive::DriveQuery,
        postgres::{read_previews, read_route},
    };
    let start = "2026-11-24T11:00:00.123456Z";
    let end = "2026-11-24T11:20:00Z";
    let fix = |field, t, lat| Signal {
        location: Some((lat, 12.0)),
        ..bare(field, at(t), 7)
    };
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(10, start, 9, 5.0),
            row(10, end, 9, 2.0),
            fix(21, "2026-11-24T11:00:00.123455Z", 10.0),
            fix(21, start, 11.0),
            fix(21, "2026-11-24T11:00:07Z", 11.01),
            fix(111, start, 12.0),
            fix(112, start, 13.0),
            row(21, "2026-11-24T11:05:00Z", 10, 0.0),
            fix(21, "2026-11-24T11:12:00Z", 95.0),
            fix(21, end, 12.0),
            fix(21, "2026-11-24T11:20:00.000001Z", 13.0),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let mut q = DriveQuery {
            start: start.parse().unwrap(),
            end: end.parse().unwrap(),
        };
        let result = read_route(&mut conn, &q, at(NOW)).await.unwrap();
        assert_eq!(result.samples.len(), 5);
        assert_eq!(result.samples[0].at, q.start);
        assert!(result.samples[0].position.is_some());
        assert!(result.samples[1].position.is_some());
        assert!(result.samples[2].position.is_none());
        assert!(result.samples[3].position.is_none());
        assert_eq!(result.samples[4].at, q.end);
        assert!(!result.truncated);
        let wrong = DriveQuery {
            start: "2026-11-24T11:00:00Z".parse().unwrap(),
            end: q.end,
        };
        let pair = [
            DriveQuery {
                start: q.start,
                end: q.end,
            },
            wrong,
        ];
        let shapes = read_previews(&mut conn, &pair, at(NOW)).await.unwrap();
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes[0].segments[0].len(), 2);
        assert!(shapes[1].segments.is_empty());
        assert!(read_previews(&mut conn, &[], at(NOW)).await.is_err());
        q.start = "2026-11-24T11:00:00Z".parse().unwrap();
        assert_eq!(
            read_route(&mut conn, &q, at(NOW))
                .await
                .unwrap()
                .samples
                .len(),
            0
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn battery_history_preserves_report_buckets_and_reads_only_the_bounded_stay() {
    use telemetry_web_server::battery::postgres::read_history;
    let first = "2026-11-25T02:11:00Z";
    let last = "2026-11-25T06:25:00Z";
    let end = "2026-11-25T07:00:00Z";
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(10, "2026-11-25T01:00:00Z", 9, 5.0),
            row(10, "2026-11-25T02:00:00Z", 9, 2.0),
            row(8, "2026-11-25T01:58:00Z", 5, 71.0),
            row(8, first, 5, 70.0),
            row(8, last, 5, 68.5),
            row(86, first, 5, -12.0),
            row(55, first, 6, 1.0),
            row(201, last, 38, 3.0),
            row(65, end, 13, 3.0),
            row(179, end, 32, 4.0),
            row(158, "2026-11-11T00:00:00Z", 5, 49.0),
            row(158, first, 5, 48.0),
            row(158, "2026-11-25T02:11:25Z", 5, 47.5),
            row(31, first, 5, -1.0),
            row(29, last, 5, 12.0),
            row(31, last, 10, 1.0),
            row(263, first, 5, 76.0),
            row(263, "2026-11-25T02:11:30Z", 5, 75.9),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        let window = Window::ending_at(RangeKey::Week, at(NOW)).unwrap();
        let data = read_history(&mut conn, window).await.unwrap();
        assert_eq!(data.report, read_snapshot(&mut conn, window).await.unwrap());
        assert_eq!(
            data.report
                .series
                .nominal_full_pack_energy
                .sample_count()
                .unwrap(),
            2
        );
        assert_eq!(data.extra.energy.carry_in.unwrap().value, 49.0);
        assert_eq!(data.extra.energy.points[0].count, 2);
        assert_eq!(data.extra.energy.points[0].last, 47.5);
        assert_eq!(data.extra.cold.excluded.invalid_marker, 1);
        assert_eq!(data.extra.cold.points[0].at, at(first));
        assert_eq!(data.extra.hot.points[0].at, at(last));
        assert_eq!(data.parking.items.len(), 1);
        let stay = &data.parking.items[0];
        assert_eq!(stay.soc.change(), Some(-1.5));
        assert_eq!(stay.count, 2);
        assert_eq!(stay.outside.start.unwrap().value, -12.0);
        assert_eq!(stay.heater_at, Some(at(first)));
        assert_eq!(stay.climate_at, Some(at(last)));
        assert_eq!(stay.sentry_at, None);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn charging_reads_whole_sessions_and_day_portions_as_the_web_role() {
    use telemetry_web_domain::journal::charging::{Mode, Place};
    use telemetry_web_server::calendar::{charging, postgres::read_calendar};
    let start = "2026-11-26T21:40:00Z";
    let mid = "2026-11-26T21:59:30Z";
    let end = "2026-11-26T22:30:00Z";
    let second = "2026-11-27T09:00:00Z";
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            row(179, start, 32, 4.0),
            row(229, start, 6, 1.0),
            row(37, start, 5, 11.0),
            row(8, start, 5, 50.0),
            row(158, start, 5, 35.0),
            row(36, start, 5, 90.0),
            row(36, mid, 5, 94.0),
            row(158, mid, 5, 38.0),
            row(158, end, 5, 43.0),
            row(36, end, 5, 100.0),
            row(8, end, 5, 61.0),
            row(179, end, 32, 5.0),
            row(179, second, 32, 4.0),
            row(35, second, 1, 160.0),
            row(29, second, 5, 27.0),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        for date in ["2026-11-26", "2026-11-27"] {
            let period = calendar_period(date);
            let result = charging::read(&mut conn, &period).await.unwrap();
            let calendar = read_calendar(&mut conn, period).await.unwrap();
            let ac = &result.history.sessions[0];
            assert_eq!(ac.event, calendar.journal.items[0]);
            assert_eq!(ac.event.start, at(start));
            assert_eq!(ac.place, Place::Home);
            assert_eq!(ac.mode, Mode::Ac);
            assert_eq!(ac.grid.subtotal(), Some(10.0));
            assert_eq!(ac.grid.efficiency_percent, Some(80.0));
        }
        let activity = telemetry_web_server::calendar::postgres::read_activity(
            &mut conn,
            journal_range("2026-11-27", 7),
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            activity
                .calendar
                .signals
                .activity
                .place(at(start), true, &[]),
            Some(telemetry_web_domain::calendar::activity::Place::Home)
        );
        assert_eq!(
            activity.charges.unwrap().history.sessions[0]
                .grid
                .subtotal(),
            Some(10.0)
        );
        let unpriced = telemetry_web_server::calendar::postgres::read_activity(
            &mut conn,
            journal_range("2026-11-27", 7),
            false,
        )
        .await
        .unwrap();
        assert!(unpriced.charges.is_none());
        assert_eq!(
            activity.calendar.journal.items,
            unpriced.calendar.journal.items
        );
        let result = charging::read(&mut conn, &journal_range("2026-11-27", 7))
            .await
            .unwrap();
        assert_eq!(result.history.sessions.len(), 2);
        let ac = &result.history.sessions[0];
        let parts: Vec<_> = ac
            .event
            .portions
            .iter()
            .map(|p| p.values.energy_change_kwh)
            .collect();
        assert_eq!(parts, [Some(3.0), Some(5.0)]);
        assert_eq!(ac.event.values.energy_change_kwh, Some(8.0));
        let dc = &result.history.sessions[1];
        assert_eq!(dc.mode, Mode::Dc);
        assert_eq!(dc.peak(), Some(160.0));
        assert_eq!(dc.place, Place::Unknown);
        assert_eq!(dc.grid.subtotal(), None);
        assert_eq!(dc.module_max.map(|s| s.value), Some(27.0));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tad_pairs_exact_instants_and_keeps_whole_drives_across_midnight() {
    use telemetry_web_domain::{consumption::MILE_IN_KM, tad::Evidence};
    use telemetry_web_server::calendar::tad::read;
    let start = "2026-11-26T21:59:00Z";
    let end = "2026-11-26T22:15:00Z";
    let latest = "2026-11-27T09:00:00.123456Z";
    let rows = Rows {
        vehicles: 1,
        signals: vec![
            Signal {
                text_value: Some("14.2.1".to_owned()),
                ..bare(278, at(latest), 1)
            },
            Signal {
                text_value: Some("14.2.2".to_owned()),
                ..bare(278, at(NOW), 1)
            },
            row(10, start, 9, 5.0),
            row(5, start, 5, 100.0),
            row(258, start, 5, 80.0),
            row(259, start, 5, 40.0),
            row(10, end, 9, 2.0),
            row(5, end, 5, 108.0),
            row(258, end, 5, 88.0),
            row(259, end, 5, 46.0),
            row(10, "2026-11-27T08:30:00Z", 9, 5.0),
            row(258, latest, 1, 10.0),
            row(259, latest, 5, 2.0),
            row(258, "2026-11-27T09:10:00.000001Z", 5, 12.0),
            row(259, "2026-11-27T09:10:00Z", 5, 3.0),
            row(258, "2026-11-27T10:00:00Z", 5, 0.0),
            row(259, "2026-11-27T10:00:00Z", 5, 0.0),
            row(258, NOW, 5, 14.0),
            row(259, NOW, 5, 5.0),
        ],
        ..Rows::default()
    };
    with_rows(&rows, async move |mut conn: PgConnection, _| {
        for date in ["2026-11-26", "2026-11-27"] {
            let view = read(&mut conn, &calendar_period(date)).await.unwrap();
            assert_eq!(view.software_version.as_deref(), Some("14.2.1"));
            let pair = view.latest.unwrap();
            assert_eq!(pair.at, at(latest));
            assert_eq!(
                (pair.assisted_km, pair.total_km, pair.share_percent),
                (2.0 * MILE_IN_KM, 10.0 * MILE_IN_KM, 20.0)
            );
            assert_eq!(view.drives.items.len(), 1);
            assert_eq!(
                view.drives.items[0].evidence,
                Evidence::Observed {
                    from: at(start),
                    to: at(end),
                    assisted_km: 6.0 * MILE_IN_KM,
                    total_km: Some(8.0 * MILE_IN_KM),
                    share_percent: Some(75.0),
                }
            );
        }
    })
    .await;
}

#[path = "battery_postgres/owner.rs"]
mod owner;
