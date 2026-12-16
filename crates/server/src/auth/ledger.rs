//! The one web process keeps a bounded working set. Durable changes
//! commit under the same lock as publication. An interrupted commit
//! invalidates the cache, so a failed logout cannot revive a session.
use std::time::Duration;

use axum::http::HeaderMap;
use jiff::Timestamp;
use jiff_sqlx::ToSqlx;
use passki::StoredPasskey;
use serde::{Deserialize, Serialize};
use sqlx::{Connection, PgConnection};
use tokio::sync::{Mutex, MutexGuard};
use tokio::time::timeout;

use super::clock::{Clock, Now};
use super::cookie;
use super::store::{Deadlines, SessionLimits, SessionStore};
use super::token::SessionToken;
use crate::battery::postgres::{DatabaseOptions, READ_DEADLINE};
use crate::problem::ProblemCode;

pub(super) type Result<T> = std::result::Result<T, ProblemCode>;
pub(super) const MAX_KEYS: usize = 8;
pub(super) const SCHEMA: &str = "telemetry_auth";
const UNAVAILABLE: ProblemCode = ProblemCode::DatabaseUnavailable;
const BROKEN: ProblemCode = ProblemCode::DataContractViolation;

/// `id` is an opaque local handle for the settings page. Neither the
/// credential ID nor the user handle needs to appear in the key list.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Key {
    pub id: String,
    pub name: String,
    pub owner: Vec<u8>,
    pub passkey: StoredPasskey,
}

#[derive(Clone)]
pub(super) struct Book {
    pub cookie_key: Option<cookie::Key>,
    pub keys: Vec<Key>,
    pub sessions: SessionStore,
    // Invalidates all outstanding ceremonies on recovery or revocation.
    pub generation: u64,
    revision: i64,
}

impl Book {
    fn empty(limits: SessionLimits) -> Self {
        Self {
            cookie_key: None,
            keys: vec![],
            sessions: SessionStore::new(limits),
            generation: 0,
            revision: 0,
        }
    }

    pub fn presented(&self, headers: &HeaderMap) -> cookie::Presented {
        cookie::verified(headers, self.cookie_key.as_ref())
    }

    pub fn invalidate(&mut self) {
        self.sessions.clear();
        self.generation = self.generation.wrapping_add(1);
    }
}

pub(super) struct Ledger {
    db: Option<DatabaseOptions>,
    current: Mutex<Option<Book>>,
}

impl Ledger {
    pub fn new(db: Option<DatabaseOptions>, limits: SessionLimits) -> Self {
        let initial = db.is_none().then(|| Book::empty(limits));
        Self {
            db,
            current: Mutex::new(initial),
        }
    }

    async fn lock(&self, clock: &dyn Clock) -> Result<MutexGuard<'_, Option<Book>>> {
        let mut current = timeout(READ_DEADLINE, self.current.lock())
            .await
            .map_err(|_| ProblemCode::ServiceBusy)?;
        if current.is_none() {
            let db = self.db.as_ref().ok_or(BROKEN)?;
            *current = Some(
                timeout(READ_DEADLINE, load(db, clock))
                    .await
                    .map_err(|_| UNAVAILABLE)??,
            );
        }
        Ok(current)
    }

    pub async fn read<T>(&self, clock: &dyn Clock, read: impl FnOnce(&Book) -> T) -> Result<T> {
        let guard = self.lock(clock).await?;
        Ok(read(guard.as_ref().ok_or(BROKEN)?))
    }

    // Only the commit can make unconfirmed state visible after a cancelled
    // request. Leave the cache empty across that await, never on a failed
    // validation. An epoch change invalidates pending QR and key operations.
    pub async fn change<T>(
        &self,
        clock: &dyn Clock,
        change: impl FnOnce(&mut Book, Now) -> Result<T>,
    ) -> Result<T> {
        let mut guard = self.lock(clock).await?;
        let mut next = guard.as_ref().ok_or(BROKEN)?.clone();
        let now = clock.now();
        let result = change(&mut next, now)?;
        self.publish(&mut guard, next, now).await?;
        Ok(result)
    }

    async fn publish(&self, guard: &mut Option<Book>, mut next: Book, now: Now) -> Result<()> {
        if let Some(db) = &self.db {
            next.revision = timeout(READ_DEADLINE, save(db, &next, now, guard))
                .await
                .map_err(|_| UNAVAILABLE)??;
        }
        *guard = Some(next);
        Ok(())
    }

    // Only issued cookies may cause a read on a local miss. A replacement
    // can preload its cache before the serving instance commits a login.
    // The owner revision in save() orders a later change against the read.
    async fn resolve(
        &self,
        clock: &dyn Clock,
        headers: &HeaderMap,
        book: &mut Book,
    ) -> Result<Option<SessionToken>> {
        let presented = book.presented(headers);
        let Some(token) = presented.token() else {
            return Ok(None);
        };
        if let Some(db) = &self.db
            && book.sessions.active(token, clock.now()).is_none()
        {
            let mut fresh = timeout(READ_DEADLINE, load(db, clock))
                .await
                .map_err(|_| UNAVAILABLE)??;
            // Another process can extend an idle deadline without changing
            // the owner revision. Always use the rows we just read.
            if fresh.revision == book.revision {
                fresh.generation = book.generation;
            }
            *book = fresh;
        }
        Ok(Some(token.clone()))
    }

    pub async fn revoke(&self, clock: &dyn Clock, headers: &HeaderMap) -> Result<bool> {
        let mut guard = self.lock(clock).await?;
        let book = guard.as_mut().ok_or(BROKEN)?;
        let Some(token) = self.resolve(clock, headers, book).await? else {
            return Ok(false);
        };
        let mut next = book.clone();
        if !next.sessions.remove(&token) {
            // Either a memory-only session, or absence was just confirmed
            // against the committed store for this revision.
            return Ok(false);
        }
        self.publish(&mut guard, next, clock.now()).await?;
        Ok(true)
    }

    pub async fn touch(
        &self,
        clock: &dyn Clock,
        headers: &HeaderMap,
    ) -> Result<Option<(Deadlines, Now)>> {
        let mut guard = self.lock(clock).await?;
        let book = guard.as_mut().ok_or(BROKEN)?;
        let Some(token) = self.resolve(clock, headers, book).await? else {
            return Ok(None);
        };
        let token = &token;
        let now = clock.now();
        // A cache hit is only a prefilter. A replacement process may
        // have loaded this row just before the serving process revoked it.
        // Confirm every hit against the committed store, even when the
        // idle deadline does not need another write.
        let Some(old) = book.sessions.active(token, now) else {
            return Ok(None);
        };
        if let Some(db) = &self.db {
            let idle = (now.mono + book.sessions.limits().idle).min(old.absolute);
            if !authorize(db, token, now.wall, now.wall_at(idle)).await? {
                *guard = None;
                return Ok(None);
            }
        }
        let deadlines = book.sessions.touch(token, now).ok_or(BROKEN)?;
        Ok(Some((deadlines, now)))
    }

    #[cfg(feature = "test-server")]
    pub async fn reset(&self) {
        *self.current.lock().await = Some(Book::empty(SessionLimits::OWNER));
    }
}

async fn connection(db: &DatabaseOptions) -> Result<PgConnection> {
    PgConnection::connect_with(db.options())
        .await
        .map_err(|_| UNAVAILABLE)
}

async fn load(db: &DatabaseOptions, clock: &dyn Clock) -> Result<Book> {
    let mut conn = connection(db).await?;
    let mut tx = conn.begin().await.map_err(|_| UNAVAILABLE)?;
    let owner = sqlx::query!(
        "SELECT revision, credentials, cookie_key FROM owner_access WHERE singleton FOR SHARE"
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| UNAVAILABLE)?;
    let keys: Vec<Key> = serde_json::from_value(owner.credentials).map_err(|_| BROKEN)?;
    if keys.len() > MAX_KEYS {
        return Err(BROKEN);
    }
    let rows = sqlx::query!(r#"SELECT digest, expires_at AS "expires_at: jiff_sqlx::Timestamp",
        idle_until AS "idle_until: jiff_sqlx::Timestamp" FROM owner_session ORDER BY expires_at LIMIT 9"#)
        .fetch_all(&mut *tx).await.map_err(|_| UNAVAILABLE)?;
    tx.commit().await.map_err(|_| UNAVAILABLE)?;
    let now = clock.now();
    let mut sessions = SessionStore::new(SessionLimits::OWNER);
    for row in rows {
        let until = row.idle_until.to_jiff();
        if until <= now.wall {
            continue;
        }
        let deadlines = restore_deadlines(now, row.expires_at.to_jiff(), until)?;
        if !sessions.restore(row.digest.try_into().map_err(|_| BROKEN)?, deadlines) {
            return Err(BROKEN);
        }
    }
    // A cold load always severs any in-flight requests of an earlier cache.
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|_| ProblemCode::InternalError)?;
    Ok(Book {
        cookie_key: Some(cookie::Key::from_bytes(&owner.cookie_key).ok_or(BROKEN)?),
        keys,
        sessions,
        generation: u64::from_ne_bytes(bytes),
        revision: owner.revision,
    })
}

fn restore_deadlines(now: Now, absolute: Timestamp, idle: Timestamp) -> Result<Deadlines> {
    let remaining = |until: Timestamp, limit: Duration| -> Result<_> {
        let value = Duration::try_from(until.duration_since(now.wall)).map_err(|_| BROKEN)?;
        Ok(now.mono + value.min(limit))
    };
    Ok(Deadlines {
        absolute: remaining(absolute, SessionLimits::OWNER.absolute)?,
        idle: remaining(idle, SessionLimits::OWNER.idle)?,
    })
}

async fn save(
    db: &DatabaseOptions,
    next: &Book,
    now: Now,
    cache: &mut Option<Book>,
) -> Result<i64> {
    let mut conn = connection(db).await?;
    let mut tx = conn.begin().await.map_err(|_| UNAVAILABLE)?;
    let keys = serde_json::to_value(&next.keys).map_err(|_| BROKEN)?;
    let changed = sqlx::query_scalar!("UPDATE owner_access SET revision = revision + 1, credentials = $1 WHERE singleton AND revision = $2 RETURNING revision", keys, next.revision)
        .fetch_optional(&mut *tx).await.map_err(|_| UNAVAILABLE)?;
    let Some(revision) = changed else {
        *cache = None;
        return Err(UNAVAILABLE);
    };
    // At most eight digests. Replace them atomically with the key changes.
    sqlx::query!("DELETE FROM owner_session")
        .execute(&mut *tx)
        .await
        .map_err(|_| UNAVAILABLE)?;
    for (digest, deadlines) in next.sessions.entries() {
        if deadlines.idle <= now.mono {
            continue;
        }
        sqlx::query!(
            "INSERT INTO owner_session (digest, expires_at, idle_until) VALUES ($1, $2, $3)",
            digest.as_slice(),
            now.wall_at(deadlines.absolute).to_sqlx() as _,
            now.wall_at(deadlines.idle).to_sqlx() as _
        )
        .execute(&mut *tx)
        .await
        .map_err(|_| UNAVAILABLE)?;
    }
    *cache = None;
    tx.commit().await.map_err(|_| UNAVAILABLE)?;
    Ok(revision)
}

// Keep the read and optional extension in a single database statement.
// The row lock orders an overlapping revocation. Never resurrect an
// expired or missing session. Even a failed query denies the request.
async fn authorize(
    db: &DatabaseOptions,
    token: &SessionToken,
    at: Timestamp,
    idle: Timestamp,
) -> Result<bool> {
    timeout(READ_DEADLINE, async {
        let mut conn = connection(db).await?;
        let digest = token.digest();
        sqlx::query_scalar!(
            r#"WITH live AS MATERIALIZED (
                   SELECT digest, idle_until, expires_at
                   FROM owner_session
                   WHERE digest = $1 AND idle_until > $2 AND expires_at > $2
                   FOR UPDATE
               ), renewed AS (
                   UPDATE owner_session AS s
                   SET idle_until = LEAST(live.expires_at, $3::timestamptz)
                   FROM live
                   WHERE s.digest = live.digest
                     AND date_trunc('minute', live.idle_until)
                          < date_trunc('minute', LEAST(live.expires_at, $3::timestamptz))
               )
               SELECT EXISTS(SELECT FROM live) AS "active!""#,
            digest.as_slice(),
            at.to_sqlx() as _,
            idle.to_sqlx() as _
        )
        .fetch_one(&mut conn)
        .await
        .map_err(|_| UNAVAILABLE)
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}
