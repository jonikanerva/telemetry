//! Run the real API and privilege script with a fresh login namespace.
//! Both instances below use the same database, never the same memory.
use std::ffi::OsString;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use sqlx::{Connection, PgConnection};
use telemetry_web_server::app::{AppState, router};
use telemetry_web_server::auth::password::hash_password;
use telemetry_web_server::battery::postgres::DatabaseOptions;
use telemetry_web_server::config::Config;
use tower::ServiceExt;

use super::{admin, cleanup, execute, new_prefix, run_roles, url_for};

const GRANTS: &str = include_str!("../../../../db/auth-roles.sql");
const ORIGIN: &str = "https://telemetry.test";
const PASSWORD: &str = "owner fixture password only";

async fn setup(owner: &mut PgConnection, name: &str, password: &str) {
    execute(
        owner,
        &format!("CREATE SCHEMA {name}; SET search_path = {name}"),
    )
    .await;
    let migrations = sqlx::migrate!("../../db/auth-migrations");
    migrations.run(&mut *owner).await.unwrap();
    for _ in 0..2 {
        let mut tx = owner.begin().await.unwrap();
        sqlx::query("SELECT set_config('telemetry.auth_role',$1,true),set_config('telemetry.auth_password',$2,true)")
            .bind(name).bind(password).execute(&mut *tx).await.unwrap();
        sqlx::raw_sql(GRANTS).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
    }
}

async fn web(db: &DatabaseOptions, password: Option<&str>) -> Router {
    let mut config = Config::from_vars(|name| match name {
        "PORT" => Some(OsString::from("8080")),
        "WEB_STATIC_DIR" => Some(OsString::from("../../web")),
        "WEB_PUBLIC_ORIGIN" => Some(OsString::from(ORIGIN)),
        "WEB_PASSWORD_HASH" => password.map(OsString::from),
        "WEB_AUTH_DATABASE_URL" | "DATABASE_URL" => {
            Some(OsString::from("postgres://unused@localhost/test"))
        }
        _ => None,
    })
    .unwrap();
    config.auth.database = Some(db.clone());
    let state = AppState::from_config(&config);
    state.auth.prepare().await.unwrap();
    router(state, &config.static_files)
}

async fn call(app: &Router, method: &str, path: &str, token: &str) -> axum::response::Response {
    app.clone()
        .oneshot(
            Request::builder()
                .uri(path)
                .method(method)
                .header(header::ORIGIN, ORIGIN)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, token)
                .body(Body::from(
                    serde_json::json!({"password":PASSWORD}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn access(owner: &mut PgConnection, raw: &str, name: &str, db: &DatabaseOptions) {
    let mut login = PgConnection::connect_with(db.options()).await.unwrap();
    let raw_visible: bool = sqlx::query_scalar("SELECT has_schema_privilege($1, 'USAGE')")
        .bind(raw)
        .fetch_one(&mut login)
        .await
        .unwrap();
    assert!(!raw_visible);
    for suffix in ["web", "ingest"] {
        let granted: bool = sqlx::query_scalar("SELECT has_schema_privilege($1, $2, 'USAGE')")
            .bind(format!("{raw}_{suffix}"))
            .bind(name)
            .fetch_one(&mut *owner)
            .await
            .unwrap();
        assert!(!granted);
    }
    for query in [
        "DELETE FROM owner_access",
        "UPDATE owner_access SET singleton=false",
        "SELECT * FROM _sqlx_migrations",
        "CREATE TABLE elevated(id int)",
    ] {
        let error = sqlx::raw_sql(query).execute(&mut login).await.unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("42501")
        );
    }
    login.close().await.unwrap();
}

#[tokio::test]
async fn separate_login_role_persists_only_digests_and_honours_revocation_after_a_restart() {
    let prefix = new_prefix();
    let name = format!("{prefix}_auth");
    let password = new_prefix().replace('_', "").repeat(3);
    let mut owner = admin().await;
    run_roles(&mut owner, &prefix).await;
    setup(&mut owner, &name, &password).await;
    let db = DatabaseOptions::with_schema(&url_for(&name, &password), &name).unwrap();
    access(&mut owner, &prefix, &name, &db).await;

    let mut hash = Vec::new();
    hash_password(&mut PASSWORD.as_bytes(), &mut hash).unwrap();
    let hash = String::from_utf8(hash).unwrap();
    verify_login_after_preload(&db, hash.trim(), &mut owner, &name).await;
    verify_independent_deadlines(&db, hash.trim(), &mut owner).await;
    verify_session_limit(&db, hash.trim(), &mut owner).await;
    let first = web(&db, Some(hash.trim())).await;
    let sign_in = call(&first, "POST", "/api/v1/session", "").await;
    assert_eq!(sign_in.status(), StatusCode::OK);
    let cookie = sign_in.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let digest: Vec<u8> = sqlx::query_scalar("SELECT digest FROM owner_session")
        .fetch_one(&mut owner)
        .await
        .unwrap();
    assert_eq!(digest.len(), 32);
    let leaked = digest.iter().fold(
        String::from("__Host-telemetry_session="),
        |mut out, byte| {
            use std::fmt::Write as _;
            write!(out, "{byte:02x}").unwrap();
            out
        },
    );
    assert_ne!(leaked, cookie);
    drop(first);
    // Exercise the first activity after at least a minute of idle time.
    execute(
        &mut owner,
        "UPDATE owner_session SET idle_until=idle_until - interval '1 day'",
    )
    .await;
    let before: jiff_sqlx::Timestamp = sqlx::query_scalar("SELECT idle_until FROM owner_session")
        .fetch_one(&mut owner)
        .await
        .unwrap();
    let second = web(&db, Some(hash.trim())).await;
    assert_eq!(
        call(&second, "GET", "/api/v1/session", &leaked)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&second, "GET", "/api/v1/session", cookie)
            .await
            .status(),
        StatusCode::OK
    );
    let after: jiff_sqlx::Timestamp = sqlx::query_scalar("SELECT idle_until FROM owner_session")
        .fetch_one(&mut owner)
        .await
        .unwrap();
    assert!(after.to_jiff() > before.to_jiff());
    verify_overlapping_process(&db, hash.trim(), &second, cookie).await;
    drop(second);
    let third = web(&db, None).await;
    assert_eq!(
        call(&third, "GET", "/api/v1/session", cookie)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&third, "POST", "/api/v1/session", "").await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&third, "POST", "/api/v1/passkey/recover", "")
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    drop(third);

    execute(&mut owner, "SET search_path = public").await;
    execute(&mut owner,&format!("BEGIN; SELECT pg_advisory_xact_lock(hashtext('telemetry.roles'));
        DROP SCHEMA {name} CASCADE;
        DO $$ BEGIN EXECUTE format('REVOKE ALL ON DATABASE %I FROM {name}',current_database()); END $$;
        DROP ROLE {name}; COMMIT")).await;
    cleanup(&mut owner, &prefix).await;
}

async fn verify_overlapping_process(
    db: &DatabaseOptions,
    hash: &str,
    serving: &Router,
    cookie: &str,
) {
    // Railway can start the next process before it switches traffic.
    // This process saw the live session during its startup read.
    let overlapping = web(db, Some(hash)).await;
    assert_eq!(
        call(&overlapping, "GET", "/api/v1/session", cookie)
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        call(serving, "DELETE", "/api/v1/security/sessions", cookie)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&overlapping, "GET", "/api/v1/session", cookie)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&overlapping, "GET", "/api/v1/security", cookie)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    drop(overlapping);
}

async fn verify_login_after_preload(
    db: &DatabaseOptions,
    hash: &str,
    owner: &mut PgConnection,
    role: &str,
) {
    // Start the replacement before the old process has handled a login.
    let serving = web(db, Some(hash)).await;
    let replacement = web(db, Some(hash)).await;
    let receiver = web(db, Some(hash)).await;
    let signed_in = call(&serving, "POST", "/api/v1/session", "").await;
    assert_eq!(signed_in.status(), StatusCode::OK);
    let cookie = signed_in.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    // A replacement may receive either a normal read or a logout first.
    // The logout process has never seen the new cookie.
    assert_eq!(
        call(&receiver, "GET", "/api/v1/session", cookie)
            .await
            .status(),
        StatusCode::OK
    );
    let sibling = call(&serving, "POST", "/api/v1/session", "").await;
    let other = sibling.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();

    // On an unavailable store, a valid cookie gets no false confirmation.
    // A forged value must not require a query even in this state.
    execute(
        owner,
        &format!("REVOKE SELECT ON owner_session FROM {role}"),
    )
    .await;
    let denied = call(&replacement, "DELETE", "/api/v1/session", cookie).await;
    assert_eq!(denied.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(!denied.headers().contains_key(header::SET_COOKIE));
    let bogus = format!(
        "__Host-telemetry_session={}.{}",
        "7a".repeat(32),
        "5c".repeat(32)
    );
    assert_eq!(
        call(&replacement, "GET", "/api/v1/session", &bogus)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    execute(owner, &format!("GRANT SELECT ON owner_session TO {role}")).await;

    let logout = call(&replacement, "DELETE", "/api/v1/session", cookie).await;
    assert_eq!(logout.status(), StatusCode::NO_CONTENT);
    let restarted = web(db, Some(hash)).await;
    assert_eq!(
        call(&restarted, "GET", "/api/v1/session", other)
            .await
            .status(),
        StatusCode::OK
    );
    for process in [&restarted, &serving, &replacement, &receiver] {
        assert_eq!(
            call(process, "GET", "/api/v1/session", cookie)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            call(process, "GET", "/api/v1/security", cookie)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        call(&restarted, "DELETE", "/api/v1/session", other)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
}

async fn login_cookie(app: &Router, presented: &str) -> String {
    let reply = call(app, "POST", "/api/v1/session", presented).await;
    assert_eq!(reply.status(), StatusCode::OK);
    reply.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

async fn stored_times(
    owner: &mut PgConnection,
    digest: &[u8],
) -> (jiff::Timestamp, jiff::Timestamp) {
    let (absolute, idle): (jiff_sqlx::Timestamp, jiff_sqlx::Timestamp) =
        sqlx::query_as("SELECT expires_at, idle_until FROM owner_session WHERE digest = $1")
            .bind(digest)
            .fetch_one(owner)
            .await
            .unwrap();
    (absolute.to_jiff(), idle.to_jiff())
}

async fn verify_independent_deadlines(db: &DatabaseOptions, hash: &str, owner: &mut PgConnection) {
    let initial = web(db, Some(hash)).await;
    let a = login_cookie(&initial, "").await;
    let digest: Vec<u8> = sqlx::query_scalar("SELECT digest FROM owner_session")
        .fetch_one(&mut *owner)
        .await
        .unwrap();
    let b = login_cookie(&initial, "").await;
    drop(initial);
    sqlx::query(
        "UPDATE owner_session SET idle_until=idle_until - interval '20 days' WHERE digest=$1",
    )
    .bind(&digest)
    .execute(&mut *owner)
    .await
    .unwrap();
    let before = stored_times(owner, &digest).await;
    let serving = web(db, Some(hash)).await;
    let replacement = web(db, Some(hash)).await;
    assert_eq!(
        call(&serving, "GET", "/api/v1/session", &a).await.status(),
        StatusCode::OK
    );
    let renewed = stored_times(owner, &digest).await;
    assert_eq!(renewed.0, before.0);
    assert!(renewed.1.duration_since(before.1).as_secs() >= 19 * 86_400);
    assert_eq!(
        call(&replacement, "DELETE", "/api/v1/session", &b)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(stored_times(owner, &digest).await, renewed);
    // New login and cookie rotation must leave every surviving row alone too.
    let third = login_cookie(&replacement, "").await;
    let rotated = login_cookie(&replacement, &third).await;
    assert_eq!(stored_times(owner, &digest).await, renewed);
    let fresh = web(db, Some(hash)).await;
    for ended in [&b, &third] {
        assert_eq!(
            call(&fresh, "GET", "/api/v1/session", ended).await.status(),
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        call(&fresh, "GET", "/api/v1/session", &a).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        call(&fresh, "DELETE", "/api/v1/security/sessions", &rotated)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
}

async fn verify_session_limit(db: &DatabaseOptions, hash: &str, owner: &mut PgConnection) {
    // At capacity an expired row goes first. A replacement login must
    // reuse its own slot. Only the next distinct device evicts a live row.
    execute(
        owner,
        "INSERT INTO owner_session(digest,expires_at,idle_until)
        SELECT decode(lpad(to_hex(i),64,'0'),'hex'),
            now() + i * interval '1 day',
            now() + CASE WHEN i = 2 THEN interval '-1 day' ELSE interval '1 hour' END
        FROM generate_series(1,8) AS i",
    )
    .await;
    let app = web(db, Some(hash)).await;
    let first = login_cookie(&app, "").await;
    let rotated = login_cookie(&app, &first).await;
    let survivors = |bytes: &[Vec<u8>]| {
        (1..=8_u8)
            .filter(|i| {
                bytes
                    .iter()
                    .any(|digest| digest[..31].iter().all(|b| *b == 0) && digest.last() == Some(i))
            })
            .collect::<Vec<_>>()
    };
    let rows: Vec<Vec<u8>> = sqlx::query_scalar("SELECT digest FROM owner_session")
        .fetch_all(&mut *owner)
        .await
        .unwrap();
    assert_eq!(rows.len(), 8);
    assert_eq!(survivors(&rows), vec![1, 3, 4, 5, 6, 7, 8]);
    let second = login_cookie(&app, "").await;
    let rows: Vec<Vec<u8>> = sqlx::query_scalar("SELECT digest FROM owner_session")
        .fetch_all(&mut *owner)
        .await
        .unwrap();
    assert_eq!(rows.len(), 8);
    assert_eq!(survivors(&rows), vec![3, 4, 5, 6, 7, 8]);
    assert_eq!(
        call(&app, "GET", "/api/v1/session", &rotated)
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        call(&app, "DELETE", "/api/v1/security/sessions", &second)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
}
