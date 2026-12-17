//! Shared by the SQL integration tests, never compiled into a service.
//! The local launcher supplies the exact loopback target and one-run CA.
//! Only the Neon test launcher selects a remote host, independently of
//! the connection string. Neither launcher accepts routing overrides.
use sqlx::postgres::PgConnectOptions;

pub fn checked_url() -> String {
    let url = std::env::var("TEST_DATABASE_URL").expect("Use the project's database test tasks");
    let local = std::env::var("TEST_POSTGRES_LOCAL_TARGET").ok();
    let neon = std::env::var("TEST_NEON_HOST").ok();
    assert!(
        allowed(&url, local.as_deref(), neon.as_deref()),
        "Database URL does not match the selected isolated test server"
    );
    url
}

fn allowed(url: &str, local: Option<&str>, neon: Option<&str>) -> bool {
    let Some((password, target)) = url
        .strip_prefix("postgresql://neondb_owner:")
        .and_then(|v| v.split_once('@'))
    else {
        return false;
    };
    if password.is_empty() || password.contains(['/', '?', '#']) {
        return false;
    }
    let Ok(parsed) = url.parse::<PgConnectOptions>() else {
        return false;
    };
    match (local, neon) {
        (Some(expected), None) => {
            target == expected
                && parsed.get_host() == "localhost"
                && target.starts_with("localhost:")
                && target.contains("/neondb?sslrootcert=/")
                && target.ends_with("/ca.crt")
                && !target.contains(['&', '#', '%', '@'])
        }
        (None, Some(host)) => {
            let Some((authority, params)) = target.split_once("/neondb?") else {
                return false;
            };
            authority == host
                && parsed.get_host() == host
                && host.starts_with("ep-")
                && host.ends_with(".neon.tech")
                && !host.contains("-pooler.")
                && params.split('&').all(|p| {
                    matches!(
                        p,
                        "sslmode=require" | "sslmode=verify-full" | "channel_binding=require"
                    )
                })
        }
        _ => false,
    }
}

#[test]
fn accepts_only_the_selected_test_target() {
    let local = "localhost:14321/neondb?sslrootcert=/tmp/example/ca.crt";
    let host = "ep-synthetic-test.example.neon.tech";
    let remote = format!("{host}/neondb?sslmode=verify-full&channel_binding=require");
    let url = |suffix: &str| format!("postgresql://neondb_owner:fixture@{suffix}");
    assert!(allowed(&url(local), Some(local), None));
    assert!(allowed(&url(&remote), None, Some(host)));
    assert!(!allowed(&url(&remote), Some(local), None));
    assert!(!allowed(&url(local), None, None));
    assert!(!allowed(&url(&remote), None, None));
    assert!(!allowed("not a url", Some(local), None));
    for other in [
        "ep-different.example.neon.tech",
        "ep-different-pooler.example.neon.tech",
        "EP-DIFFERENT.EXAMPLE.NEON.TECH",
    ] {
        assert!(!allowed(
            &url(&format!("{other}/neondb?sslmode=require")),
            None,
            Some(host)
        ));
        for suffix in [
            format!("&host={other}"),
            format!("&options=endpoint%3D{other}"),
        ] {
            assert!(!allowed(
                &url(&format!("{remote}{suffix}")),
                None,
                Some(host)
            ));
            assert!(!allowed(
                &url(&format!("{local}{suffix}")),
                Some(local),
                None
            ));
        }
    }
}
