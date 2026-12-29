//! Opening a store's file while others use it: the write-ahead log, which every SQLite store here
//! uses, and the columns an older file lacks.

use rusqlite::{Connection, ErrorCode, Result, TransactionBehavior};
use std::time::{Duration, Instant};

/// How long a store waits for another connection to its file, when it opens and at every write.
pub(crate) const WAIT: Duration = Duration::from_secs(10);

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

/// Bring an older file up to date, one connection at a time: `migrate` looks what is missing and
/// adds it under the write lock, so a second one that opens the file finds the work done. Without
/// the lock both see a column missing, and the later one fails with "duplicate column name". If
/// `migrate` fails, nothing of it stays.
pub(crate) fn migrate_in_turn(
    c: &mut Connection,
    migrate: impl FnOnce(&Connection) -> Result<()>,
) -> Result<()> {
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    migrate(&tx)?;
    tx.commit()
}

/// Add `column` to `table` if it is not there: SQLite's `ADD COLUMN` has no `IF NOT EXISTS`. On a
/// file that others open too, call it within [`migrate_in_turn`].
pub(crate) fn add_column_if_missing(
    c: &Connection,
    table: &str,
    column: &str,
    decl: &str,
) -> Result<()> {
    let present: bool = c.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [table, column],
        |r| r.get(0),
    )?;
    if !present {
        c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"))?;
    }
    Ok(())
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

    fn old_file(path: &Path) -> Connection {
        let c = Connection::open(path).unwrap();
        wait_and_use_wal(&c).unwrap();
        c.execute_batch("CREATE TABLE IF NOT EXISTS t(a);").unwrap();
        c
    }

    fn columns(c: &Connection) -> Vec<String> {
        let mut s = c
            .prepare("SELECT name FROM pragma_table_info('t')")
            .unwrap();
        let names = s.query_map([], |r| r.get(0)).unwrap();
        names.map(|n| n.unwrap()).collect()
    }

    #[test]
    fn who_comes_second_waits_and_finds_the_column_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old");
        let first = old_file(&path);
        let mut second = old_file(&path);
        first.execute_batch("BEGIN IMMEDIATE;").unwrap();
        add_column_if_missing(&first, "t", "b", "TEXT").unwrap();
        let done = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            first.execute_batch("COMMIT;").unwrap();
        });
        let migrated = migrate_in_turn(&mut second, |c| add_column_if_missing(c, "t", "b", "TEXT"));
        done.join().unwrap();
        migrated.unwrap();
        assert_eq!(columns(&second), ["a", "b"]);
    }

    #[test]
    fn a_migration_that_fails_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = old_file(&dir.path().join("old"));
        let failed = migrate_in_turn(&mut c, |c| {
            add_column_if_missing(c, "t", "b", "TEXT")?;
            c.execute_batch("ALTER TABLE not_there ADD COLUMN x;")
        });
        assert!(failed.is_err());
        assert_eq!(columns(&c), ["a"]);
    }

    /// Both stores that add columns, opened eight times at once on files without one of them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 8)]
    async fn an_older_file_may_be_opened_by_several_at_once() {
        let dir = tempfile::tempdir().unwrap();
        macro_rules! opens {
            ($($store:ident, $table:literal, $column:literal);*) => {$(
                for round in 0..20 {
                    let path = dir.path().join(format!("{}-{round}", stringify!($store)));
                    drop($store::open(&path).await.unwrap());
                    Connection::open(&path).unwrap()
                        .execute_batch(concat!("ALTER TABLE ", $table, " DROP COLUMN ", $column))
                        .unwrap();
                    let start = std::sync::Arc::new(tokio::sync::Barrier::new(8));
                    let all: Vec<_> = (0..8).map(|_| {
                        let (path, start) = (path.clone(), start.clone());
                        tokio::spawn(async move {
                            start.wait().await;
                            $store::open(&path).await.map(drop).map_err(|e| e.to_string())
                        })
                    }).collect();
                    for one in all {
                        assert_eq!(one.await.unwrap(), Ok(()), "{} round {round}", stringify!($store));
                    }
                }
            )*};
        }
        opens!(
            SqliteKpiRepository, "kpi_agent_events", "intent";
            SqliteEnrichmentRepository, "enrichment_decisions", "forum_forward"
        );
    }
}
