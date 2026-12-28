// src/adapters/sqlite_share_repository.rs
//! SQLite store for graph shares (`/api/graph-export/share`, `/shared/{id}`).
//!
//! A share used to live in a `HashMap` that each actix worker built for itself
//! inside `configure_routes`, so a share made on one worker was not found on
//! another, and every share was lost on restart while its file stayed in
//! `data/shared/`. One store, opened once in `AppState::new` and handed to every
//! worker, fixes both.
//!
//! ## Persistence choice
//!
//! `tokio-rusqlite`, the same posture as the enrichment, canary and KPI
//! adapters: worker-thread `call` serialisation, a self-bootstrapping schema,
//! `Arc<Connection>` sharing, and its own file (`data/shares.sqlite3`).
//!
//! The record is the serialised [`SharedGraph`]. The columns the handlers
//! decide on (`creator_id`, `expires_at_ms`, `access_count`, `max_access_count`)
//! are real columns, so the access claim and the owner-only delete are single
//! statements and cannot race across workers. `access_count` is authoritative in
//! its column; the copy inside `record` is overwritten on every read.

use std::path::Path;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use tokio_rusqlite::Connection;
use uuid::Uuid;
use visionclaw_domain::models::graph_export::SharedGraph;

/// Embedded schema, applied idempotently on [`SqliteShareRepository::open`].
pub const CREATE_SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous  = NORMAL;
PRAGMA temp_store   = MEMORY;

CREATE TABLE IF NOT EXISTS schema_migrations (
    id          TEXT PRIMARY KEY,
    applied_at  INTEGER NOT NULL DEFAULT (unixepoch())
);

CREATE TABLE IF NOT EXISTS shared_graphs (
    id                TEXT    PRIMARY KEY,
    creator_id        TEXT,
    expires_at_ms     INTEGER,
    access_count      INTEGER NOT NULL DEFAULT 0,
    max_access_count  INTEGER,
    record            TEXT    NOT NULL
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS shared_graphs_expiry_idx ON shared_graphs(expires_at_ms);

INSERT OR IGNORE INTO schema_migrations (id) VALUES ('0001_shared_graphs');
"#;

/// A share-store failure.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ShareStoreError {
    /// The database refused or failed the operation.
    #[error("db: {0}")]
    Database(String),
    /// A stored record did not round-trip through serde.
    #[error("record: {0}")]
    Record(String),
    /// A new share must name its creator.
    #[error("a share must have a creator")]
    NoCreator,
}

/// Result alias for the share store.
pub type Result<T> = std::result::Result<T, ShareStoreError>;

fn map_db_err<E: std::fmt::Display>(e: E) -> ShareStoreError {
    ShareStoreError::Database(e.to_string())
}

/// The outcome of [`SqliteShareRepository::claim_access`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessClaim {
    /// The access was counted.
    Granted,
    /// The share has used every access it allows.
    LimitReached,
    /// No such share.
    NotFound,
}

/// Durable, process-wide graph-share store.
#[derive(Clone)]
pub struct SqliteShareRepository {
    conn: Arc<Connection>,
}

impl SqliteShareRepository {
    /// Close the database and wait until it is closed, so a test that opens
    /// the file again does not race the close that a drop only starts.
    #[cfg(test)]
    pub(crate) async fn close(self) {
        self.conn
            .as_ref()
            .clone()
            .close()
            .await
            .expect("close the store");
    }

    /// Open (creating when absent) the store at `db_path`.
    pub async fn open(db_path: &Path) -> Result<Self> {
        let conn = Connection::open(db_path).await.map_err(map_db_err)?;
        conn.call(|c| -> rusqlite::Result<_> {
            super::sqlite_wal::wait_and_use_wal(c)?;
            c.execute_batch(CREATE_SCHEMA)?;
            Ok(())
        })
        .await
        .map_err(map_db_err)?;
        Ok(Self {
            conn: Arc::new(conn),
        })
    }

    /// Record a new share. A second insert with the same id replaces the first. A share with no
    /// creator is refused: nobody could ever delete it.
    pub async fn insert(&self, share: &SharedGraph) -> Result<()> {
        if share.creator_id.is_none() {
            return Err(ShareStoreError::NoCreator);
        }
        let record =
            serde_json::to_string(share).map_err(|e| ShareStoreError::Record(e.to_string()))?;
        let id = share.id.to_string();
        let creator = share.creator_id.clone();
        let expires = share.expires_at.map(|t| t.timestamp_millis());
        let count = i64::from(share.access_count);
        let max = share.max_access_count.map(i64::from);
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                c.execute(
                    "INSERT OR REPLACE INTO shared_graphs
                         (id, creator_id, expires_at_ms, access_count, max_access_count, record)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    rusqlite::params![id, creator, expires, count, max, record],
                )?;
                Ok(())
            })
            .await
            .map_err(map_db_err)
    }

    /// The share with `id`, when one is stored. Expired shares are returned too;
    /// the handler answers them with 410.
    pub async fn get(&self, id: Uuid) -> Result<Option<SharedGraph>> {
        let key = id.to_string();
        let row: Option<(String, i64)> = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT record, access_count FROM shared_graphs WHERE id = ?1",
                )?;
                let mut rows = stmt.query(rusqlite::params![key])?;
                match rows.next()? {
                    Some(r) => Ok(Some((r.get(0)?, r.get(1)?))),
                    None => Ok(None),
                }
            })
            .await
            .map_err(map_db_err)?;
        row.map(|(record, count)| {
            let mut share: SharedGraph = serde_json::from_str(&record)
                .map_err(|e| ShareStoreError::Record(e.to_string()))?;
            share.access_count = u32::try_from(count).unwrap_or(u32::MAX);
            Ok(share)
        })
        .transpose()
    }

    /// Count one access, in one statement, unless the share has used every access
    /// it allows. Two workers claiming the last access cannot both win.
    pub async fn claim_access(&self, id: Uuid) -> Result<AccessClaim> {
        let key = id.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let updated = c.execute(
                    "UPDATE shared_graphs SET access_count = access_count + 1
                     WHERE id = ?1
                       AND (max_access_count IS NULL OR access_count < max_access_count)",
                    rusqlite::params![key],
                )?;
                if updated > 0 {
                    return Ok(AccessClaim::Granted);
                }
                let exists: bool = c
                    .prepare_cached("SELECT 1 FROM shared_graphs WHERE id = ?1")?
                    .exists(rusqlite::params![key])?;
                Ok(if exists {
                    AccessClaim::LimitReached
                } else {
                    AccessClaim::NotFound
                })
            })
            .await
            .map_err(map_db_err)
    }

    /// Withdraw the share with `id` for deletion when `caller` is its recorded creator, returning
    /// it: from now on it is served to nobody. Its row stays until its files are gone
    /// ([`Self::delete_row`]). Anyone else, an anonymous caller, and a share with no recorded
    /// creator get `None`, the same answer as a share that does not exist.
    pub async fn withdraw_owned(
        &self,
        id: Uuid,
        caller: Option<&str>,
    ) -> Result<Option<SharedGraph>> {
        match caller {
            Some(caller) => self.withdraw(id, Some(caller.to_string())).await,
            None => Ok(None),
        }
    }

    /// Withdraw a legacy share that has no recorded creator. A share with a creator is never
    /// withdrawn here (`None`), so only [`withdraw_owned`](Self::withdraw_owned) does it.
    /// The handler allows this to power users only; without it a creator-less share made
    /// before creators were required could never be deleted.
    pub async fn withdraw_unowned(&self, id: Uuid) -> Result<Option<SharedGraph>> {
        self.withdraw(id, None).await
    }

    /// Expire the share now, in one statement, if its creator is `creator`. It is also left no
    /// access, for a read that had passed the expiry check before this.
    async fn withdraw(&self, id: Uuid, creator: Option<String>) -> Result<Option<SharedGraph>> {
        let Some(mut share) = self.get(id).await? else {
            return Ok(None);
        };
        let expired = Utc::now() - chrono::Duration::seconds(1);
        share.expires_at = Some(expired);
        let record =
            serde_json::to_string(&share).map_err(|e| ShareStoreError::Record(e.to_string()))?;
        let (key, expired) = (id.to_string(), expired.timestamp_millis());
        let changed = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                Ok(c.execute(
                    "UPDATE shared_graphs
                     SET record = ?3, expires_at_ms = ?4, max_access_count = 0
                     WHERE id = ?1 AND creator_id IS ?2",
                    rusqlite::params![key, creator, record, expired],
                )?)
            })
            .await
            .map_err(map_db_err)?;
        Ok((changed > 0).then_some(share))
    }

    /// The shares whose time has passed. The sweep removes each one's files and then its row
    /// with [`Self::delete_row`]. A row that cannot be read is left where it is.
    pub async fn expired(&self, now: DateTime<Utc>) -> Result<Vec<SharedGraph>> {
        let cutoff = now.timestamp_millis();
        let records: Vec<String> = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare(
                    "SELECT record FROM shared_graphs
                     WHERE expires_at_ms IS NOT NULL AND expires_at_ms < ?1",
                )?;
                let rows = stmt.query_map(rusqlite::params![cutoff], |r| r.get(0))?;
                rows.collect()
            })
            .await
            .map_err(map_db_err)?;
        Ok(records
            .iter()
            .filter_map(|r| {
                serde_json::from_str::<SharedGraph>(r)
                    // Neither the record nor the parser's message, which quotes it.
                    .map_err(|_| log::warn!("an expired share record cannot be read and is kept"))
                    .ok()
            })
            .collect())
    }

    /// Delete the row of the share `id`, whose files are gone.
    pub async fn delete_row(&self, id: Uuid) -> Result<()> {
        let key = id.to_string();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                c.execute(
                    "DELETE FROM shared_graphs WHERE id = ?1",
                    rusqlite::params![key],
                )?;
                Ok(())
            })
            .await
            .map_err(map_db_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use visionclaw_domain::models::graph_export::{ExportFormat, NewSharedGraph};

    fn share(creator: Option<&str>, max: Option<u32>) -> SharedGraph {
        let mut s = SharedGraph::new(NewSharedGraph {
            title: "t".into(),
            description: None,
            creator_id: creator.map(str::to_string),
            file_path: "/tmp/share.json".into(),
            file_size: 3,
            compressed: true,
            original_format: ExportFormat::Json,
            node_count: 1,
            edge_count: 0,
        });
        s.max_access_count = max;
        s
    }

    /// A row as written before every share had a creator: no `creator_id`. The store no longer
    /// writes one, so the test puts it in directly.
    async fn insert_legacy_row(store: &SqliteShareRepository, s: &SharedGraph) {
        let record = serde_json::to_string(s).unwrap();
        let id = s.id.to_string();
        store
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                c.execute(
                    "INSERT INTO shared_graphs
                         (id, creator_id, expires_at_ms, access_count, max_access_count, record)
                     VALUES (?1, NULL, NULL, 0, NULL, ?2)",
                    rusqlite::params![id, record],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    /// VC-19 residual: a share with no creator could never be deleted by anyone. New shares
    /// therefore always carry one.
    #[tokio::test]
    async fn a_share_without_a_creator_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteShareRepository::open(&dir.path().join("s.sqlite3"))
            .await
            .unwrap();
        let s = share(None, None);
        assert!(store.insert(&s).await.is_err());
        assert!(store.get(s.id).await.unwrap().is_none());
    }

    /// A legacy share with no creator may be deleted (by a power user, the handler's rule);
    /// a share with a creator is never deleted this way.
    #[tokio::test]
    async fn only_a_legacy_unowned_share_is_deleted_without_its_creator() {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteShareRepository::open(&dir.path().join("s.sqlite3"))
            .await
            .unwrap();
        let owned = share(Some("a"), None);
        let legacy = share(None, None);
        store.insert(&owned).await.unwrap();
        insert_legacy_row(&store, &legacy).await;
        assert!(store.withdraw_unowned(owned.id).await.unwrap().is_none());
        assert!(store.get(owned.id).await.unwrap().is_some());
        assert!(store.withdraw_unowned(legacy.id).await.unwrap().is_some());
        assert!(store.get(legacy.id).await.unwrap().unwrap().is_expired());
    }

    #[tokio::test]
    async fn a_share_survives_reopening_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shares.sqlite3");
        let s = share(Some("a"), None);
        {
            let store = SqliteShareRepository::open(&path).await.unwrap();
            store.insert(&s).await.unwrap();
            store.close().await;
        }
        let reopened = SqliteShareRepository::open(&path).await.unwrap();
        let got = reopened
            .get(s.id)
            .await
            .unwrap()
            .expect("share after restart");
        assert_eq!(got.id, s.id);
        assert_eq!(got.creator_id.as_deref(), Some("a"));
        assert_eq!(got.file_path, s.file_path);
    }

    #[tokio::test]
    async fn the_access_limit_is_counted_in_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteShareRepository::open(&dir.path().join("s.sqlite3"))
            .await
            .unwrap();
        let s = share(Some("a"), Some(2));
        store.insert(&s).await.unwrap();
        assert_eq!(
            store.claim_access(s.id).await.unwrap(),
            AccessClaim::Granted
        );
        assert_eq!(
            store.claim_access(s.id).await.unwrap(),
            AccessClaim::Granted
        );
        assert_eq!(
            store.claim_access(s.id).await.unwrap(),
            AccessClaim::LimitReached
        );
        assert_eq!(store.get(s.id).await.unwrap().unwrap().access_count, 2);
        assert_eq!(
            store.claim_access(Uuid::new_v4()).await.unwrap(),
            AccessClaim::NotFound
        );
    }

    #[tokio::test]
    async fn only_the_creator_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteShareRepository::open(&dir.path().join("s.sqlite3"))
            .await
            .unwrap();
        let owned = share(Some("a"), None);
        let orphan = share(None, None);
        store.insert(&owned).await.unwrap();
        insert_legacy_row(&store, &orphan).await;
        assert!(store
            .withdraw_owned(owned.id, None)
            .await
            .unwrap()
            .is_none());
        assert!(store
            .withdraw_owned(owned.id, Some("b"))
            .await
            .unwrap()
            .is_none());
        assert!(store
            .withdraw_owned(orphan.id, Some("a"))
            .await
            .unwrap()
            .is_none());
        assert!(store
            .withdraw_owned(owned.id, Some("a"))
            .await
            .unwrap()
            .is_some());
        assert!(store.get(owned.id).await.unwrap().unwrap().is_expired());
        assert!(store.get(orphan.id).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn expired_shares_are_listed_and_deleted_one_by_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteShareRepository::open(&dir.path().join("s.sqlite3"))
            .await
            .unwrap();
        let mut old = share(Some("a"), None);
        old.expires_at = Some(Utc::now() - chrono::Duration::hours(1));
        let live = share(Some("a"), None);
        store.insert(&old).await.unwrap();
        store.insert(&live).await.unwrap();
        let expired = store.expired(Utc::now()).await.unwrap();
        assert_eq!(expired.iter().map(|s| s.id).collect::<Vec<_>>(), [old.id]);
        store.delete_row(old.id).await.unwrap();
        assert!(store.get(old.id).await.unwrap().is_none());
        assert!(store.get(live.id).await.unwrap().is_some());
    }

    /// The sweep goes on while the server runs: a share that expires later loses its file too.
    #[tokio::test]
    async fn the_sweep_removes_the_file_of_a_share_that_expires_while_it_runs() {
        use crate::services::share_contents::sweep_expired_shares_every;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(
            SqliteShareRepository::open(&dir.path().join("s.sqlite3"))
                .await
                .unwrap(),
        );
        let sweep = sweep_expired_shares_every(store.clone(), std::time::Duration::from_millis(20));
        let file = dir.path().join("old.json.gz");
        std::fs::write(&file, b"x").unwrap();
        let mut old = share(Some("a"), None);
        old.file_path = file.to_string_lossy().into_owned();
        old.expires_at = Some(Utc::now() + chrono::Duration::milliseconds(100));
        store.insert(&old).await.unwrap();
        assert!(file.exists());
        let until = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while file.exists() && tokio::time::Instant::now() < until {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        sweep.abort();
        assert!(!file.exists(), "the file outlived its share");
        assert!(store.get(old.id).await.unwrap().is_none());
    }

    /// A file that cannot be removed keeps its row, so that a later sweep tries again.
    #[tokio::test]
    async fn a_share_whose_file_cannot_be_removed_is_kept_for_the_next_sweep() {
        use crate::services::share_contents::sweep_expired_shares;
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteShareRepository::open(&dir.path().join("s.sqlite3"))
            .await
            .unwrap();
        // A folder that holds something cannot be unlinked as a file.
        let stuck = dir.path().join("stuck.json");
        std::fs::create_dir_all(stuck.join("inside")).unwrap();
        let mut kept = share(Some("a"), None);
        kept.file_path = stuck.to_string_lossy().into_owned();
        kept.expires_at = Some(Utc::now() - chrono::Duration::hours(1));
        let mut gone = share(Some("a"), None);
        gone.file_path = dir.path().join("gone.json").to_string_lossy().into_owned();
        gone.expires_at = kept.expires_at;
        store.insert(&kept).await.unwrap();
        store.insert(&gone).await.unwrap();

        sweep_expired_shares(&store).await;
        let row = store.get(kept.id).await.unwrap().expect("the row is kept");
        assert!(row.is_expired(), "and is still not to be read");
        assert!(store.get(gone.id).await.unwrap().is_none(), "gone already");

        std::fs::remove_dir_all(&stuck).unwrap();
        std::fs::write(&stuck, b"x").unwrap();
        sweep_expired_shares(&store).await;
        assert!(!stuck.exists());
        assert!(store.get(kept.id).await.unwrap().is_none());
    }
}
