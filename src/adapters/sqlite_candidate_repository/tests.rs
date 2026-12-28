//! Every test uses a real SQLite file in a folder of its own. All page names are made up.

use std::collections::BTreeMap;
use std::path::PathBuf;

use visionclaw_candidate::{
    Claim, CounterCode, CounterNote, DisproofCode, DisproofNote, RecordedLink, Relation,
    RelationName, RunHeader, SimplestMethod,
};
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;

use super::*;
use crate::services::withheld_pages::{by_path, Withheld};

const SENTENCE: &str = "The harbour master never told anyone about the second ledger.";

struct Fixture {
    dir: tempfile::TempDir,
    store: SqliteCandidateRepository,
}

impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteCandidateRepository::open(&dir.path().join(CANDIDATES_DB))
            .await
            .unwrap();
        Self { dir, store }
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join(CANDIDATES_DB)
    }

    /// Every row of every table but the times, as text.
    fn rows(&self) -> BTreeMap<String, Vec<String>> {
        let c = rusqlite::Connection::open(self.file()).unwrap();
        let tables: Vec<String> = c
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let read = |table: &String| {
            let mut all = c.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = all.column_count();
            let rows = all.query_map([], |r| {
                (0..columns)
                    .map(|i| Ok(format!("{:?}", r.get::<_, rusqlite::types::Value>(i)?)))
                    .collect::<rusqlite::Result<Vec<_>>>()
            });
            rows.unwrap().map(|r| r.unwrap().join("|")).collect()
        };
        tables.iter().map(|t| (t.clone(), read(t))).collect()
    }

    fn count(&self, table: &str) -> usize {
        self.rows()[table].len()
    }

    /// Whether `word` is anywhere in the bytes of the database, its log or any other file.
    fn on_disk(&self, word: &str) -> bool {
        std::fs::read_dir(self.dir.path()).unwrap().any(|entry| {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            bytes.windows(word.len()).any(|w| w == word.as_bytes())
        })
    }
}

fn page(name: &str) -> PageName {
    PageName::new(name).unwrap()
}

/// Kept for good, so that a call with it can be awaited in a later statement.
fn person(digit: char) -> &'static PublicKey {
    let key = PublicKey::new(digit.to_string().repeat(64)).unwrap();
    Box::leak(Box::new(key))
}

/// The server knows these pages, and all are public.
fn sight(names: &[&str]) -> CandidateSight {
    sight_with(names, &[])
}

fn sight_with(names: &[&str], record: &[Withheld]) -> CandidateSight {
    let nodes = names.iter().map(|name| {
        let mut node = Node::new(name.to_string());
        let marks = [("public", "true"), ("file_token", "t")];
        node.metadata = marks.map(|(k, v)| (k.to_string(), v.to_string())).into();
        node
    });
    let graph = GraphData {
        nodes: nodes.collect(),
        ..Default::default()
    };
    CandidateSight::of(&graph, record).unwrap()
}

fn passage(name: &str, text: &str) -> PassageRef {
    let end = u32::try_from(text.len()).unwrap();
    let excerpt = Excerpt::of(text.as_bytes(), ByteRange::new(0, end).unwrap()).unwrap();
    PassageRef::Page {
        page: page(name),
        excerpt,
    }
}

fn link(a: &str, b: &str) -> Question {
    Question::missing_link(page(a), page(b), Relation::Unstated).unwrap()
}

fn asked(question: Question, evidence: Evidence, score: f64) -> BundleCandidate {
    BundleCandidate {
        question,
        evidence,
        finding: Finding {
            score,
            simplest: SimplestMethod::NotChecked,
            comparison: None,
            novelty: None,
        },
    }
}

fn plain(a: &str, b: &str) -> BundleCandidate {
    asked(link(a, b), Evidence::default(), 0.5)
}

fn id_of(question: &Question) -> CandidateId {
    CandidateId::new(visionclaw_domain::uri::candidate(
        question.canonical_bytes(),
    ))
    .unwrap()
}

/// A bundle in which each page's digest is that of `version` of it.
fn bundle(method: &str, generation: &str, version: &str, of: Vec<BundleCandidate>) -> Bundle {
    let digests = of
        .iter()
        .flat_map(|c| c.evidence.named_pages(&c.question))
        .map(|p| {
            let digest = Sha256Digest::of(format!("{version} of {p}").as_bytes());
            (p, digest)
        })
        .collect();
    let run = RunHeader {
        generation: Token::new(generation).unwrap(),
        synthetic: true,
        method: MethodRef {
            name: Token::new(method).unwrap(),
            version: Token::new("1.0").unwrap(),
        },
        seed: u64::MAX,
        source_digest: Sha256Digest::of(b"code"),
    };
    Bundle::new(run, of, &digests).unwrap()
}

/// Something in every part of the evidence, all about `names`.
fn full_evidence(a: &str, b: &str) -> Evidence {
    let uses = || RelationName::new("uses").unwrap();
    Evidence {
        paths: vec![visionclaw_candidate::Path::new(vec![RecordedLink {
            from: page(a),
            relation: uses(),
            to: page(b),
        }])
        .unwrap()],
        passages_for: vec![
            passage(b, "second"),
            passage(a, "first"),
            PassageRef::Url {
                url: WebUrl::new("https://example.org/a").unwrap(),
                excerpt: None,
            },
        ],
        passages_against: vec![passage(b, "against")],
        counter: vec![CounterNote {
            code: CounterCode::OneSource,
            pages: vec![page(a)],
        }],
        disproof: vec![DisproofNote {
            code: DisproofCode::MeaningsDiffer,
            pages: vec![page(b)],
        }],
    }
}

/// A verdict on what the person sees at this moment, or on nothing if they see nothing.
async fn give(
    store: &SqliteCandidateRepository,
    id: &CandidateId,
    who: &PublicKey,
    verdict: Verdict,
    revision: bool,
    in_room: bool,
) -> Result<VerdictOutcome> {
    let seen = store.blind(id, who).await?;
    let given = NewVerdict {
        verdict,
        revision,
        in_room,
        basis: seen.map_or_else(|| Sha256Digest::of(b""), |b| b.basis),
    };
    store.give_verdict(id, who, given).await
}

async fn judge(store: &SqliteCandidateRepository, id: &CandidateId, who: char) -> VerdictOutcome {
    let given = give(store, id, person(who), Verdict::Wrong, false, false);
    given.await.unwrap()
}

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[tokio::test]
async fn a_store_is_only_made_by_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(CANDIDATES_DB);
    let none = SqliteCandidateRepository::open_existing(&path).await;
    assert!(none.unwrap().is_none());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let made = SqliteCandidateRepository::open(&path).await.unwrap();
    made.close().await;
    let there = SqliteCandidateRepository::open_existing(&path).await;
    assert!(there.unwrap().is_some());
}

/// T7: what goes in comes out, and a second load of the same bundle changes nothing.
#[tokio::test]
async fn a_load_is_complete_and_repeatable() {
    let f = Fixture::new().await;
    let sight = sight(&["Kettle", "Teapot", "Tray"]);
    let evidence = full_evidence("Kettle", "Teapot");
    let first = asked(link("Kettle", "Teapot"), evidence.clone(), 0.125);
    let run = bundle(
        "m",
        "g1",
        "v1",
        vec![first.clone(), plain("Teapot", "Tray")],
    );
    f.store.load(&run, &sight).await.unwrap();

    let id = id_of(&first.question);
    let read = f.store.blind(&id, person('a')).await.unwrap().unwrap();
    assert_eq!(read.question, first.question);
    assert_eq!(read.evidence, evidence, "the order of the passages too");
    assert!(read.synthetic && read.own.is_empty());

    assert_eq!(judge(&f.store, &id, 'a').await, VerdictOutcome::Recorded);
    let before = f.rows();
    f.store.load(&run, &sight).await.unwrap();
    assert_eq!(f.rows(), before);

    let all = f.store.blind_after(None, 10, person('b')).await.unwrap();
    assert_eq!(all.len(), 2);
    assert!(all[0].id < all[1].id);
    let rest = f.store.blind_after(Some(&all[0].id), 10, person('b'));
    assert_eq!(rest.await.unwrap(), all[1..]);
    let one = f.store.blind_after(None, 1, person('b')).await.unwrap();
    assert_eq!(one, all[..1]);
}

/// Loading an older bundle again after a newer one brings nothing of it back.
#[tokio::test]
async fn an_older_bundle_does_not_come_back() {
    let f = Fixture::new().await;
    let sight = sight(&["Kettle", "Teapot", "Tray"]);
    let old = bundle(
        "m",
        "g1",
        "v1",
        vec![plain("Kettle", "Teapot"), plain("Kettle", "Tray")],
    );
    let new = bundle("m", "g2", "v2", vec![plain("Kettle", "Teapot")]);
    f.store.load(&old, &sight).await.unwrap();
    f.store.load(&new, &sight).await.unwrap();
    let before = f.rows();
    assert_eq!(before["candidates"].len(), 1);
    f.store.load(&old, &sight).await.unwrap();
    assert_eq!(f.rows(), before);
}

/// T7: 48 bits can collide. A real pair cannot be made cheaply, so the stored digest is changed.
#[tokio::test]
async fn two_questions_under_one_id_refuse_the_whole_load() {
    let f = Fixture::new().await;
    let sight = sight(&["Kettle", "Teapot", "Tray", "Spoon"]);
    let first = bundle("m", "g1", "v1", vec![plain("Kettle", "Teapot")]);
    f.store.load(&first, &sight).await.unwrap();
    rusqlite::Connection::open(f.file())
        .unwrap()
        .execute(
            "UPDATE candidates SET sha256 = ?1",
            [Sha256Digest::of(b"another question").to_string()],
        )
        .unwrap();
    let before = f.rows();
    // Whatever the order, others are written before the refusal or after it.
    let more = ["Tray", "Spoon"].map(|b| plain("Kettle", b));
    let mut next = vec![plain("Kettle", "Teapot"), plain("Tray", "Spoon")];
    next.extend(more);
    let refused = f.store.load(&bundle("m", "g2", "v1", next), &sight).await;
    assert_eq!(refused, Err(CandidateStoreError::SharedIdentifier));
    assert_eq!(f.rows(), before, "nothing of it, not even the run");
}

/// A sentence of a page in each place where a bundle has the name of a page. The candidate is left
/// out, the rest is loaded, and the sentence is nowhere.
#[tokio::test]
async fn a_sentence_in_the_place_of_a_page_name_leaves_no_trace() {
    let s = SENTENCE;
    let uses = || RelationName::new("uses").unwrap();
    let ab = || link("Kettle", "Teapot");
    let path = |from: &str, to: &str| {
        let link = RecordedLink {
            from: page(from),
            relation: uses(),
            to: page(to),
        };
        Evidence {
            paths: vec![visionclaw_candidate::Path::new(vec![link]).unwrap()],
            ..Default::default()
        }
    };
    let conflict = |held: &str, subject: &str, object: &str| {
        let claim = Claim::Relation {
            subject: page(subject),
            relation: Relation::Directed(uses()),
            object: page(object),
        };
        Question::conflicting_evidence([page(held)], claim).unwrap()
    };
    let none = Evidence::default;
    let places: Vec<(&str, Question, Evidence)> = vec![
        ("an end", link("Kettle", s), none()),
        (
            "a step",
            Question::missing_step(
                page("Kettle"),
                Some(page(s)),
                page("Teapot"),
                Relation::Directed(uses()),
            )
            .unwrap(),
            none(),
        ),
        ("a holder", conflict(s, "Kettle", "Teapot"), none()),
        ("a subject", conflict("Kettle", s, "Teapot"), none()),
        ("an object", conflict("Kettle", "Teapot", s), none()),
        ("a path's start", ab(), path(s, "Teapot")),
        ("a path's end", ab(), path("Kettle", s)),
        (
            "a passage for",
            ab(),
            Evidence {
                passages_for: vec![passage(s, "x")],
                ..none()
            },
        ),
        (
            "a passage against",
            ab(),
            Evidence {
                passages_against: vec![passage(s, "x")],
                ..none()
            },
        ),
        (
            "a counter note",
            ab(),
            Evidence {
                counter: vec![CounterNote {
                    code: CounterCode::OneSource,
                    pages: vec![page("Kettle"), page(s)],
                }],
                ..none()
            },
        ),
        (
            "a disproof note",
            ab(),
            Evidence {
                disproof: vec![DisproofNote {
                    code: DisproofCode::SourceDenies,
                    pages: vec![page(s)],
                }],
                ..none()
            },
        ),
    ];
    let known = ["Kettle", "Teapot", "Tray"];
    for (place, question, evidence) in places {
        let f = Fixture::new().await;
        let of = vec![asked(question, evidence, 0.5), plain("Teapot", "Tray")];
        let run = bundle("m", "g1", "v1", of);
        // The list of page digests has the sentence as well.
        assert!(run.pages().iter().any(|p| p.page.as_str() == s), "{place}");
        assert_eq!(f.store.load(&run, &sight(&known)).await, Ok(()), "{place}");
        assert!(!f.on_disk("harbour master"), "{place}");
        let left: Vec<_> = f.store.blind_after(None, 9, person('a')).await.unwrap();
        assert_eq!(left.len(), 1, "{place}: the rest is loaded");
        assert_eq!(left[0].question, link("Teapot", "Tray"), "{place}");
    }
}

/// A page digest that belongs to no candidate, the one place that is not in a candidate, makes the
/// file no bundle. The refusal does not repeat it.
#[test]
fn a_sentence_in_the_page_digests_alone_refuses_the_file_without_an_echo() {
    let good = bundle("m", "g1", "v1", vec![plain("Kettle", "Teapot")])
        .to_json()
        .unwrap();
    let content = good.split_once("\"content\":").unwrap().1;
    let content = content.strip_suffix('}').unwrap();
    let entry = format!(
        "\"pages\":[{{\"page\":\"{SENTENCE}\",\"digest\":\"{}\"}},{{",
        "0".repeat(64)
    );
    // The last list named `pages` before `candidates` is the one of the digests.
    let at = content.find("\"pages\":[{").unwrap();
    let mut content = content.to_string();
    content.replace_range(at..at + "\"pages\":[{".len(), &entry);
    let digest = Sha256Digest::of(content.as_bytes());
    let file = format!("{{\"digest\":\"{digest}\",\"content\":{content}}}");
    let refused = Bundle::from_json(&file).unwrap_err();
    assert!(matches!(
        refused,
        visionclaw_candidate::BundleError::PageDigests
    ));
    assert!(!format!("{refused} {refused:?}").contains("harbour"));
}

/// T8 in the store: every table is empty of the page, and so are the bytes of the files. There are
/// enough rows for SQLite to have split, filled and rebalanced its pages.
#[tokio::test]
async fn an_erased_page_is_in_no_table_and_in_no_byte() {
    const ROWS: usize = 400;
    // Of different lengths, so that rows move within and between the pages of the file.
    let doomed = |i: usize| format!("Doomed{i:04} {}", "x".repeat(i * 37 % 300));
    let kept = |i: usize| format!("Kept{i:04} {}", "y".repeat(i * 53 % 300));
    let f = Fixture::new().await;
    let all: Vec<String> = (0..ROWS).flat_map(|i| [doomed(i), kept(i)]).collect();
    let mut known: Vec<&str> = all.iter().map(String::as_str).collect();
    known.push("Kettle");
    let sight = sight(&known);
    let of = |name: &str| asked(link("Kettle", name), full_evidence("Kettle", name), 0.5);
    for (generation, version) in [("g1", "v1"), ("g2", "v2")] {
        let run = bundle(
            "m",
            generation,
            version,
            all.iter().map(|n| of(n)).collect(),
        );
        f.store.load(&run, &sight).await.unwrap();
    }
    for i in (0..ROWS).step_by(7) {
        for name in [doomed(i), kept(i)] {
            let id = id_of(&link("Kettle", &name));
            assert_eq!(judge(&f.store, &id, 'a').await, VerdictOutcome::Recorded);
            f.store.proposal_reference(&id).await.unwrap().unwrap();
        }
    }
    assert!(f.on_disk("Doomed0007"));

    // Two at first, so that the rest goes from a file that has holes already.
    let two = BTreeSet::from([doomed(3), doomed(200)]);
    f.store.erase_pages(two, None).await.unwrap();
    let there: BTreeSet<String> = (0..ROWS).map(kept).chain(["Kettle".to_string()]).collect();
    f.store
        .erase_pages(BTreeSet::new(), Some(there))
        .await
        .unwrap();

    let rows = f.rows();
    assert!(!format!("{rows:?}").contains("Doomed"));
    let judged = ROWS.div_ceil(7);
    for (table, left) in [
        ("candidates", ROWS),
        ("candidate_pages", 2 * ROWS),
        ("passages", 4 * ROWS),
        ("findings", 2 * ROWS),
        ("verdicts", judged),
        ("proposal_refs", judged),
        ("removed_verdicts", 0),
    ] {
        assert_eq!(rows[table].len(), left, "{table}");
    }
    assert!(!f.on_disk("Doomed"), "in the bytes of a file");
    let wal = f.dir.path().join(format!("{CANDIDATES_DB}-wal"));
    assert_eq!(std::fs::metadata(wal).map_or(0, |m| m.len()), 0);
    f.store.close().await;
}

/// The page may be named anywhere, not only in the question.
#[tokio::test]
async fn a_page_named_only_in_a_note_takes_the_candidate_with_it() {
    let f = Fixture::new().await;
    let note = Evidence {
        disproof: vec![DisproofNote {
            code: DisproofCode::LinkIsDirect,
            pages: vec![page("Hidden Cellar")],
        }],
        ..Default::default()
    };
    let noted = asked(link("Kettle", "Teapot"), note, 0.5);
    let id = id_of(&noted.question);
    let run = bundle("m", "g1", "v1", vec![noted, plain("Teapot", "Tray")]);
    let known = sight(&["Kettle", "Teapot", "Tray", "Hidden Cellar"]);
    f.store.load(&run, &known).await.unwrap();
    judge(&f.store, &id, 'a').await;
    let reference = f.store.proposal_reference(&id).await.unwrap().unwrap();
    assert_eq!(reference.len(), 32);
    let again = f.store.proposal_reference(&id).await.unwrap().unwrap();
    assert_eq!(again, reference);
    let found = f.store.candidate_of_reference(&reference).await.unwrap();
    assert_eq!(found.as_ref(), Some(&id));

    let hidden = names(&["Hidden Cellar"]);
    f.store.erase_pages(hidden, None).await.unwrap();
    assert!(!f.on_disk("Hidden Cellar") && !f.on_disk(&reference));
    assert_eq!(f.count("candidates"), 1);
    assert_eq!(f.count("verdicts"), 0);
    assert!(f.store.blind(&id, person('a')).await.unwrap().is_none());
    assert!(f.store.revealed(&id, person('a')).await.unwrap().is_none());
    assert_eq!(f.store.proposal_reference(&id).await.unwrap(), None);
    let found = f.store.candidate_of_reference(&reference).await.unwrap();
    assert_eq!(found, None);
    assert_eq!(judge(&f.store, &id, 'b').await, VerdictOutcome::NotFound);
}

/// T9 in the store: no listing and an empty one erase nothing.
#[tokio::test]
async fn no_listing_or_an_empty_one_erases_nothing() {
    let f = Fixture::new().await;
    let run = bundle("m", "g1", "v1", vec![plain("Kettle", "Teapot")]);
    f.store
        .load(&run, &sight(&["Kettle", "Teapot"]))
        .await
        .unwrap();
    let before = f.rows();
    for listing in [None, Some(BTreeSet::new())] {
        let none = BTreeSet::new();
        f.store.erase_pages(none, listing).await.unwrap();
        assert_eq!(f.rows(), before);
    }
}

/// An erasure says that it is not finished while somebody reads the old log, and the next one
/// finishes it although there is nothing left to delete.
#[tokio::test]
async fn an_erasure_that_cannot_empty_the_log_says_so_and_is_finished_later() {
    let f = Fixture::new().await;
    f.store
        .conn
        .call(|c| c.busy_timeout(std::time::Duration::from_millis(50)))
        .await
        .unwrap();
    let run = bundle("m", "g1", "v1", vec![plain("Kettle", "Hidden Cellar")]);
    f.store
        .load(&run, &sight(&["Kettle", "Hidden Cellar"]))
        .await
        .unwrap();
    let reader = rusqlite::Connection::open(f.file()).unwrap();
    reader
        .execute_batch("BEGIN; SELECT * FROM candidates;")
        .unwrap();
    let hidden = || names(&["Hidden Cellar"]);
    let refused = f.store.erase_pages(hidden(), None).await;
    assert_eq!(refused, Err(CandidateStoreError::LogInUse));
    reader.execute_batch("COMMIT;").unwrap();
    f.store.erase_pages(hidden(), None).await.unwrap();
    assert!(!f.on_disk("Hidden Cellar"));
}

/// T10.
#[tokio::test]
async fn verdicts_carry_over_go_stale_and_unjudged_candidates_go() {
    let f = Fixture::new().await;
    let sight = sight(&["Kettle", "Teapot", "Tray", "Spoon"]);
    let judged = link("Kettle", "Teapot");
    let id = id_of(&judged);
    let evidence = |text: &str| Evidence {
        passages_for: vec![passage("Kettle", text)],
        ..Default::default()
    };
    let run = |generation: &str, version: &str, text: &str| {
        let of = asked(judged.clone(), evidence(text), 0.5);
        bundle("m", generation, version, vec![of])
    };
    let first = bundle(
        "m",
        "g1",
        "v1",
        vec![
            asked(judged.clone(), evidence("old"), 0.5),
            plain("Kettle", "Tray"),
        ],
    );
    f.store.load(&first, &sight).await.unwrap();
    judge(&f.store, &id, 'a').await;
    let stale = || async {
        let own = f.store.blind(&id, person('a')).await.unwrap().unwrap().own;
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].generation.as_str(), "g1", "where it was given");
        own[0].stale
    };

    // Another method does not delete what this one found.
    let other = bundle("n", "g1", "v1", vec![plain("Tray", "Spoon")]);
    f.store.load(&other, &sight).await.unwrap();
    assert_eq!(f.count("candidates"), 3);

    // The same digests in a new generation. The candidate nobody judged is not found again.
    f.store.load(&run("g2", "v1", "old"), &sight).await.unwrap();
    assert!(!stale().await);
    assert_eq!(f.count("candidates"), 2);
    // One page digest has changed, then one passage digest alone.
    f.store.load(&run("g3", "v2", "old"), &sight).await.unwrap();
    assert!(stale().await);
    f.store.load(&run("g4", "v1", "new"), &sight).await.unwrap();
    assert!(stale().await);

    // Not found at all: it stays for the one who judged it.
    let empty = bundle("m", "g5", "v1", vec![plain("Kettle", "Spoon")]);
    f.store.load(&empty, &sight).await.unwrap();
    assert!(stale().await);
}

/// A run that is loaded between reading a question and judging it.
#[tokio::test]
async fn a_verdict_is_only_stored_on_the_evidence_that_was_seen() {
    let f = Fixture::new().await;
    let sight = sight(&["Kettle", "Teapot"]);
    let question = link("Kettle", "Teapot");
    let id = id_of(&question);
    let a = person('a');
    let run = |generation: &str, text: &str| {
        let evidence = Evidence {
            passages_for: vec![passage("Kettle", text)],
            ..Default::default()
        };
        let of = asked(question.clone(), evidence, 0.5);
        bundle("m", generation, "v1", vec![of])
    };
    let basis = || async { f.store.blind(&id, a).await.unwrap().unwrap().basis };
    f.store.load(&run("g1", "old"), &sight).await.unwrap();
    let old = basis().await;
    f.store.load(&run("g2", "old"), &sight).await.unwrap();
    assert_eq!(basis().await, old, "the same evidence in a new generation");
    f.store.load(&run("g3", "new"), &sight).await.unwrap();
    let new = basis().await;
    assert_ne!(new, old);

    let say = |revision, basis| {
        let given = NewVerdict {
            verdict: Verdict::Wrong,
            revision,
            in_room: false,
            basis,
        };
        f.store.give_verdict(&id, a, given)
    };
    use VerdictOutcome::{AlreadyGiven, BasisChanged, Recorded};
    assert_eq!(say(false, old).await.unwrap(), BasisChanged);
    assert_eq!(f.count("verdicts"), 0);
    assert_eq!(say(false, new).await.unwrap(), Recorded);
    assert_eq!(say(true, old).await.unwrap(), BasisChanged);
    assert_eq!(say(false, old).await.unwrap(), AlreadyGiven);
    assert_eq!(f.count("verdicts"), 1);
}

/// T16: also through two connections at the same moment, one blind verdict is stored.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_two_blind_verdicts_one_is_stored() {
    let f = Fixture::new().await;
    let second = SqliteCandidateRepository::open(&f.file()).await.unwrap();
    let others: Vec<String> = (0..40).map(|i| format!("Cup {i}")).collect();
    let mut known: Vec<&str> = others.iter().map(String::as_str).collect();
    known.push("Kettle");
    let of = others.iter().map(|name| plain("Kettle", name)).collect();
    let run = bundle("m", "g1", "v1", of);
    f.store.load(&run, &sight(&known)).await.unwrap();
    for name in &others {
        let id = id_of(&link("Kettle", name));
        let who = person('a');
        let (one, two) = tokio::join!(
            give(&f.store, &id, who, Verdict::Wrong, false, false),
            give(&second, &id, who, Verdict::CannotTell, false, true),
        );
        let mut outcomes = [one.unwrap(), two.unwrap()];
        outcomes.sort_by_key(|o| *o as u8);
        use VerdictOutcome::{AlreadyGiven, Recorded};
        assert_eq!(outcomes, [Recorded, AlreadyGiven]);
        assert_eq!(f.store.blind(&id, who).await.unwrap().unwrap().own.len(), 1);
    }
}

/// T16: revisions stand beside the first verdict and need one.
#[tokio::test]
async fn a_revision_keeps_the_first_verdict() {
    let f = Fixture::new().await;
    let id = id_of(&link("Kettle", "Teapot"));
    let run = bundle("m", "g1", "v1", vec![plain("Kettle", "Teapot")]);
    f.store
        .load(&run, &sight(&["Kettle", "Teapot"]))
        .await
        .unwrap();
    let a = person('a');
    let give = |verdict, revision, in_room| give(&f.store, &id, a, verdict, revision, in_room);
    let early = give(Verdict::Wrong, true, false).await.unwrap();
    assert_eq!(early, VerdictOutcome::NothingToRevise);
    for (verdict, revision, in_room) in [
        (Verdict::Wrong, false, false),
        (Verdict::CannotTell, true, true),
        (Verdict::WorthPursuing, true, false),
    ] {
        let given = give(verdict, revision, in_room).await.unwrap();
        assert_eq!(given, VerdictOutcome::Recorded);
    }
    let again = give(Verdict::AlreadyKnown, false, false).await.unwrap();
    assert_eq!(again, VerdictOutcome::AlreadyGiven);
    let seen = f.store.revealed(&id, a).await.unwrap().unwrap();
    let said = seen
        .verdicts
        .iter()
        .map(|v| (v.verdict, v.revision, v.in_room));
    assert_eq!(
        said.collect::<Vec<_>>(),
        [
            (Verdict::Wrong, false, false),
            (Verdict::CannotTell, true, true),
            (Verdict::WorthPursuing, true, false)
        ]
    );
    assert_eq!(seen.blind.own, seen.verdicts);
}

/// T14 and T15 in the store: the bytes a person gets who has not judged are the same whatever
/// others do, and `revealed` gives that person nothing.
#[tokio::test]
async fn others_verdicts_change_nothing_in_the_blind_read() {
    let f = Fixture::new().await;
    let sight = sight(&["Kettle", "Teapot", "Tray"]);
    let evidence = full_evidence("Kettle", "Teapot");
    let of = asked(link("Kettle", "Teapot"), evidence, 0.8125);
    let id = id_of(&of.question);
    let run = bundle(
        "secret-method",
        "g1",
        "v1",
        vec![of, plain("Teapot", "Tray")],
    );
    f.store.load(&run, &sight).await.unwrap();
    let b = person('b');
    let seen = || async {
        let one = f.store.blind(&id, b).await.unwrap();
        let list = f.store.blind_after(None, 10, b).await.unwrap();
        format!("{one:?} {list:?}")
    };
    let before = seen().await;
    for hint in ["secret-method", "0.8125", "score"] {
        assert!(!before.contains(hint), "{hint}");
    }
    judge(&f.store, &id, 'a').await;
    let revised = give(
        &f.store,
        &id,
        person('a'),
        Verdict::WorthPursuing,
        true,
        true,
    );
    revised.await.unwrap();
    f.store.proposal_reference(&id).await.unwrap();
    assert_eq!(seen().await, before);
    assert!(f.store.revealed(&id, b).await.unwrap().is_none());

    // A run that does not find it any more would delete it, had nobody judged it. That it is
    // still there would tell, so for the others it is not.
    let next = bundle("secret-method", "g2", "v1", vec![plain("Teapot", "Tray")]);
    f.store.load(&next, &sight).await.unwrap();
    assert!(f.store.blind(&id, b).await.unwrap().is_none());
    let list = f.store.blind_after(None, 10, b).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(judge(&f.store, &id, 'b').await, VerdictOutcome::NotFound);
    let a = person('a');
    let mine = f.store.revealed(&id, a).await.unwrap().unwrap();
    assert_eq!(mine.verdicts.len(), 2);
    assert_eq!(f.store.blind_after(None, 10, a).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_verdict_reveals_the_findings_and_the_others() {
    let f = Fixture::new().await;
    let sight = sight(&["Kettle", "Teapot"]);
    let question = link("Kettle", "Teapot");
    let id = id_of(&question);
    for (method, score) in [("m", 0.1), ("n", 0.7)] {
        let of = asked(question.clone(), Evidence::default(), score);
        let run = bundle(method, "g1", "v1", vec![of]);
        f.store.load(&run, &sight).await.unwrap();
    }
    judge(&f.store, &id, 'a').await;
    judge(&f.store, &id, 'b').await;
    let seen = f.store.revealed(&id, person('b')).await.unwrap().unwrap();
    let said = seen
        .findings
        .iter()
        .map(|v| (v.method.name.as_str(), v.finding.score));
    assert_eq!(said.collect::<Vec<_>>(), [("m", 0.1), ("n", 0.7)]);
    let own: Vec<_> = seen
        .verdicts
        .iter()
        .map(|v| (v.author.clone(), v.own))
        .collect();
    assert_eq!(
        own,
        [(person('a').clone(), false), (person('b').clone(), true)]
    );
    assert_eq!(seen.removed_verdicts, 0);
}

/// ADR-2280, point 10.
#[tokio::test]
async fn an_erased_person_leaves_a_note_that_names_nobody() {
    let f = Fixture::new().await;
    let id = id_of(&link("Kettle", "Teapot"));
    let run = bundle("m", "g1", "v1", vec![plain("Kettle", "Teapot")]);
    f.store
        .load(&run, &sight(&["Kettle", "Teapot"]))
        .await
        .unwrap();
    let a = person('a');
    judge(&f.store, &id, 'a').await;
    judge(&f.store, &id, 'b').await;
    let revise = give(&f.store, &id, a, Verdict::Wrong, true, false);
    revise.await.unwrap();

    f.store.erase_person(a).await.unwrap();
    assert!(!f.on_disk(a.as_str()));
    let seen = f.store.revealed(&id, person('b')).await.unwrap().unwrap();
    assert_eq!(seen.verdicts.len(), 1);
    assert_eq!(
        seen.removed_verdicts, 1,
        "a verdict and its revision are one"
    );
    let note = &f.rows()["removed_verdicts"];
    assert_eq!(*note, [format!("Text({:?})|Integer(1)", id.as_str())]);

    // Blind again, and may judge again.
    assert!(f.store.revealed(&id, a).await.unwrap().is_none());
    f.store.erase_person(a).await.unwrap();
    assert_eq!(f.rows()["removed_verdicts"].len(), 1, "nothing to remove");
    assert_eq!(judge(&f.store, &id, 'a').await, VerdictOutcome::Recorded);
}

/// T11: an old copy that is put back has the candidate again. It is not shown, and the next sync
/// erases it although that sync reads no page: the record of unpublished pages knows.
#[tokio::test]
async fn a_restored_copy_shows_nothing_of_a_page_that_is_private_now() {
    use crate::services::candidate_erasure::{erase_after_sync, names_held_back};
    use crate::services::withheld_pages::Judged;
    let f = Fixture::new().await;
    let copy = f.dir.path().join("copy");
    let run = bundle("m", "g1", "v1", vec![plain("Kettle", "Hidden Cellar")]);
    let known = sight(&["Kettle", "Hidden Cellar"]);
    f.store.load(&run, &known).await.unwrap();
    let to = copy.to_string_lossy().into_owned();
    rusqlite::Connection::open(f.file())
        .unwrap()
        .execute("VACUUM INTO ?1", [to])
        .unwrap();
    let private = Withheld {
        page: by_path("knowledge/Hidden Cellar.md", &["knowledge".into()]),
        unread: false,
        gone: false,
    };
    let held_back = || names_held_back(&Judged::new(), std::slice::from_ref(&private));

    let restored = SqliteCandidateRepository::open_existing(&copy)
        .await
        .unwrap()
        .unwrap();
    let all = restored.blind_after(None, 10, person('a')).await.unwrap();
    assert_eq!(all.len(), 1, "the copy has it");
    // The page has left the graph; or it has not yet, and only the record says so.
    let record = std::slice::from_ref(&private);
    for now in [
        sight(&["Kettle"]),
        sight_with(&["Kettle", "Hidden Cellar"], record),
    ] {
        assert!(!now.may_show(&all[0].question, &all[0].evidence));
    }
    erase_after_sync(Some(&restored), held_back(), None)
        .await
        .unwrap();
    let left = restored.blind_after(None, 10, person('a')).await.unwrap();
    assert!(left.is_empty());
    restored.close().await;
    let bytes = std::fs::read(&copy).unwrap();
    assert!(!bytes.windows(13).any(|w| w == b"Hidden Cellar"));
}

/// A database error is told by its code: SQLite's and rusqlite's messages can quote a value.
#[test]
fn an_error_never_quotes_a_value() {
    let c = rusqlite::Connection::open_in_memory().unwrap();
    let wrong = c.query_row("SELECT 'Hidden Cellar'", [], |r| r.get::<_, i64>(0));
    let missing = c.prepare("SELECT * FROM \"Hidden Cellar\"").map(drop);
    for e in [wrong.unwrap_err(), missing.unwrap_err()] {
        let e = CandidateStoreError::from(e);
        assert!(!format!("{e} {e:?}").contains("Cellar"), "{e:?}");
    }
    let bad = parsed::<CandidateId>("Hidden Cellar".into()).unwrap_err();
    assert!(!format!("{bad} {bad:?}").contains("Cellar"));
}

/// ADR-2280 and WIRING-PLAN 2.8: a candidate is never a fact and is never announced. The types
/// say so already, since the store holds one SQLite connection; this notices an import.
#[test]
fn the_files_of_this_feature_know_no_graph_store_and_no_socket() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in [
        "src/adapters/sqlite_candidate_repository.rs",
        "src/services/candidate_sight.rs",
        "src/services/candidate_erasure.rs",
        "src/services/candidate_passages.rs",
        "src/handlers/candidate_handler.rs",
        "src/handlers/candidate_caller.rs",
    ] {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        let code: String = text
            .lines()
            .take_while(|line| *line != "#[cfg(test)]" || file.contains("repository"))
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase();
        for word in [
            "oxigraph",
            "quad",
            "triple",
            "sparql",
            "broker",
            "websocket",
            "broadcast",
            "do_send",
            "log::",
            "println",
        ] {
            assert!(!code.contains(word), "{file} has {word:?}");
        }
    }
}
