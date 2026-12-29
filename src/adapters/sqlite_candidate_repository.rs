//! SQLite store for co-analysis candidates, `data/candidates.sqlite3` (ADR-2280).
//!
//! A candidate is a question about public pages, never a fact. Nothing here writes to the graph
//! store or sends anything: this file holds one SQLite connection and nothing else.
//!
//! ## What is in it
//!
//! Names of pages, byte ranges and digests; no text of any page. The types of
//! `visionclaw-candidate` leave no room for a sentence except in the name of a page, so
//! [`SqliteCandidateRepository::load`] takes only names that the server knows as public pages at
//! that moment. A candidate with any other name is left out before the first write.
//!
//! ## What a method found is kept apart
//!
//! `findings` and `verdicts` are tables of their own, and two functions read a candidate:
//!
//! - [`SqliteCandidateRepository::blind`] gives a [`BlindRecord`], which has no field for a
//!   finding or for another person's verdict;
//! - [`SqliteCandidateRepository::revealed`] gives everything, and only to a person who has given
//!   a verdict.
//!
//! A candidate that the latest run of its method no longer finds is kept for the verdicts on it.
//! Only the people who gave them still see it: to anybody else its staying would tell that
//! somebody has judged it.
//!
//! ## A row that cannot be read
//!
//! A candidate whose question, evidence or finding does not have its form is not there for
//! anybody: it is left out of the list and "not found" by its identifier, and the others are not
//! affected. If only somebody's verdict on it cannot be read, that holds for those who have judged
//! it, and nobody else can; the rest still see it, because a blind read does not touch the
//! verdicts of others. It all stays in the file: verdicts cannot be made again, and another
//! version of the server may be able to read them. Erasure of pages and of persons goes by SQL
//! alone, so it reaches such rows too. Each sync says that there is one
//! ([`SqliteCandidateRepository::has_unreadable`]), and neither which nor how many.
//!
//! ## Erasure
//!
//! All that hangs on a candidate goes with it (`ON DELETE CASCADE`). `secure_delete` overwrites
//! what is deleted, but not the copies that SQLite leaves in the unused part of a page when it
//! moves rows between pages: a test here found erased names there. So an erasure also rebuilds the
//! file (`VACUUM`), if it or a load before it deleted something, and cuts the write-ahead log to
//! nothing. Errors and log lines of this file never name a page, a candidate or a person.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rusqlite::{params, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde::{de::DeserializeOwned, Serialize};
use tokio_rusqlite::Connection;
use visionclaw_candidate::{
    Bundle, BundleCandidate, ByteRange, CandidateId, Evidence, Excerpt, Finding, FindingView,
    MethodRef, PageDigest, PageName, PassageRef, PublicKey, Question, Sha256Digest, Token, Verdict,
    VerdictView, WebUrl,
};

use crate::services::candidate_sight::CandidateSight;

/// The file's name in the data directory.
pub const CANDIDATES_DB: &str = "candidates.sqlite3";

/// Embedded schema, applied idempotently when the store is opened.
///
/// No table counts on after a deletion (`AUTOINCREMENT` would), so a gap or a counter cannot tell
/// that something was erased.
pub const CREATE_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS schema_migrations (
    id          TEXT PRIMARY KEY,
    applied_at  INTEGER NOT NULL DEFAULT (unixepoch())
);

-- One row per bundle. Names no page and stays when candidates go.
CREATE TABLE IF NOT EXISTS runs (
    id              INTEGER PRIMARY KEY,
    digest          TEXT    NOT NULL UNIQUE,
    generation      TEXT    NOT NULL,
    synthetic       INTEGER NOT NULL,
    method          TEXT    NOT NULL,
    method_version  TEXT    NOT NULL,
    seed            TEXT    NOT NULL,
    source_digest   TEXT    NOT NULL,
    loaded_at       INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX IF NOT EXISTS runs_method_idx ON runs(method, id);

-- The question, and the codes with page names of its evidence. The evidence is that of last_run,
-- and basis is the digest over every page and passage digest in it.
CREATE TABLE IF NOT EXISTS candidates (
    id        TEXT    PRIMARY KEY,
    sha256    TEXT    NOT NULL UNIQUE,
    kind      TEXT    NOT NULL,
    question  TEXT    NOT NULL,
    paths     TEXT    NOT NULL,
    counter   TEXT    NOT NULL,
    disproof  TEXT    NOT NULL,
    basis     TEXT    NOT NULL,
    last_run  INTEGER NOT NULL REFERENCES runs(id)
) WITHOUT ROWID;

-- Every page the candidate names anywhere. Erasure goes by this table.
CREATE TABLE IF NOT EXISTS candidate_pages (
    candidate  TEXT NOT NULL REFERENCES candidates(id) ON DELETE CASCADE,
    page       TEXT NOT NULL,
    digest     TEXT NOT NULL,
    PRIMARY KEY (candidate, page)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS candidate_pages_page_idx ON candidate_pages(page);

CREATE TABLE IF NOT EXISTS passages (
    candidate    TEXT    NOT NULL REFERENCES candidates(id) ON DELETE CASCADE,
    against      INTEGER NOT NULL CHECK (against IN (0, 1)),
    position     INTEGER NOT NULL,
    page         TEXT,
    url          TEXT,
    range_start  INTEGER,
    range_end    INTEGER,
    digest       TEXT,
    PRIMARY KEY (candidate, against, position),
    CHECK ((page IS NULL) <> (url IS NULL))
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS passages_url_idx ON passages(url) WHERE url IS NOT NULL;

-- What a method said. A blind read gives nothing of it.
CREATE TABLE IF NOT EXISTS findings (
    candidate  TEXT    NOT NULL REFERENCES candidates(id) ON DELETE CASCADE,
    run        INTEGER NOT NULL REFERENCES runs(id),
    finding    TEXT    NOT NULL,
    PRIMARY KEY (candidate, run)
) WITHOUT ROWID;

-- Position 0 is a person's blind verdict, of which the key allows one; 1 and up are revisions.
CREATE TABLE IF NOT EXISTS verdicts (
    candidate  TEXT    NOT NULL REFERENCES candidates(id) ON DELETE CASCADE,
    person     TEXT    NOT NULL,
    position   INTEGER NOT NULL CHECK (position >= 0),
    verdict    TEXT    NOT NULL,
    in_room    INTEGER NOT NULL,
    run        INTEGER NOT NULL REFERENCES runs(id),
    given_at   INTEGER NOT NULL DEFAULT (unixepoch()),
    PRIMARY KEY (candidate, person, position)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS verdicts_person_idx ON verdicts(person);

-- What a verdict was given on: each page with the digest of its file, and each copy of a web
-- page with that of the passage. A page that is erased goes from here too.
CREATE TABLE IF NOT EXISTS verdict_sources (
    candidate    TEXT    NOT NULL,
    person       TEXT    NOT NULL,
    position     INTEGER NOT NULL,
    source       INTEGER NOT NULL,
    page         TEXT,
    url          TEXT,
    range_start  INTEGER,
    range_end    INTEGER,
    digest       TEXT    NOT NULL,
    PRIMARY KEY (candidate, person, position, source),
    FOREIGN KEY (candidate, person, position)
        REFERENCES verdicts(candidate, person, position) ON DELETE CASCADE,
    CHECK ((page IS NULL) <> (url IS NULL))
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS verdict_sources_page_idx ON verdict_sources(page);

-- That a verdict was removed. Neither whose, nor when, nor how many.
CREATE TABLE IF NOT EXISTS removed_verdicts (
    candidate  TEXT PRIMARY KEY REFERENCES candidates(id) ON DELETE CASCADE
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS proposal_refs (
    reference  TEXT PRIMARY KEY,
    candidate  TEXT NOT NULL UNIQUE REFERENCES candidates(id) ON DELETE CASCADE
) WITHOUT ROWID;

INSERT OR IGNORE INTO schema_migrations (id) VALUES ('0001_candidates');
"#;

/// Whether the latest run of one of its methods found the candidate `c`. Runs on a made-up corpus
/// and on a real one do not replace each other.
const FOUND_NOW: &str = "EXISTS (
    SELECT 1 FROM findings f JOIN runs r ON r.id = f.run
    WHERE f.candidate = c.id
      AND r.id = (SELECT MAX(later.id) FROM runs later WHERE later.method = r.method AND later.synthetic = r.synthetic))";

/// What a blind read selects of `candidates c` and its run `r`, and nothing of any other table.
const BLIND_COLUMNS: &str =
    "c.id, r.synthetic, c.question, c.paths, c.counter, c.disproof, c.basis";

/// What a verdict read selects of `verdicts v` and its run `r`.
///
/// The fifth is whether something the verdict was given on has changed: a page, or a passage in a
/// copy of a web page, has another digest where it was loaded last, by whichever method. Evidence
/// that another method chose does not make a verdict stale. What was not loaded again counts as
/// unchanged.
const VERDICT_COLUMNS: &str = "v.person, v.verdict, v.position, v.in_room,
    EXISTS (
        SELECT 1 FROM verdict_sources s
        WHERE s.candidate = v.candidate AND s.person = v.person AND s.position = v.position
          AND (s.digest <> (
                  SELECT p.digest FROM candidate_pages p
                  JOIN candidates o ON o.id = p.candidate JOIN runs l ON l.id = o.last_run
                  WHERE p.page = s.page AND l.synthetic = r.synthetic
                  ORDER BY l.id DESC LIMIT 1)
               OR s.digest <> (
                  SELECT p.digest FROM passages p
                  JOIN candidates o ON o.id = p.candidate JOIN runs l ON l.id = o.last_run
                  WHERE p.url = s.url AND l.synthetic = r.synthetic
                    AND p.range_start = s.range_start AND p.range_end = s.range_end
                  ORDER BY l.id DESC LIMIT 1))),
    r.generation, v.given_at";

/// A failure of the candidate store. No message names a page, a candidate or a person.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CandidateStoreError {
    /// The database refused or failed the operation.
    #[error("candidate store: {0}")]
    Database(String),
    /// A stored row or a value to be stored does not have its form.
    #[error("candidate store: a record cannot be read or written")]
    Record,
    /// Two different questions have one identifier. Nothing of the bundle was loaded.
    #[error("two different questions have the same candidate identifier; nothing was loaded")]
    SharedIdentifier,
    /// The write-ahead log could not be emptied, so erased rows may still be in it. The rows are
    /// gone from the database; asking again finishes the work.
    #[error("candidate store: the write-ahead log is in use and was not emptied")]
    LogInUse,
    /// This SQLite does not overwrite what it deletes, or does not follow foreign keys.
    #[error("candidate store: SQLite cannot erase safely here")]
    UnsafeErasure,
}

impl From<rusqlite::Error> for CandidateStoreError {
    /// Keeps SQLite's code only: its message, and those of rusqlite, can quote a value.
    fn from(e: rusqlite::Error) -> Self {
        use rusqlite::Error as E;
        // A value of another type than the column should have: that one row is at fault.
        if let E::FromSqlConversionFailure(..)
        | E::IntegralValueOutOfRange(..)
        | E::InvalidColumnType(..) = e
        {
            return Self::Record;
        }
        Self::Database(match e.sqlite_error() {
            Some(e) => format!("SQLite error {} ({:?})", e.extended_code, e.code),
            None => "unexpected answer of the database".to_string(),
        })
    }
}

impl From<tokio_rusqlite::Error<CandidateStoreError>> for CandidateStoreError {
    fn from(e: tokio_rusqlite::Error<CandidateStoreError>) -> Self {
        match e {
            tokio_rusqlite::Error::Error(e) => e,
            _ => Self::Database("the connection is closed".to_string()),
        }
    }
}

/// Result alias for the candidate store.
pub type Result<T> = std::result::Result<T, CandidateStoreError>;

/// A candidate as someone may see it before their own verdict. There is no field for a method, a
/// score or another person's verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlindRecord {
    /// Its identifier.
    pub id: CandidateId,
    /// The digest over every page and passage digest of the evidence.
    pub basis: Sha256Digest,
    /// Whether the run its evidence is from read a made-up corpus.
    pub synthetic: bool,
    /// What is asked.
    pub question: Question,
    /// What speaks for and against it.
    pub evidence: Evidence,
    /// The caller's own verdicts, the blind one first. Empty: the blind reply is due. Not
    /// empty: [`SqliteCandidateRepository::revealed`] will answer.
    pub own: Vec<VerdictView>,
}

/// A candidate with everything known about it, for someone who has given a verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct RevealedRecord {
    /// What was visible before.
    pub blind: BlindRecord,
    /// What each run's method said, in the order the runs were loaded.
    pub findings: Vec<FindingView>,
    /// Everybody's verdicts, the caller's own included. A person's stand together in the order
    /// they were given, and the people in the order of their first ones.
    pub verdicts: Vec<VerdictView>,
    /// Whether a verdict was removed at its author's request.
    pub verdict_removed: bool,
}

/// A verdict to be stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewVerdict {
    /// What the person says.
    pub verdict: Verdict,
    /// Whether it stands beside an earlier one. If not, it is the blind one.
    pub revision: bool,
    /// Whether it is given in a shared room.
    pub in_room: bool,
    /// The [`BlindRecord::basis`] of what the person saw.
    pub basis: Sha256Digest,
}

/// What became of a verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerdictOutcome {
    /// It is stored.
    Recorded,
    /// This person has already given a blind verdict, which never changes.
    AlreadyGiven,
    /// A revision, but this person has given no blind verdict yet.
    NothingToRevise,
    /// A newer run has replaced the evidence that this person saw. Nothing is stored.
    BasisChanged,
    /// There is no such candidate for this person.
    NotFound,
}

/// The store of candidates and verdicts.
#[derive(Clone)]
pub struct SqliteCandidateRepository {
    conn: Arc<Connection>,
    /// Whether a sync has finished its erasure since this store was opened.
    checked: Arc<AtomicBool>,
}

impl SqliteCandidateRepository {
    /// Open the store at `path`, and **make it** if it is not there. Only for a server on which
    /// the feature is switched on (ADR-2279); see [`Self::open_existing`].
    ///
    /// # Errors
    /// If the file cannot be opened, or SQLite cannot erase safely.
    pub async fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).await?;
        conn.call(|c| {
            super::sqlite_wal::wait_and_use_wal(c)?;
            c.execute_batch(
                "PRAGMA synchronous = NORMAL; PRAGMA temp_store = MEMORY;
                 PRAGMA secure_delete = ON; PRAGMA foreign_keys = ON;",
            )?;
            // Both can be compiled out or ignored without an error, and erasure rests on them.
            for (pragma, on) in [("secure_delete", 1), ("foreign_keys", 1)] {
                let is: i64 = c.pragma_query_value(None, pragma, |r| r.get(0))?;
                if is != on {
                    return Err(CandidateStoreError::UnsafeErasure);
                }
            }
            c.execute_batch(CREATE_SCHEMA)?;
            Ok(())
        })
        .await?;
        Ok(Self {
            conn: Arc::new(conn),
            checked: Arc::default(),
        })
    }

    /// Whether a sync has erased what is due since the store was opened. Until then nothing of it
    /// may be shown: the file may be an old copy that was put back, and so may be the graph and the
    /// record that say what is public.
    #[must_use]
    pub fn is_checked(&self) -> bool {
        self.checked.load(Ordering::SeqCst)
    }

    /// For whoever ends a sync that saw the whole corpus, once [`Self::erase_pages`] has done all
    /// that this sync found.
    pub fn mark_checked(&self) {
        self.checked.store(true, Ordering::SeqCst);
    }

    /// Open the store if its file is there, and make nothing if it is not. A server with the
    /// feature off uses this: a store left from when it was on must go on losing the candidates
    /// of pages that are withdrawn.
    ///
    /// # Errors
    /// As [`Self::open`], or if nobody can say whether the file is there.
    pub async fn open_existing(path: &Path) -> Result<Option<Self>> {
        match path.try_exists() {
            Ok(true) => Self::open(path).await.map(Some),
            Ok(false) => Ok(None),
            Err(_) => Err(CandidateStoreError::Database(
                "the folder cannot be read".to_string(),
            )),
        }
    }

    /// Close the database and wait until it is closed.
    #[cfg(test)]
    async fn close(self) {
        let conn = self.conn.as_ref().clone();
        conn.close().await.expect("close the store");
    }

    /// Load a bundle: all that may be loaded of it, or nothing.
    ///
    /// - A candidate that names a page which is not public by `sight`, wherever it names it, is
    ///   left out, and nothing of it is written. Nobody is told: the answer is the same.
    /// - Loading the same bundle again changes nothing, unless a page has become public since.
    /// - The evidence of a candidate is replaced by that of a newer run. Verdicts stay. They read
    ///   as stale once a page or passage they were given on has another digest.
    /// - A made-up corpus and a real one do not mix. A candidate that the store has from the one is
    ///   left as it is by a bundle of the other, which neither replaces nor deletes it.
    /// - A candidate that nobody has judged and that the latest run of none of its methods finds
    ///   is deleted. Runs of other methods do not count against it: a bundle is of one method.
    ///
    /// # Errors
    /// [`CandidateStoreError::SharedIdentifier`] if the store has another question under one of
    /// the identifiers. After any error the store is as it was.
    pub async fn load(&self, bundle: &Bundle, sight: &CandidateSight) -> Result<()> {
        let written = bundle.to_json().map_err(|_| CandidateStoreError::Record)?;
        let digest = Sha256Digest::of(written.as_bytes());
        let run = bundle.run().clone();
        let digests: HashMap<&PageName, Sha256Digest> = bundle
            .pages()
            .iter()
            .map(|PageDigest { page, digest }| (page, *digest))
            .collect();
        let rows = bundle
            .candidates()
            .iter()
            .filter(|c| sight.may_show(&c.question, &c.evidence))
            .map(|c| NewCandidate::of(c, &digests))
            .collect::<Result<Vec<_>>>()?;
        self.conn
            .call(move |c| -> Result<()> {
                let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
                tx.execute(
                    "INSERT INTO runs (digest, generation, synthetic, method, method_version,
                                       seed, source_digest)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (digest) DO NOTHING",
                    params![
                        digest.to_string(),
                        run.generation.as_str(),
                        run.synthetic,
                        run.method.name.as_str(),
                        run.method.version.as_str(),
                        run.seed.to_string(),
                        run.source_digest.to_string(),
                    ],
                )?;
                let run_id: i64 = tx.query_row(
                    "SELECT id FROM runs WHERE digest = ?1",
                    [digest.to_string()],
                    |r| r.get(0),
                )?;
                for row in &rows {
                    row.put(&tx, run_id, run.synthetic)?;
                }
                tx.execute(
                    &format!(
                        "DELETE FROM candidates AS c WHERE NOT {FOUND_NOW}
                         AND NOT EXISTS (SELECT 1 FROM verdicts v WHERE v.candidate = c.id)"
                    ),
                    [],
                )?;
                // Counted as a deletion: it replaces evidence, and copies of the old may be left.
                commit_erasure(tx, 1)?;
                // The bundle is loaded, whether or not the log could be emptied just now.
                let _ = empty_the_log(c);
                Ok(())
            })
            .await?;
        Ok(())
    }

    /// The candidate for someone who may not have judged it yet, or `None` if there is none for
    /// them. What it says does not depend on whether anybody else has judged it.
    ///
    /// The caller checks [`CandidateSight::may_show`] before showing it.
    ///
    /// # Errors
    /// If the store cannot be read.
    pub async fn blind(&self, id: &CandidateId, caller: &PublicKey) -> Result<Option<BlindRecord>> {
        let (id, caller) = (id.clone(), caller.clone());
        let read = self
            .conn
            .call(move |c| readable(read_blind(c, &id, &caller)));
        Ok(read.await?)
    }

    /// The candidate if a latest run found it, for nobody in particular: what somebody without a
    /// verdict on it would be given.
    ///
    /// The caller checks [`CandidateSight::may_show`] before showing it.
    ///
    /// # Errors
    /// If the store cannot be read.
    pub async fn found_now(&self, id: &CandidateId) -> Result<Option<BlindRecord>> {
        let id = id.clone();
        let read = self
            .conn
            .call(move |c| readable(read_candidate(c, &id, Vec::new(), false)));
        Ok(read.await?)
    }

    /// Up to `limit` candidates for `caller` with an identifier after `after`, in the order of
    /// the identifiers.
    ///
    /// The caller leaves out what [`CandidateSight::may_show`] refuses and asks on until its page
    /// is full; fewer than `limit` means that there are no more.
    ///
    /// # Errors
    /// If the store cannot be read.
    pub async fn blind_after(
        &self,
        after: Option<&CandidateId>,
        limit: u32,
        caller: &PublicKey,
    ) -> Result<Vec<BlindRecord>> {
        let mut after = after.map_or(String::new(), |id| id.as_str().to_string());
        let caller = caller.clone();
        let read = self.conn.call(move |c| {
            let mut records = Vec::new();
            // Rows that cannot be read are made up for, since a short answer means the end.
            loop {
                let have = u32::try_from(records.len()).map_err(|_| CandidateStoreError::Record)?;
                let wanted = limit.saturating_sub(have);
                let ids: Vec<String> = c
                    .prepare_cached(&format!(
                        "SELECT c.id FROM candidates c WHERE c.id > ?1 AND ({FOUND_NOW} OR EXISTS
                             (SELECT 1 FROM verdicts v WHERE v.candidate = c.id AND v.person = ?2))
                         ORDER BY c.id LIMIT ?3"
                    ))?
                    .query_map(params![after, caller.as_str(), wanted], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                let Some(last) = ids.last() else { break };
                after.clone_from(last);
                for id in ids {
                    let read = parsed(id).and_then(|id| read_blind(c, &id, &caller));
                    records.extend(readable(read)?);
                }
            }
            Ok(records)
        });
        Ok(read.await?)
    }

    /// Everything about the candidate, or `None` if there is none for `caller` **or `caller` has
    /// given no verdict on it**.
    ///
    /// The caller checks [`CandidateSight::may_show`] before showing it.
    ///
    /// # Errors
    /// If the store cannot be read.
    pub async fn revealed(
        &self,
        id: &CandidateId,
        caller: &PublicKey,
    ) -> Result<Option<RevealedRecord>> {
        let (id, caller) = (id.clone(), caller.clone());
        let read = self
            .conn
            .call(move |c| readable(read_revealed(c, &id, &caller)));
        Ok(read.await?)
    }

    /// Store a verdict: the blind one, or with [`NewVerdict::revision`] a later one beside it.
    ///
    /// The caller checks [`CandidateSight::may_show`] before calling this, and answers "not found"
    /// if it says no: another outcome would tell that there is such a candidate.
    ///
    /// `person` is the human, not a device: a paired headset's key is resolved before this. Of
    /// two blind verdicts of one person, also at the same moment, one is stored.
    ///
    /// # Errors
    /// If the store cannot be written.
    pub async fn give_verdict(
        &self,
        id: &CandidateId,
        person: &PublicKey,
        given: NewVerdict,
    ) -> Result<VerdictOutcome> {
        let (id, person) = (id.clone(), person.clone());
        let stored = self.conn.call(move |c| -> Result<_> {
            // The write lock comes first, so nobody else can judge between the look and the write.
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let found: Option<(bool, i64, String)> = tx
                .query_row(
                    &format!(
                        "SELECT {FOUND_NOW}, (SELECT count(*) FROM verdicts v
                                              WHERE v.candidate = c.id AND v.person = ?2),
                                c.basis
                         FROM candidates c WHERE c.id = ?1"
                    ),
                    params![id.as_str(), person.as_str()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((found_now, before, basis)) = found else {
                return Ok(VerdictOutcome::NotFound);
            };
            let position = match (before, given.revision) {
                (0, _) if !found_now => return Ok(VerdictOutcome::NotFound),
                (0, true) => return Ok(VerdictOutcome::NothingToRevise),
                (0, false) => 0,
                (_, false) => return Ok(VerdictOutcome::AlreadyGiven),
                (before, true) => before,
            };
            if basis != given.basis.to_string() {
                return Ok(VerdictOutcome::BasisChanged);
            }
            // A verdict is answered with all of them. If one cannot be read, none is taken.
            if readable(read_verdicts(&tx, &id, Some(&person)).map(Some))?.is_none() {
                return Ok(VerdictOutcome::NotFound);
            }
            tx.execute(
                "INSERT INTO verdicts (candidate, person, position, verdict, in_room, run)
                 SELECT id, ?2, ?3, ?4, ?5, last_run FROM candidates WHERE id = ?1",
                params![
                    id.as_str(),
                    person.as_str(),
                    position,
                    given.verdict.as_str(),
                    given.in_room
                ],
            )?;
            tx.execute(
                "INSERT INTO verdict_sources (candidate, person, position, source, page, url,
                                              range_start, range_end, digest)
                 SELECT ?1, ?2, ?3, row_number() OVER (), page, url, range_start, range_end, digest
                 FROM (SELECT page, NULL AS url, NULL AS range_start, NULL AS range_end, digest
                       FROM candidate_pages WHERE candidate = ?1
                       UNION SELECT NULL, url, range_start, range_end, digest
                       FROM passages WHERE candidate = ?1 AND url IS NOT NULL AND digest IS NOT NULL)",
                params![id.as_str(), person.as_str(), position],
            )?;
            tx.commit()?;
            Ok(VerdictOutcome::Recorded)
        });
        Ok(stored.await?)
    }

    /// Delete every verdict of `person`, revisions too. On each candidate they had judged stays
    /// that a verdict was removed, without whose, when or how many. Nothing tells whether there
    /// was any.
    ///
    /// # Errors
    /// If the store cannot be written, or [`CandidateStoreError::LogInUse`]; asking again
    /// finishes it.
    pub async fn erase_person(&self, person: &PublicKey) -> Result<()> {
        let person = person.clone();
        let erased = self.conn.call(move |c| {
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "INSERT INTO removed_verdicts (candidate)
                 SELECT candidate FROM verdicts WHERE person = ?1 AND position = 0
                 ON CONFLICT (candidate) DO NOTHING",
                [person.as_str()],
            )?;
            let gone = tx.execute("DELETE FROM verdicts WHERE person = ?1", [person.as_str()])?;
            commit_erasure(tx, gone)?;
            leave_no_copy(c)
        });
        Ok(erased.await?)
    }

    /// Delete every candidate that names a page in `held_back` or, if `still_there` is given, one
    /// that is not in it, with all that hangs on it, in one transaction. A verdict on another
    /// candidate that was given while such a page was in its evidence stays and forgets the page.
    ///
    /// `still_there` is everything a complete listing has. An empty one is no listing and erases
    /// nothing. Whoever ends a sync calls this through
    /// [`erase_after_sync`](crate::services::candidate_erasure::erase_after_sync).
    ///
    /// # Errors
    /// If the store cannot be written, or [`CandidateStoreError::LogInUse`]; the next call
    /// finishes it.
    pub async fn erase_pages(
        &self,
        held_back: BTreeSet<String>,
        still_there: Option<BTreeSet<String>>,
    ) -> Result<()> {
        let still_there = still_there.filter(|pages| !pages.is_empty());
        let erased = self.conn.call(move |c| {
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let named: Vec<String> = tx
                .prepare_cached(
                    "SELECT page FROM candidate_pages
                     UNION SELECT page FROM verdict_sources WHERE page IS NOT NULL",
                )?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let is_gone = |page: &String| still_there.as_ref().is_some_and(|t| !t.contains(page));
            let mut gone = 0;
            for page in named
                .iter()
                .filter(|page| held_back.contains(*page) || is_gone(page))
            {
                for erase in [
                    "DELETE FROM candidates
                     WHERE id IN (SELECT candidate FROM candidate_pages WHERE page = ?1)",
                    "DELETE FROM verdict_sources WHERE page = ?1",
                ] {
                    gone += tx.prepare_cached(erase)?.execute([page])?;
                }
            }
            commit_erasure(tx, gone)?;
            leave_no_copy(c)
        });
        Ok(erased.await?)
    }

    /// Whether there is a candidate, or a verdict on one, that cannot be read, and that is so not
    /// shown. Reads the whole store, so this is for the end of a sync and not for an answer.
    ///
    /// # Errors
    /// If the store cannot be read.
    pub async fn has_unreadable(&self) -> Result<bool> {
        let found = self.conn.call(|c| -> Result<_> {
            let ids: Vec<rusqlite::types::Value> = c
                .prepare_cached("SELECT id FROM candidates")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for id in ids {
                let rusqlite::types::Value::Text(id) = id else {
                    return Ok(true);
                };
                let whole = parsed(id).and_then(|id| {
                    read_verdicts(c, &id, None)?;
                    read_candidate(c, &id, Vec::new(), true)
                });
                if readable(whole)?.is_none() {
                    return Ok(true);
                }
            }
            Ok(false)
        });
        Ok(found.await?)
    }

    /// Whether `person` has given a verdict that is still stored.
    ///
    /// # Errors
    /// If the store cannot be read.
    pub async fn has_judged(&self, person: &PublicKey) -> Result<bool> {
        let person = person.clone();
        let found = self.conn.call(move |c| -> Result<_> {
            Ok(
                c.prepare_cached("SELECT 1 FROM verdicts WHERE person = ?1")?
                    .exists([person.as_str()])?,
            )
        });
        Ok(found.await?)
    }

    /// The random reference (32 hexadecimal digits) that a draft proposal cites for the
    /// candidate, made when it is first asked for. `None` unless `caller` has judged it: to anybody
    /// else an answer could tell that somebody has.
    ///
    /// # Errors
    /// If the store cannot be written.
    pub async fn proposal_reference(
        &self,
        id: &CandidateId,
        caller: &PublicKey,
    ) -> Result<Option<String>> {
        let (id, caller) = (id.clone(), caller.clone());
        let fresh = uuid::Uuid::new_v4().simple().to_string();
        let reference = self.conn.call(move |c| -> Result<_> {
            let has_judged = c
                .prepare_cached("SELECT 1 FROM verdicts WHERE candidate = ?1 AND person = ?2")?
                .exists([id.as_str(), caller.as_str()])?;
            if !has_judged {
                return Ok(None);
            }
            c.execute(
                "INSERT INTO proposal_refs (reference, candidate) VALUES (?2, ?1)
                 ON CONFLICT (candidate) DO NOTHING",
                [id.as_str(), &fresh],
            )?;
            let stored = c.query_row(
                "SELECT reference FROM proposal_refs WHERE candidate = ?1",
                [id.as_str()],
                |r| r.get(0),
            );
            Ok(stored.optional()?)
        });
        Ok(reference.await?)
    }

    /// The candidate a proposal's reference stands for, or `None`, also once it is erased.
    ///
    /// # Errors
    /// If the store cannot be read.
    pub async fn candidate_of_reference(&self, reference: &str) -> Result<Option<CandidateId>> {
        let reference = reference.to_string();
        let found = self.conn.call(move |c| -> Result<_> {
            let id = c.query_row(
                "SELECT candidate FROM proposal_refs WHERE reference = ?1",
                [reference],
                |r| r.get(0),
            );
            id.optional()?.map(parsed).transpose()
        });
        Ok(found.await?)
    }
}

/// The file's `user_version` while deleted rows may still be in unused parts of it.
const COPIES_LEFT: i64 = 1;

/// How long an erasure waits for others who read the file. Everybody who asks the store waits with
/// it, and the next sync finishes what is left, so not as long as a write.
const ERASURE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Commit an erasure of `gone` rows. If there are any, the file says from the same moment on that
/// copies may be left, so that a later call finishes the work after a crash or an error.
fn commit_erasure(tx: Transaction<'_>, gone: usize) -> Result<()> {
    if gone > 0 {
        tx.pragma_update(None, "user_version", COPIES_LEFT)?;
    }
    Ok(tx.commit()?)
}

/// After an erasure: write the file anew from the rows that are left, then empty the log, which
/// has the old pages. The file only if something was deleted since the last time, because it takes
/// seconds in a large store; the log in any case.
fn leave_no_copy(c: &rusqlite::Connection) -> Result<()> {
    c.busy_timeout(ERASURE_WAIT)?;
    let done = rewrite(c);
    c.busy_timeout(super::sqlite_wal::WAIT)?;
    done
}

fn rewrite(c: &rusqlite::Connection) -> Result<()> {
    let left: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if left == COPIES_LEFT {
        c.execute_batch("VACUUM")?;
    }
    empty_the_log(c)?;
    if left == COPIES_LEFT {
        // Only now, so that a crash before this leaves the mark. Taking it off is a write too.
        c.pragma_update(None, "user_version", 0)?;
        empty_the_log(c)?;
    }
    Ok(())
}

/// Copy the write-ahead log into the database and cut its file to nothing.
fn empty_the_log(c: &rusqlite::Connection) -> Result<()> {
    let busy: i64 = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    if busy == 0 {
        Ok(())
    } else {
        Err(CandidateStoreError::LogInUse)
    }
}

/// A candidate of a bundle, ready to be written.
struct NewCandidate {
    id: CandidateId,
    sha256: String,
    kind: &'static str,
    question: String,
    paths: String,
    counter: String,
    disproof: String,
    basis: String,
    pages: Vec<(PageName, Sha256Digest)>,
    passages: Vec<(bool, usize, PassageRef)>,
    finding: String,
}

impl NewCandidate {
    fn of(from: &BundleCandidate, digests: &HashMap<&PageName, Sha256Digest>) -> Result<Self> {
        let BundleCandidate {
            question,
            evidence,
            finding,
        } = from;
        let pages = evidence
            .named_pages(question)
            .into_iter()
            .map(|page| {
                let digest = *digests.get(&page).ok_or(CandidateStoreError::Record)?;
                Ok((page, digest))
            })
            .collect::<Result<Vec<_>>>()?;
        let passages: Vec<_> = [
            (false, &evidence.passages_for),
            (true, &evidence.passages_against),
        ]
        .into_iter()
        .flat_map(|(against, side)| {
            let numbered = side.iter().enumerate();
            numbered.map(move |(at, passage)| (against, at, passage.clone()))
        })
        .collect();
        let cited: BTreeSet<&PassageRef> = passages.iter().map(|(_, _, p)| p).collect();
        let minted = visionclaw_domain::uri::candidate(question.canonical_bytes());
        Ok(Self {
            id: parsed(minted)?,
            sha256: question.digest().to_string(),
            kind: question.kind().as_str(),
            question: to_json(question)?,
            paths: to_json(&evidence.paths)?,
            counter: to_json(&evidence.counter)?,
            disproof: to_json(&evidence.disproof)?,
            basis: Sha256Digest::of(to_json(&(&pages, cited))?.as_bytes()).to_string(),
            pages,
            passages,
            finding: to_json(finding)?,
        })
    }

    fn put(&self, tx: &Transaction<'_>, run: i64, synthetic: bool) -> Result<()> {
        let id = self.id.as_str();
        let stored: Option<(String, i64, bool)> = tx
            .prepare_cached(
                "SELECT c.sha256, c.last_run, r.synthetic FROM candidates c
                 JOIN runs r ON r.id = c.last_run WHERE c.id = ?1",
            )?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        if let Some((sha256, _, of_made_up)) = &stored {
            if *sha256 != self.sha256 {
                return Err(CandidateStoreError::SharedIdentifier);
            }
            if *of_made_up != synthetic {
                return Ok(());
            }
        }
        // The evidence of this run or of a newer one is there: an older bundle loaded again
        // must not bring its own back.
        if stored.is_none_or(|(_, last_run, _)| last_run < run) {
            // Not REPLACE: that would delete the row, and the verdicts with it.
            tx.prepare_cached(
                "INSERT INTO candidates
                     (id, sha256, kind, question, paths, counter, disproof, basis, last_run)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT (id) DO UPDATE SET question = excluded.question,
                     paths = excluded.paths, counter = excluded.counter,
                     disproof = excluded.disproof, basis = excluded.basis,
                     last_run = excluded.last_run",
            )?
            .execute(params![
                id,
                self.sha256,
                self.kind,
                self.question,
                self.paths,
                self.counter,
                self.disproof,
                self.basis,
                run
            ])?;
            tx.execute("DELETE FROM candidate_pages WHERE candidate = ?1", [id])?;
            tx.execute("DELETE FROM passages WHERE candidate = ?1", [id])?;
            for (page, digest) in &self.pages {
                tx.prepare_cached(
                    "INSERT INTO candidate_pages (candidate, page, digest) VALUES (?1, ?2, ?3)",
                )?
                .execute([id, page.as_str(), &digest.to_string()])?;
            }
            for (against, position, passage) in &self.passages {
                let (page, url, excerpt) = match passage {
                    PassageRef::Page { page, excerpt } => {
                        (Some(page.as_str()), None, Some(excerpt))
                    }
                    PassageRef::Url { url, excerpt } => {
                        (None, Some(url.as_str()), excerpt.as_ref())
                    }
                };
                tx.prepare_cached(
                    "INSERT INTO passages (candidate, against, position, page, url,
                                           range_start, range_end, digest)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )?
                .execute(params![
                    id,
                    against,
                    i64::try_from(*position).map_err(|_| CandidateStoreError::Record)?,
                    page,
                    url,
                    excerpt.map(|e| e.location.start()),
                    excerpt.map(|e| e.location.end()),
                    excerpt.map(|e| e.content_digest.to_string()),
                ])?;
            }
        }
        tx.prepare_cached(
            "INSERT INTO findings (candidate, run, finding) VALUES (?1, ?2, ?3)
             ON CONFLICT (candidate, run) DO NOTHING",
        )?
        .execute(params![id, run, self.finding])?;
        Ok(())
    }
}

/// What was read, with "not there" in the place of a record that cannot be read. Any other failure
/// is one of the store and stays one.
fn readable<T>(read: Result<Option<T>>) -> Result<Option<T>> {
    match read {
        Err(CandidateStoreError::Record) => Ok(None),
        read => read,
    }
}

/// Everything about the candidate, for a `caller` who has judged it.
fn read_revealed(
    c: &rusqlite::Connection,
    id: &CandidateId,
    caller: &PublicKey,
) -> Result<Option<RevealedRecord>> {
    let Some(blind) = read_blind(c, id, caller)?.filter(|b| !b.own.is_empty()) else {
        return Ok(None);
    };
    let verdict_removed = c
        .prepare_cached("SELECT 1 FROM removed_verdicts WHERE candidate = ?1")?
        .exists([id.as_str()])?;
    Ok(Some(RevealedRecord {
        blind,
        findings: read_findings(c, id)?,
        verdicts: read_verdicts(c, id, Some(caller))?,
        verdict_removed,
    }))
}

fn read_findings(c: &rusqlite::Connection, id: &CandidateId) -> Result<Vec<FindingView>> {
    c.prepare_cached(
        "SELECT r.method, r.method_version, r.generation, f.finding
         FROM findings f JOIN runs r ON r.id = f.run
         WHERE f.candidate = ?1 ORDER BY r.id",
    )?
    .query_and_then([id.as_str()], |r| {
        Ok(FindingView {
            method: MethodRef {
                name: parsed(r.get(0)?)?,
                version: parsed(r.get(1)?)?,
            },
            generation: parsed(r.get(2)?)?,
            finding: from_json::<Finding>(r, 3)?,
        })
    })?
    .collect()
}

/// Everybody's verdicts on the candidate, in the order of [`RevealedRecord::verdicts`]. Those of
/// `caller` are marked as their own.
fn read_verdicts(
    c: &rusqlite::Connection,
    id: &CandidateId,
    caller: Option<&PublicKey>,
) -> Result<Vec<VerdictView>> {
    c.prepare_cached(&format!(
        "SELECT {VERDICT_COLUMNS} FROM verdicts v JOIN runs r ON r.id = v.run
         WHERE v.candidate = ?1
         ORDER BY (SELECT first.given_at FROM verdicts first
                   WHERE first.candidate = v.candidate AND first.person = v.person
                     AND first.position = 0), v.person, v.position"
    ))?
    .query_and_then([id.as_str()], |r| verdict_view(r, caller))?
    .collect()
}

/// The candidate for `caller`: one that a latest run found, or that they have judged. Gives no
/// finding, and reads of the verdicts only the caller's own. The findings are looked at for
/// whether they can be read: without them it could be judged and then not be shown.
fn read_blind(
    c: &rusqlite::Connection,
    id: &CandidateId,
    caller: &PublicKey,
) -> Result<Option<BlindRecord>> {
    let own: Vec<VerdictView> = c
        .prepare_cached(&format!(
            "SELECT {VERDICT_COLUMNS} FROM verdicts v JOIN runs r ON r.id = v.run
             WHERE v.candidate = ?1 AND v.person = ?2 ORDER BY v.position"
        ))?
        .query_and_then([id.as_str(), caller.as_str()], |r| {
            verdict_view(r, Some(caller))
        })?
        .collect::<Result<_>>()?;
    let judged = !own.is_empty();
    if judged {
        // What cannot be shown to them whole is not shown to them as if it were still unjudged.
        read_verdicts(c, id, Some(caller))?;
    }
    read_candidate(c, id, own, judged)
}

/// The candidate with the caller's `own` verdicts, if a latest run found it or `any` one is asked for.
fn read_candidate(
    c: &rusqlite::Connection,
    id: &CandidateId,
    own: Vec<VerdictView>,
    any: bool,
) -> Result<Option<BlindRecord>> {
    read_findings(c, id)?;
    let mut read = c.prepare_cached(&format!(
        "SELECT {BLIND_COLUMNS} FROM candidates c JOIN runs r ON r.id = c.last_run
         WHERE c.id = ?1 AND (?2 OR {FOUND_NOW})"
    ))?;
    let mut rows = read.query(params![id.as_str(), any])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    Ok(Some(BlindRecord {
        id: parsed(row.get(0)?)?,
        basis: parsed(row.get(6)?)?,
        synthetic: row.get(1)?,
        question: from_json(row, 2)?,
        evidence: Evidence {
            paths: from_json(row, 3)?,
            passages_for: read_passages(c, id, false)?,
            passages_against: read_passages(c, id, true)?,
            counter: from_json(row, 4)?,
            disproof: from_json(row, 5)?,
        },
        own,
    }))
}

fn read_passages(
    c: &rusqlite::Connection,
    id: &CandidateId,
    against: bool,
) -> Result<Vec<PassageRef>> {
    c.prepare_cached(
        "SELECT page, url, range_start, range_end, digest FROM passages
         WHERE candidate = ?1 AND against = ?2 ORDER BY position",
    )?
    .query_and_then(params![id.as_str(), against], |r| {
        let range: (Option<u32>, Option<u32>) = (r.get(2)?, r.get(3)?);
        let excerpt = match (range, r.get::<_, Option<String>>(4)?) {
            ((Some(start), Some(end)), Some(digest)) => Some(Excerpt {
                location: ByteRange::new(start, end).map_err(|_| CandidateStoreError::Record)?,
                content_digest: parsed(digest)?,
            }),
            ((None, None), None) => None,
            _ => return Err(CandidateStoreError::Record),
        };
        let (page, url): (Option<String>, Option<String>) = (r.get(0)?, r.get(1)?);
        match (page, url, excerpt) {
            (Some(page), None, Some(excerpt)) => Ok(PassageRef::Page {
                page: parsed::<PageName>(page)?,
                excerpt,
            }),
            (None, Some(url), excerpt) => Ok(PassageRef::Url {
                url: parsed::<WebUrl>(url)?,
                excerpt,
            }),
            _ => Err(CandidateStoreError::Record),
        }
    })?
    .collect()
}

/// A row of [`VERDICT_COLUMNS`].
fn verdict_view(r: &Row<'_>, caller: Option<&PublicKey>) -> Result<VerdictView> {
    let author: PublicKey = parsed(r.get(0)?)?;
    let given_at: i64 = r.get(6)?;
    Ok(VerdictView {
        own: caller == Some(&author),
        author,
        verdict: parsed(r.get(1)?)?,
        revision: r.get::<_, i64>(2)? > 0,
        in_room: r.get(3)?,
        stale: r.get(4)?,
        generation: parsed::<Token>(r.get(5)?)?,
        given_at: u64::try_from(given_at).map_err(|_| CandidateStoreError::Record)?,
    })
}

/// Reads a checked string. The reason is dropped, because it can quote the text.
fn parsed<T: std::str::FromStr>(text: String) -> Result<T> {
    text.parse().map_err(|_| CandidateStoreError::Record)
}

fn to_json(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value).map_err(|_| CandidateStoreError::Record)
}

fn from_json<T: DeserializeOwned>(row: &Row<'_>, column: usize) -> Result<T> {
    let text: String = row.get(column)?;
    serde_json::from_str(&text).map_err(|_| CandidateStoreError::Record)
}

#[cfg(test)]
mod tests;
