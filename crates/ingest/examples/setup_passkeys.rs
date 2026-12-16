//! Operator-only migration for the web login. Run before enabling
//! `WEB_AUTH_DATABASE_URL`. Neither service receives the owner connection.
//! No request can create the first passkey, even on an empty database,
//! without an operator-issued recovery code.
use std::process::ExitCode;

use ingest::config::SecretString;
use ingest::storage::{
    MIGRATE_DEADLINE, MIGRATE_STATEMENT_TIMEOUT, Schema, connect, connect_options,
};
use sqlx::Connection;

const SCHEMA: &str = "telemetry_auth";
const GRANTS: &str = include_str!("../../../db/auth-roles.sql");

async fn setup(owner: &SecretString, password: &str) -> Result<(), ()> {
    let schema = Schema::new(SCHEMA).ok_or(())?;
    let options = connect_options(owner, &schema, MIGRATE_STATEMENT_TIMEOUT).map_err(|_| ())?;
    let mut conn = connect(&options).await.map_err(|_| ())?;
    sqlx::query!("CREATE SCHEMA IF NOT EXISTS telemetry_auth")
        .execute(&mut conn)
        .await
        .map_err(|_| ())?;
    // Refuse to run DDL in a namespace controlled by another role.
    let own = sqlx::query_scalar!(
        r#"SELECT EXISTS (
        SELECT FROM pg_namespace WHERE nspname = current_schema()
        AND nspname = 'telemetry_auth' AND nspowner = current_user::regrole
    ) AS "owned!""#
    )
    .fetch_one(&mut conn)
    .await
    .map_err(|_| ())?;
    if !own {
        return Err(());
    }
    sqlx::migrate!("../../db/auth-migrations")
        .run(&mut conn)
        .await
        .map_err(|_| ())?;
    let mut tx = conn.begin().await.map_err(|_| ())?;
    sqlx::query_scalar!(
        r#"SELECT num_nulls(set_config('telemetry.auth_password', $1, true)) AS "nulls!""#,
        password
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| ())?;
    sqlx::raw_sql(GRANTS)
        .execute(&mut *tx)
        .await
        .map_err(|_| ())?;
    tx.commit().await.map_err(|_| ())?;
    conn.close().await.map_err(|_| ())
}

fn main() -> ExitCode {
    // Match setup_roles: never print a URL, a password, or a database error.
    let Some(url) = std::env::var("OWNER_DATABASE_URL")
        .ok()
        .map(SecretString::new)
    else {
        return ExitCode::FAILURE;
    };
    let password = std::env::var("TELEMETRY_AUTH_PASSWORD").unwrap_or_default();
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return ExitCode::FAILURE;
    };
    let result = runtime
        .block_on(async { tokio::time::timeout(MIGRATE_DEADLINE, setup(&url, &password)).await });
    runtime.shutdown_background();
    if matches!(result, Ok(Ok(()))) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
