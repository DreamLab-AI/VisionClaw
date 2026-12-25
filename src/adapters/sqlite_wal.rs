//! Switching a store's file to the write-ahead log, which every SQLite store here uses.

use rusqlite::{Connection, ErrorCode, Result};
use std::time::{Duration, Instant};

/// How long a store waits for another connection to its file, when it opens and at every write.
const WAIT: Duration = Duration::from_secs(10);

/// Wait for other connections from here on, and switch the file to the write-ahead log. Every
/// store calls this first when it opens.
///
/// The busy timeout alone is not enough: while a file is not in WAL mode yet and another
/// connection writes to it, as when two parts open a new store at once, SQLite refuses the switch
/// without waiting.
pub(crate) fn wait_and_use_wal(c: &Connection) -> Result<()> {
    use_wal_within(c, WAIT)
}

fn use_wal_within(c: &Connection, wait: Duration) -> Result<()> {
    c.busy_timeout(wait)?;
    let until = Instant::now() + wait;
    loop {
        match c.execute_batch("PRAGMA journal_mode = WAL;") {
            Err(e)
                if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::sqlite_canary_repository::SqliteCanaryRepository;
    use crate::adapters::sqlite_enrichment_repository::SqliteEnrichmentRepository;
    use crate::adapters::sqlite_kpi_repository::SqliteKpiRepository;
    use crate::adapters::sqlite_settings_repository::SqliteSettingsRepository;
    use crate::adapters::sqlite_share_repository::SqliteShareRepository;
    use std::path::Path;

    /// A file not in WAL mode yet, in which this connection is just writing.
    fn a_writer(path: &Path) -> Connection {
        let c = Connection::open(path).unwrap();
        c.execute_batch("BEGIN IMMEDIATE; CREATE TABLE somebody_elses(a);")
            .unwrap();
        c
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn every_store_waits_for_who_writes_to_its_new_file() {
        const HELD: Duration = Duration::from_millis(400);
        let dir = tempfile::tempdir().unwrap();
        macro_rules! opens {
            ($($store:ident),*) => {$(
                let path = dir.path().join(stringify!($store));
                let writer = a_writer(&path);
                let started = Instant::now();
                let done = std::thread::spawn(move || {
                    std::thread::sleep(HELD);
                    writer.execute_batch("COMMIT;").unwrap();
                });
                let opened = $store::open(&path).await;
                let took = started.elapsed();
                done.join().unwrap();
                assert!(opened.is_ok(), "{}: {:?}", stringify!($store), opened.err());
                assert!(took >= HELD, "{}: open while the other wrote", stringify!($store));
                let mode: String = Connection::open(&path).unwrap()
                    .query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
                assert_eq!(mode, "wal", "{}", stringify!($store));
            )*};
        }
        opens!(
            SqliteCanaryRepository,
            SqliteEnrichmentRepository,
            SqliteKpiRepository,
            SqliteSettingsRepository,
            SqliteShareRepository
        );
    }

    #[test]
    fn the_wait_ends_and_says_what_was_wrong() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("held");
        let _writer = a_writer(&path);
        let c = Connection::open(&path).unwrap();
        let started = Instant::now();
        let refused = use_wal_within(&c, Duration::from_millis(100)).unwrap_err();
        assert_eq!(refused.sqlite_error_code(), Some(ErrorCode::DatabaseBusy));
        assert!(started.elapsed() >= Duration::from_millis(100));
    }
}
