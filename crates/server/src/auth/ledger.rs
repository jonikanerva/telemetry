//! The one web process keeps a bounded working set. Durable changes
//! commit under the same lock as publication. An interrupted commit
//! invalidates the cache, so a failed logout cannot revive a session.
use std::time::Duration;

use jiff::Timestamp;
use jiff_sqlx::ToSqlx;
use passki::StoredPasskey;
use serde::{Deserialize, Serialize};
use sqlx::{Connection, PgConnection};
use tokio::sync::{Mutex, MutexGuard};
use tokio::time::timeout;

use super::clock::{Clock, Now};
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
    pub keys: Vec<Key>,
    pub sessions: SessionStore,
    // Invalidates all outstanding ceremonies on recovery or revocation.
    pub generation: u64,
    revision: i64,
}

impl Book {
    fn empty(limits: SessionLimits) -> Self {
        Self {
            keys: vec![],
            sessions: SessionStore::new(limits),
            generation: 0,
            revision: 0,
        }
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
        if let Some(db) = &self.db {
            let next_revision = timeout(READ_DEADLINE, save(db, &next, now, &mut guard))
                .await
                .map_err(|_| UNAVAILABLE)??;
            next.revision = next_revision;
        }
        *guard = Some(next);
        Ok(result)
    }

    pub async fn touch(
        &self,
        clock: &dyn Clock,
        token: &SessionToken,
    ) -> Result<Option<(Deadlines, Now)>> {
        let mut guard = self.lock(clock).await?;
        let book = guard.as_mut().ok_or(BROKEN)?;
        let now = clock.now();
        let Some(old) = book.sessions.active(token, now) else {
            return Ok(None);
        };
        let deadlines = book.sessions.touch(token, now).ok_or(BROKEN)?;
        // A page can issue several reads at once. Persist at most once
        // per UTC minute per session. A restart may shorten the idle
        // window by under a minute. It can never extend it.
        if let Some(db) = &self.db
            && now.wall_at(deadlines.idle).as_second().div_euclid(60)
                > now.wall_at(old.idle).as_second().div_euclid(60)
            && let Err(error) = persist_idle(db, token, now.wall_at(deadlines.idle)).await
        {
            *guard = None;
            return Err(error);
        }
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
    let owner =
        sqlx::query!("SELECT revision, credentials FROM owner_access WHERE singleton FOR SHARE")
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

async fn persist_idle(db: &DatabaseOptions, token: &SessionToken, idle: Timestamp) -> Result<()> {
    timeout(READ_DEADLINE, async {
        let mut conn = connection(db).await?;
        let digest = token.digest();
        let result = sqlx::query!(
            "UPDATE owner_session SET idle_until = LEAST(expires_at, $2) WHERE digest = $1",
            digest.as_slice(),
            idle.to_sqlx() as _
        )
        .execute(&mut conn)
        .await
        .map_err(|_| UNAVAILABLE)?;
        if result.rows_affected() != 1 {
            return Err(UNAVAILABLE);
        }
        Ok(())
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}
