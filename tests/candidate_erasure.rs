//! What a sync does to the co-analysis store (ADR-2280, point 9; T8 and T9 of
//! `crates/coanalysis/WIRING-PLAN.md`): the real sync over a small made-up corpus, with real files.
//! No server, no socket and no GPU.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::ThreadId;

use visionclaw_candidate::{
    Bundle, BundleCandidate, CandidateId, CounterCode, CounterNote, Evidence, Finding, MethodRef,
    PageName, PublicKey, Question, Relation, RunHeader, Sha256Digest, SimplestMethod, Token,
    Verdict,
};
use visionclaw_server::adapters::sqlite_candidate_repository::{NewVerdict, CANDIDATES_DB};
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{
    OxigraphGraphRepository, OxigraphOntologyRepository, SqliteCandidateRepository,
};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::candidate_sight::{CandidateSight, SightError};
use visionclaw_server::services::corpus_source::{CorpusPage, CorpusSource, SourceDescriptor};
use visionclaw_server::services::github_sync_service::{GitHubSyncService, SyncStatistics};

const PUBLIC: &str = "---\npublic: true\n---\n\nA made-up page.\n";
const PRIVATE: &str = "---\npublic: false\n---\n\nHeld back.\n";

/// Every log line of this process, whatever its level, with the thread it came from.
struct Heard(Mutex<Vec<(ThreadId, String)>>);

impl log::Log for Heard {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        let line = format!("{} {}", record.target(), record.args());
        let from = std::thread::current().id();
        self.0.lock().unwrap().push((from, line));
    }
    fn flush(&self) {}
}

fn heard() -> &'static Heard {
    static HEARD: OnceLock<&'static Heard> = OnceLock::new();
    HEARD.get_or_init(|| {
        let heard: &'static Heard = Box::leak(Box::new(Heard(Mutex::default())));
        log::set_logger(heard).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
        heard
    })
}

/// A repository in memory whose listing leaves out the pages in `left_out`.
#[derive(Default)]
struct Corpus {
    bases: Vec<String>,
    pages: Mutex<BTreeMap<String, String>>,
    left_out: Mutex<BTreeSet<String>>,
    unreadable: Mutex<BTreeSet<String>>,
    incomplete: AtomicU64,
}

#[async_trait::async_trait]
impl CorpusSource for Corpus {
    fn describe(&self) -> SourceDescriptor {
        SourceDescriptor {
            kind: "github",
            location: "synthetic/corpus@main".into(),
            base_paths: self.bases.clone(),
        }
    }
    fn base_paths(&self) -> &[String] {
        &self.bases
    }
    async fn list_pages(&self) -> Result<Vec<CorpusPage>, String> {
        let left_out = self.left_out.lock().unwrap();
        if !left_out.is_empty() {
            self.incomplete.fetch_add(1, Ordering::SeqCst);
        }
        let pages = self.pages.lock().unwrap();
        let listed = pages.iter().filter(|(path, _)| !left_out.contains(*path));
        Ok(listed
            .map(|(path, text)| CorpusPage {
                change_marker: format!("marker of {text}"),
                ..self.page_at(path).unwrap()
            })
            .collect())
    }
    async fn files_left_out(&self) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    async fn vocabulary(&self) -> Result<Option<vault_core::Vocabulary>, String> {
        Ok(None)
    }
    fn incomplete_listings(&self) -> u64 {
        self.incomplete.load(Ordering::SeqCst)
    }
    fn page_at(&self, path: &str) -> Option<CorpusPage> {
        Some(CorpusPage {
            name: path.rsplit('/').next().unwrap().into(),
            path: path.into(),
            change_marker: String::new(),
            size: 0,
            fetch_ref: path.into(),
        })
    }
    async fn list_pages_under(&self, _: &str) -> Result<Vec<CorpusPage>, String> {
        Err("no such folder".into())
    }
    async fn fetch_page(&self, page: &CorpusPage) -> Result<String, String> {
        if self.unreadable.lock().unwrap().contains(&page.path) {
            return Err("not readable now".into());
        }
        let pages = self.pages.lock().unwrap();
        pages.get(&page.path).cloned().ok_or("gone".into())
    }
}

fn page(name: &str) -> PageName {
    PageName::new(name).unwrap()
}

fn me() -> PublicKey {
    PublicKey::new("a".repeat(64)).unwrap()
}

fn between(a: &str, b: &str) -> Question {
    Question::missing_link(page(a), page(b), Relation::Unstated).unwrap()
}

fn id(a: &str, b: &str) -> CandidateId {
    let bytes = between(a, b).canonical_bytes();
    CandidateId::new(visionclaw_domain::uri::candidate(bytes)).unwrap()
}

fn asked(question: Question, evidence: Evidence) -> BundleCandidate {
    BundleCandidate {
        question,
        evidence,
        finding: Finding {
            score: 0.5,
            simplest: SimplestMethod::NoneFindsIt,
            comparison: None,
            novelty: None,
        },
    }
}

fn bundle(candidates: Vec<BundleCandidate>) -> Bundle {
    let named = candidates
        .iter()
        .flat_map(|c| c.evidence.named_pages(&c.question));
    let digests = named
        .map(|p| (p.clone(), Sha256Digest::of(p.as_str().as_bytes())))
        .collect();
    let token = |t: &str| Token::new(t).unwrap();
    let run = RunHeader {
        generation: token("g1"),
        synthetic: true,
        method: MethodRef {
            name: token("made-up"),
            version: token("1"),
        },
        seed: 1,
        source_digest: Sha256Digest::of(b"code"),
    };
    Bundle::new(run, candidates, &digests).unwrap()
}

struct Harness {
    dir: tempfile::TempDir,
    corpus: Arc<Corpus>,
    service: GitHubSyncService,
    graph: Arc<OxigraphGraphRepository>,
    onto: Arc<OxigraphOntologyRepository>,
    settings: Arc<SqliteSettingsRepository>,
    store: Option<Arc<SqliteCandidateRepository>>,
}

impl Harness {
    /// A synced corpus in which `Kettle`, `Teapot` and every one of `pages` is public. `Kettle` is
    /// in both vaults' listings, so neither base path is ever empty.
    async fn new(pages: &[&str], with_store: bool) -> Self {
        heard();
        let dir = tempfile::tempdir().unwrap();
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
        let onto = Arc::new(onto.unwrap());
        let graph = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
        let settings = SqliteSettingsRepository::open(&dir.path().join("settings.sqlite3")).await;
        let settings = Arc::new(settings.unwrap());
        std::fs::create_dir(dir.path().join("co")).unwrap();
        let store = match with_store {
            true => {
                let path = dir.path().join("co").join(CANDIDATES_DB);
                let store = SqliteCandidateRepository::open(&path).await;
                Some(Arc::new(store.unwrap()))
            }
            false => None,
        };
        let corpus = Arc::new(Corpus {
            bases: vec!["knowledge".into(), "working".into()],
            ..Default::default()
        });
        let service = GitHubSyncService::new(
            corpus.clone(),
            graph.clone() as Arc<dyn KnowledgeGraphRepository>,
            onto.clone(),
            settings.clone(),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        )
        .with_candidates(store.clone());
        let h = Self {
            dir,
            corpus,
            service,
            graph,
            onto,
            settings,
            store,
        };
        for name in ["knowledge/Kettle.md", "working/Teapot.md"] {
            h.write(name, PUBLIC);
        }
        for path in pages {
            h.write(path, PUBLIC);
        }
        h.sync().await;
        h
    }

    fn write(&self, path: &str, text: &str) {
        let mut pages = self.corpus.pages.lock().unwrap();
        pages.insert(path.into(), text.into());
    }

    fn delete(&self, path: &str) {
        self.corpus.pages.lock().unwrap().remove(path);
    }

    async fn sync(&self) -> SyncStatistics {
        self.corpus.left_out.lock().unwrap().clear();
        let stats = self.service.sync_graphs().await.unwrap();
        assert!(stats.errors.is_empty(), "{:?}", stats.errors);
        assert!(!stats.store_replaced, "never a full sync");
        stats
    }

    async fn sync_without(&self, left_out: &[&str]) -> SyncStatistics {
        *self.corpus.left_out.lock().unwrap() = left_out.iter().map(|p| p.to_string()).collect();
        self.service.sync_graphs().await.unwrap()
    }

    fn store(&self) -> &SqliteCandidateRepository {
        self.store.as_deref().unwrap()
    }

    async fn sight(&self) -> Result<CandidateSight, SightError> {
        let graph = self.graph.load_graph().await.unwrap();
        CandidateSight::of(&graph, &self.settings.withheld_pages().await.unwrap())
    }

    /// Load these candidates and give a verdict on each.
    async fn load_judged(&self, candidates: Vec<BundleCandidate>) {
        let sight = self.sight().await.unwrap();
        let ids = candidates.iter().map(|c| c.question.canonical_bytes());
        let ids: Vec<_> = ids.map(visionclaw_domain::uri::candidate).collect();
        self.store()
            .load(&bundle(candidates), &sight)
            .await
            .unwrap();
        for id in ids {
            let id = CandidateId::new(id).unwrap();
            let me = me();
            let seen = self.store().blind(&id, &me).await.unwrap().unwrap();
            let verdict = NewVerdict {
                verdict: Verdict::Wrong,
                revision: false,
                in_room: false,
                basis: seen.basis,
            };
            let given = self.store().give_verdict(&id, &me, verdict);
            let given = given.await.unwrap();
            assert_eq!(format!("{given:?}"), "Recorded", "all of them are public");
            self.store().proposal_reference(&id, &me).await.unwrap();
        }
    }

    async fn has(&self, a: &str, b: &str) -> bool {
        let read = self.store().blind(&id(a, b), &me()).await;
        read.unwrap().is_some()
    }

    /// Whether `word` is in any byte of the store's files.
    fn on_disk(&self, word: &str) -> bool {
        let files = std::fs::read_dir(self.dir.path().join("co")).unwrap();
        files.into_iter().any(|file| {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            bytes.windows(word.len()).any(|w| w == word.as_bytes())
        })
    }
}

/// T8. A page made private, a published note that loses its flag and a deleted page, each under
/// its own word, and one that only a note of the evidence names.
#[actix_rt::test]
async fn a_page_that_is_not_public_any_more_leaves_nothing() {
    let h = Harness::new(
        &[
            "knowledge/Zanzibarsecret.md",
            "working/Quixoticsecret.md",
            "knowledge/Deep___Vermilionsecret.md",
            "knowledge/Obsidiansecret.md",
        ],
        true,
    )
    .await;
    let note = Evidence {
        counter: vec![CounterNote {
            code: CounterCode::OneSource,
            pages: vec![page("Obsidiansecret")],
        }],
        ..Default::default()
    };
    let none = Evidence::default;
    h.load_judged(vec![
        asked(between("Kettle", "Zanzibarsecret"), none()),
        asked(between("Kettle", "Quixoticsecret"), none()),
        asked(between("Teapot", "Deep/Vermilionsecret"), none()),
        asked(between("Kettle", "Teapot"), note),
    ])
    .await;
    let words = [
        "Zanzibarsecret",
        "Quixoticsecret",
        "Vermilionsecret",
        "Obsidiansecret",
    ];
    assert!(words.iter().all(|word| h.on_disk(word)));

    h.write("knowledge/Zanzibarsecret.md", PRIVATE);
    h.write("working/Quixoticsecret.md", "No frontmatter any more.\n");
    h.delete("knowledge/Deep___Vermilionsecret.md");
    h.write("knowledge/Obsidiansecret.md", PRIVATE);
    h.sync().await;
    for word in words {
        assert!(!h.on_disk(word), "{word}");
    }
    assert!(!h.has("Kettle", "Teapot").await, "its note named one");
}

/// T8. What a sync that erases logs and answers is what one with an empty store does, but for
/// times and folders. The sync runs on the test's own thread, so other tests do not mix in.
#[actix_rt::test]
async fn a_sync_says_nothing_of_what_it_erased() {
    let mut said = Vec::new();
    for loaded in [true, false] {
        let h = Harness::new(&["knowledge/Page of the log test.md"], true).await;
        if loaded {
            let question = between("Kettle", "Page of the log test");
            let of = asked(question, Evidence::default());
            h.load_judged(vec![of]).await;
        }
        h.write("knowledge/Page of the log test.md", PRIVATE);
        heard().0.lock().unwrap().clear();
        let stats = h.sync().await;
        let lines = heard().0.lock().unwrap().clone();
        assert!(!h.on_disk("Page of the log test"));
        let here = std::thread::current().id();
        // On any thread, because the store works on its own. The one sentence that the sync of
        // another test says is not of this one; said by this one, it is on this thread.
        let about = |(from, l): &&(_, String)| {
            let of_another = *from != here && l.contains("something in it cannot be read");
            !of_another && (l.contains("candidate") || l.contains("co-analysis"))
        };
        let about: Vec<_> = lines.iter().filter(about).collect();
        assert!(about.is_empty(), "{about:?}");
        let own = lines.into_iter().filter(|(from, _)| *from == here);
        let own: Vec<String> = own.map(|(_, line)| without_times(&line)).collect();
        assert!(own.iter().any(|line| line.contains("Sync complete")));
        said.push((own, stats.errors, stats.every_page_read_because));
    }
    assert_eq!(said[0], said[1]);
}

/// A duration is a number with a unit; only the numbers and units are taken out.
fn without_times(line: &str) -> String {
    let words = line.split(' ').map(|word| {
        let is_time = word.starts_with(|c: char| c.is_ascii_digit())
            && ["s", "ms", "\u{b5}s", "ns"].iter().any(|unit| {
                let number = word.trim_end_matches([',', '.', ')']).strip_suffix(unit);
                number.is_some_and(|n| n.parse::<f64>().is_ok())
            });
        if is_time {
            "TIME"
        } else {
            word
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

/// T9. Pages that a listing left out stay; a listed one that turned private goes all the same.
#[actix_rt::test]
async fn an_incomplete_listing_erases_only_what_was_judged() {
    let h = Harness::new(
        &["knowledge/Left Out.md", "knowledge/Private Soon.md"],
        true,
    )
    .await;
    let none = Evidence::default;
    h.load_judged(vec![
        asked(between("Kettle", "Left Out"), none()),
        asked(between("Kettle", "Private Soon"), none()),
        asked(between("Kettle", "Teapot"), none()),
    ])
    .await;
    h.write("knowledge/Private Soon.md", PRIVATE);
    h.delete("knowledge/Left Out.md");
    h.sync_without(&["knowledge/Left Out.md", "working/Teapot.md"])
        .await;
    assert!(h.has("Kettle", "Left Out").await && h.has("Kettle", "Teapot").await);
    assert!(!h.has("Kettle", "Private Soon").await);

    // The complete listing says that the page is gone. Nothing else changed in it.
    h.sync().await;
    assert!(!h.has("Kettle", "Left Out").await);
    assert!(h.has("Kettle", "Teapot").await);
}

/// T9. The sync's own record of its pages may be lost, so that it cannot tell what the listing left
/// out. An incomplete listing still says of no page that it is gone.
#[actix_rt::test]
async fn an_incomplete_listing_says_nothing_of_a_page_nobody_has_on_record() {
    let h = Harness::new(&["knowledge/Left Out.md"], true).await;
    let of = asked(between("Kettle", "Left Out"), Evidence::default());
    h.load_judged(vec![of]).await;
    let left_out = "knowledge/Left Out.md";
    let forgotten = [left_out.to_string()];
    h.settings.remove_file_sha1s(&forgotten).await.unwrap();
    h.sync_without(&[left_out]).await;
    assert!(h.has("Kettle", "Left Out").await);
}

/// T9. A listing with nothing in it, and a vault that is not mounted, erase nothing.
#[actix_rt::test]
async fn an_empty_corpus_or_vault_erases_nothing() {
    let h = Harness::new(&["working/Saucer.md"], true).await;
    let none = Evidence::default;
    h.load_judged(vec![
        asked(between("Kettle", "Saucer"), none()),
        asked(between("Kettle", "Teapot"), none()),
    ])
    .await;
    let all = std::mem::take(&mut *h.corpus.pages.lock().unwrap());
    let _ = h.service.sync_graphs().await;
    assert!(h.has("Kettle", "Saucer").await && h.has("Kettle", "Teapot").await);

    let knowledge = all.clone().into_iter();
    *h.corpus.pages.lock().unwrap() = knowledge
        .filter(|(path, _)| path.starts_with("knowledge/"))
        .collect();
    h.service.sync_graphs().await.unwrap();
    assert!(h.has("Kettle", "Saucer").await && h.has("Kettle", "Teapot").await);

    // Mounted again without one of them: that one is gone.
    *h.corpus.pages.lock().unwrap() = all;
    h.delete("working/Saucer.md");
    h.sync().await;
    assert!(!h.has("Kettle", "Saucer").await);
    assert!(h.has("Kettle", "Teapot").await);
}

/// Review of S2, B1. A vault is not mounted, and the settings store is a new one, so that nobody can
/// tell which pages that vault had.
#[actix_rt::test]
async fn an_unmounted_vault_nobody_has_on_record_erases_nothing() {
    let h = Harness::new(&["working/Saucer.md"], true).await;
    let of = asked(between("Kettle", "Saucer"), Evidence::default());
    h.load_judged(vec![of]).await;
    let mut all = h.corpus.pages.lock().unwrap().clone();
    let paths: Vec<String> = all.keys().cloned().collect();
    h.settings.remove_file_sha1s(&paths).await.unwrap();
    all.retain(|path, _| path.starts_with("knowledge/"));
    *h.corpus.pages.lock().unwrap() = all;
    h.service.sync_graphs().await.unwrap();
    assert!(h.has("Kettle", "Saucer").await);
}

/// Review of S2, B1. The real source of a vault on disk, with a folder that for one sync gives its
/// names and does not let anybody look at them.
#[cfg(unix)]
#[actix_rt::test]
async fn files_that_cannot_be_looked_at_are_not_gone() {
    use std::os::unix::fs::PermissionsExt;
    use visionclaw_server::services::corpus_source::LocalDirectorySource;
    let mut h = Harness::new(&["knowledge/Disk/Saucer.md"], true).await;
    let of = asked(between("Kettle", "Disk/Saucer"), Evidence::default());
    h.load_judged(vec![of]).await;
    let vault = h.dir.path().join("vault");
    for path in h.corpus.pages.lock().unwrap().keys() {
        let path = vault.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, PUBLIC).unwrap();
    }
    let folder = vault.join("knowledge/Disk");
    std::os::unix::fs::symlink("nowhere", vault.join("knowledge/Link.md")).unwrap();
    std::os::unix::fs::symlink("Round.md", vault.join("knowledge/Round.md")).unwrap();
    let source = Arc::new(LocalDirectorySource::new(
        &vault,
        vec!["knowledge".into(), "working".into()],
    ));
    h.service = GitHubSyncService::new(
        source.clone(),
        h.graph.clone() as Arc<dyn KnowledgeGraphRepository>,
        h.onto.clone(),
        h.settings.clone(),
        Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
    )
    .with_candidates(h.store.clone());
    h.service.sync_graphs().await.unwrap();
    assert!(h.has("Kettle", "Disk/Saucer").await);
    assert_eq!(source.incomplete_listings(), 0, "links to nothing");

    let allow = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&folder, mode).unwrap();
    };
    // Names without a look at them, then not even the names.
    for mode in [0o444, 0o000] {
        allow(mode);
        // The super-user sees everything, and then there is nothing to test.
        let blind = std::fs::metadata(folder.join("Saucer.md")).is_err();
        let before = source.incomplete_listings();
        h.service.sync_graphs().await.unwrap();
        allow(0o755);
        assert_eq!(source.incomplete_listings() > before, blind, "{mode:o}");
        assert!(h.has("Kettle", "Disk/Saucer").await, "{mode:o}");
    }
    std::fs::remove_file(folder.join("Saucer.md")).unwrap();
    h.service.sync_graphs().await.unwrap();
    assert!(!h.has("Kettle", "Disk/Saucer").await, "really gone");
}

/// Review of S2, M1. The name is a public page's, so the verdicts on it stay. They are hidden while
/// the private note is there, and go once no public page has the name.
#[actix_rt::test]
async fn a_private_note_hides_the_public_page_of_its_name_and_erases_nothing() {
    let h = Harness::new(&[], true).await;
    let of = asked(between("Kettle", "Teapot"), Evidence::default());
    h.load_judged(vec![of.clone()]).await;
    let shown = || async {
        let sight = h.sight().await.unwrap();
        sight.may_show(&of.question, &of.evidence)
    };
    assert!(shown().await);
    h.write("working/Kettle.md", PRIVATE);
    // The first sync reads the note, the second only has it on record.
    for _ in 0..2 {
        h.sync().await;
        assert!(h.has("Kettle", "Teapot").await && !shown().await);
    }
    h.delete("working/Kettle.md");
    h.sync().await;
    assert!(h.has("Kettle", "Teapot").await && shown().await);

    h.write("working/Kettle.md", PRIVATE);
    h.write("knowledge/Kettle.md", PRIVATE);
    // So that the vault has another page.
    h.write("knowledge/Tray.md", PUBLIC);
    h.sync().await;
    assert!(!h.has("Kettle", "Teapot").await);
}

/// Review of S2, minor 4. Somebody forgets to close the frontmatter, or mistypes it.
#[actix_rt::test]
async fn a_typing_error_hides_a_page_and_erases_nothing() {
    for typo in [
        "---\npublic: true\nText.\n",
        "---\npublic: [true\n---\nText.\n",
    ] {
        let h = Harness::new(&["knowledge/Tray.md"], true).await;
        let of = asked(between("Kettle", "Tray"), Evidence::default());
        h.load_judged(vec![of.clone()]).await;
        h.write("knowledge/Tray.md", typo);
        // The first sync reads the page, the second only has it on record.
        for _ in 0..2 {
            h.sync().await;
            let sight = h.sight().await.unwrap();
            assert!(!sight.may_show(&of.question, &of.evidence), "{typo}");
            assert!(h.has("Kettle", "Tray").await, "{typo}");
        }
        h.write("knowledge/Tray.md", PRIVATE);
        h.sync().await;
        assert!(!h.has("Kettle", "Tray").await, "{typo}");
    }
}

/// Review of S2, M4. Every store is put back from the same old copy, so the graph and the record do
/// not know either that the page has turned private. Nothing counts as checked before a sync has
/// finished, and then the candidate is gone.
#[actix_rt::test]
async fn a_store_is_checked_by_the_first_sync_that_finishes() {
    let h = Harness::new(&["knowledge/Restored Secret.md"], true).await;
    let of = asked(between("Kettle", "Restored Secret"), Evidence::default());
    h.load_judged(vec![of.clone()]).await;
    assert!(h.store().is_checked(), "by the sync of the harness");

    // A new process over the old files.
    let mut h = h;
    let path = h.dir.path().join("co").join(CANDIDATES_DB);
    let store = SqliteCandidateRepository::open(&path).await.unwrap();
    h.store = Some(Arc::new(store));
    let service = GitHubSyncService::new(
        h.corpus.clone(),
        h.graph.clone() as Arc<dyn KnowledgeGraphRepository>,
        h.onto.clone(),
        h.settings.clone(),
        Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
    );
    h.service = service.with_candidates(h.store.clone());
    h.write("knowledge/Restored Secret.md", PRIVATE);
    let sight = h.sight().await.unwrap();
    assert!(sight.may_show(&of.question, &of.evidence), "nobody knows");
    assert!(!h.store().is_checked());

    // A sync that fails, and one that could not erase, do not count.
    let all = std::mem::take(&mut *h.corpus.pages.lock().unwrap());
    let _ = h.service.sync_graphs().await;
    assert!(!h.store().is_checked());
    *h.corpus.pages.lock().unwrap() = all;
    let reader = rusqlite::Connection::open(&path).unwrap();
    reader
        .execute_batch("BEGIN; SELECT * FROM candidates;")
        .unwrap();
    let stats = h.service.sync_graphs().await.unwrap();
    assert!(!stats.errors.is_empty() && !h.store().is_checked());
    drop(reader);

    h.sync().await;
    assert!(h.store().is_checked());
    assert!(!h.on_disk("Restored Secret"));
}

/// A page nobody could read has not been judged, so people's verdicts stay.
#[actix_rt::test]
async fn a_page_that_cannot_be_read_now_erases_nothing() {
    let h = Harness::new(&["knowledge/Saucer.md"], true).await;
    let of = asked(between("Kettle", "Saucer"), Evidence::default());
    h.load_judged(vec![of]).await;
    h.write("knowledge/Saucer.md", "changed, and not readable");
    let path = "knowledge/Saucer.md".to_string();
    h.corpus.unreadable.lock().unwrap().insert(path);
    let _ = h.service.sync_graphs().await;
    assert!(h.has("Kettle", "Saucer").await);
}

/// The page turned private while the store was not there, as when an old copy is put back. The
/// next ordinary sync reads no page and still erases, because the page is on record.
#[actix_rt::test]
async fn a_candidate_that_came_back_goes_with_the_next_ordinary_sync() {
    let h = Harness::new(&["knowledge/Restored Secret.md"], true).await;
    let then = h.sight().await.unwrap();
    h.write("knowledge/Restored Secret.md", PRIVATE);
    h.sync().await;
    let of = asked(between("Kettle", "Restored Secret"), Evidence::default());
    let old = bundle(vec![of.clone()]);

    // Loaded by what is public now, it is not let in.
    let now = h.sight().await.unwrap();
    h.store().load(&old, &now).await.unwrap();
    assert!(!h.on_disk("Restored Secret"));
    // By what was public then, it is what a restored copy has.
    h.store().load(&old, &then).await.unwrap();
    assert!(h.on_disk("Restored Secret"));
    assert!(!now.may_show(&of.question, &of.evidence), "not shown");

    let stats = h.sync().await;
    assert_eq!(stats.kg_files_processed, 0, "no page was read");
    assert!(stats.every_page_read_because.is_empty());
    assert!(!h.on_disk("Restored Secret"));
}

/// Final review, J2. A candidate that cannot be read stays for an administrator, who is told that
/// there is something and not what; it still goes with its page.
#[actix_rt::test]
async fn a_sync_says_that_a_candidate_cannot_be_read_and_leaves_it_until_its_page_goes() {
    let h = Harness::new(&["knowledge/Garbled Page.md"], true).await;
    let of = |a: &str, b: &str| asked(between(a, b), Evidence::default());
    h.load_judged(vec![of("Kettle", "Garbled Page"), of("Kettle", "Teapot")])
        .await;
    let garbled = id("Kettle", "Garbled Page");
    let file = rusqlite::Connection::open(h.dir.path().join("co").join(CANDIDATES_DB)).unwrap();
    let spoil = "UPDATE candidates SET question = '{}' WHERE id = ?1";
    assert_eq!(file.execute(spoil, [garbled.as_str()]).unwrap(), 1);

    let stats = h.sync_without(&[]).await;
    assert_eq!(stats.errors.len(), 1, "{:?}", stats.errors);
    assert!(stats.errors[0].contains("cannot be read"));
    for word in ["Garbled", garbled.as_str(), "sha256"] {
        assert!(!stats.errors[0].contains(word));
    }
    assert!(h.store().is_checked(), "the others are shown");
    assert!(!h.has("Kettle", "Garbled Page").await && h.has("Kettle", "Teapot").await);
    assert!(h.on_disk(garbled.as_str()), "nothing is lost by itself");

    h.write("knowledge/Garbled Page.md", PRIVATE);
    h.sync().await;
    assert!(!h.on_disk(garbled.as_str()) && !h.on_disk("Garbled Page"));
    assert!(h.has("Kettle", "Teapot").await);
}

/// A sync makes no store, and candidates leave no trace in the graph store.
#[actix_rt::test]
async fn the_graph_store_is_the_same_with_and_without_candidates() {
    let without = Harness::new(&["knowledge/Saucer.md"], false).await;
    let files = std::fs::read_dir(without.dir.path().join("co")).unwrap();
    assert_eq!(files.count(), 0, "a sync makes no store");

    let h = Harness::new(&["knowledge/Saucer.md"], true).await;
    let quads = |h: &Harness| {
        let quads = h.onto.store().iter().map(|q| q.unwrap().to_string());
        quads.collect::<BTreeSet<_>>()
    };
    let before = quads(&h);
    let of = asked(between("Kettle", "Saucer"), Evidence::default());
    h.load_judged(vec![of]).await;
    assert_eq!(quads(&h), before, "loading and judging");
    h.sync().await;
    let after = quads(&h);
    assert!(h.has("Kettle", "Saucer").await);
    assert!(!after.iter().any(|quad| quad.contains(":candidate:")));
    let nodes = |g: Arc<visionclaw_domain::models::graph::GraphData>| {
        let names = g.nodes.iter().map(|n| n.metadata_id.clone());
        (names.collect::<BTreeSet<_>>(), g.edges.len())
    };
    assert_eq!(
        nodes(h.graph.load_graph().await.unwrap()),
        nodes(without.graph.load_graph().await.unwrap())
    );
}

/// Without a page in the graph nobody can say what is public.
#[actix_rt::test]
async fn an_empty_graph_is_an_error_for_the_page_check() {
    let h = Harness::new(&[], true).await;
    assert!(h.sight().await.unwrap().is_public(&page("Kettle")));
    h.graph.clear_graph().await.unwrap();
    assert_eq!(h.sight().await.err(), Some(SightError::NoPages));
}
