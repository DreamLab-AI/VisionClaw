//! GitHub may cut a listing short, and the fallback listing may skip a folder.
//! A page such a listing leaves out is not known to be gone, so it stays in the
//! graph, in the ontology and in the sync's record. A page that is listed and no
//! longer public is withdrawn as always.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use visionclaw_candidate::{
    Bundle, BundleCandidate, CandidateId, Evidence, Finding, MethodRef, PageName, PublicKey,
    Question, Relation, RunHeader, Sha256Digest, SimplestMethod, Token,
};
use visionclaw_domain::models::edge::{Edge, EdgeProvenance};
use visionclaw_domain::models::node::Node;
use visionclaw_domain::ports::ontology_repository::{AxiomType, OntologyRepository, OwlAxiom};
use visionclaw_server::adapters::sqlite_candidate_repository::CANDIDATES_DB;
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{
    OxigraphGraphRepository, OxigraphOntologyRepository, SqliteCandidateRepository,
};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::candidate_sight::CandidateSight;
use visionclaw_server::services::corpus_source::{CorpusPage, CorpusSource, SourceDescriptor};
use visionclaw_server::services::github_sync_service::{GitHubSyncService, SyncStatistics};
use visionclaw_server::services::withheld_pages::Reach;

const PRIVATE: &str = "---\npublic: false\n---\n\nHeld back.\n";
const CLASS: &str =
    "---\ntype: Class\npublic: true\nowl-class: \"urn:t:Beta\"\ntitle: Beta\n---\n\nA class.\n";

fn public(body: &str) -> String {
    format!("---\npublic: true\n---\n\n{body}\n")
}

/// A repository in memory whose listing leaves out the pages in `left_out`.
#[derive(Default)]
struct FakeGitHub {
    bases: Vec<String>,
    pages: Mutex<BTreeMap<String, String>>,
    left_out: Mutex<BTreeSet<String>>,
    incomplete: AtomicU64,
    /// Pages that cannot be read now.
    unreadable: Mutex<BTreeSet<String>>,
    /// Files it does not list because they are no pages; `None` if it cannot say.
    no_pages: Mutex<Option<Vec<String>>>,
    /// The corpus vocabulary, as YAML; none by default.
    vocabulary: Mutex<Option<String>>,
}

#[async_trait::async_trait]
impl CorpusSource for FakeGitHub {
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
        Ok(pages
            .iter()
            .filter(|(path, _)| !left_out.contains(*path))
            .map(|(path, text)| CorpusPage {
                change_marker: format!("marker of {text}"),
                ..self.page_at(path).unwrap()
            })
            .collect())
    }
    async fn files_left_out(&self) -> Result<Vec<String>, String> {
        let no_pages = self.no_pages.lock().unwrap().clone();
        no_pages.ok_or_else(|| "not known".into())
    }
    async fn vocabulary(&self) -> Result<Option<vault_core::Vocabulary>, String> {
        let yaml = self.vocabulary.lock().unwrap();
        let read = |y: &String| vault_core::Vocabulary::from_yaml_str(y);
        yaml.as_ref()
            .map(read)
            .transpose()
            .map_err(|e| e.to_string())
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

struct Harness {
    _dir: tempfile::TempDir,
    source: Arc<FakeGitHub>,
    service: GitHubSyncService,
    graph: Arc<OxigraphGraphRepository>,
    onto: Arc<OxigraphOntologyRepository>,
    settings: Arc<SqliteSettingsRepository>,
    candidates: Arc<SqliteCandidateRepository>,
}

/// A co-analysis question between the page `Stays` and this one.
fn question(name: &str) -> Question {
    let page = |name| PageName::new(name).unwrap();
    Question::missing_link(page("Stays"), page(name), Relation::Unstated).unwrap()
}

impl Harness {
    /// Synced once, completely.
    async fn synced(pages: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
        let onto = Arc::new(onto.unwrap());
        let graph = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
        let settings = SqliteSettingsRepository::open(&dir.path().join("settings.sqlite3")).await;
        let settings = Arc::new(settings.unwrap());
        let source = Arc::new(FakeGitHub {
            bases: vec!["knowledge".into(), "working".into()],
            ..Default::default()
        });
        let candidates = SqliteCandidateRepository::open(&dir.path().join(CANDIDATES_DB)).await;
        let candidates = Arc::new(candidates.unwrap());
        let service = GitHubSyncService::new(
            source.clone(),
            graph.clone() as Arc<dyn KnowledgeGraphRepository>,
            onto.clone(),
            settings.clone(),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        )
        .with_candidates(Some(candidates.clone()));
        let h = Self {
            _dir: dir,
            source,
            service,
            graph,
            onto,
            settings,
            candidates,
        };
        h.write("knowledge/Stays.md", &public("Stays."));
        h.write("working/Stays Too.md", &public("Stays too."));
        for (path, text) in pages {
            h.write(path, text);
        }
        h.complete_sync().await;
        h
    }

    fn write(&self, path: &str, text: &str) {
        let mut pages = self.source.pages.lock().unwrap();
        pages.insert(path.into(), text.into());
    }

    fn delete(&self, path: &str) {
        self.source.pages.lock().unwrap().remove(path);
    }

    async fn complete_sync(&self) {
        self.source.left_out.lock().unwrap().clear();
        let stats = self.service.sync_graphs().await.unwrap();
        assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    }

    async fn sync_without(&self, left_out: &[&str], full: bool) -> SyncStatistics {
        *self.source.left_out.lock().unwrap() = left_out.iter().map(|p| p.to_string()).collect();
        self.service.sync_graphs_with(full).await.unwrap()
    }

    /// Load a question about each of these pages.
    async fn ask_about(&self, names: &[&str]) {
        let of = names.iter().map(|name| BundleCandidate {
            question: question(name),
            evidence: Evidence::default(),
            finding: Finding {
                score: 0.5,
                simplest: SimplestMethod::NotChecked,
                comparison: None,
                novelty: None,
            },
        });
        let named = names.iter().chain(&["Stays"]);
        let digests = named.map(|name| (PageName::new(*name).unwrap(), Sha256Digest::of(b"page")));
        let token = |text: &str| Token::new(text).unwrap();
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
        let bundle = Bundle::new(run, of.collect(), &digests.collect()).unwrap();
        let graph = self.graph.load_graph().await.unwrap();
        let sight = CandidateSight::of(&graph, &[]).unwrap();
        self.candidates.load(&bundle, &sight).await.unwrap();
    }

    async fn has_question(&self, name: &str) -> bool {
        let id = visionclaw_domain::uri::candidate(question(name).canonical_bytes());
        let caller = PublicKey::new("a".repeat(64)).unwrap();
        let id = CandidateId::new(id).unwrap();
        let read = self.candidates.blind(&id, &caller).await;
        read.unwrap().is_some()
    }

    async fn node(&self, label: &str) -> Option<Node> {
        let graph = self.graph.load_graph().await.unwrap();
        graph.nodes.iter().find(|n| n.label == label).cloned()
    }

    async fn is_linked(&self, from: &str, to: &str) -> bool {
        let (Some(from), Some(to)) = (self.node(from).await, self.node(to).await) else {
            return false;
        };
        let graph = self.graph.load_graph().await.unwrap();
        let mut edges = graph.edges.iter();
        edges.any(|e| e.source == from.id && e.target == to.id)
    }

    /// Beta is the only class of these corpora.
    async fn has_class(&self) -> bool {
        let classes = self.onto.list_owl_classes().await.unwrap();
        !classes.is_empty()
    }

    async fn marker(&self, path: &str) -> Option<String> {
        self.settings
            .get_file_sha1s()
            .await
            .unwrap()
            .get(path)
            .cloned()
    }
}

#[actix_rt::test]
async fn a_page_that_is_merely_not_listed_stays() {
    let linker = public("See [[Alpha]].");
    let h = Harness::synced(&[
        ("knowledge/Alpha.md", &public("Alpha.")),
        ("knowledge/Beta.md", CLASS),
        ("knowledge/Linker.md", &linker),
        ("knowledge/Hidden.md", &public("Public at first.")),
    ])
    .await;
    assert!(h.is_linked("Linker", "Alpha").await, "the link");
    assert!(h.has_class().await, "the class");
    let marker = h.marker("knowledge/Alpha.md").await;
    h.ask_about(&["Alpha", "Beta", "Hidden", "Stays Too"]).await;

    // Alpha and Beta are left out; Hidden is listed and private now.
    h.write("knowledge/Hidden.md", PRIVATE);
    h.write("knowledge/New.md", &public("Also [[Alpha]]."));
    let left_out = ["knowledge/Alpha.md", "knowledge/Beta.md"];
    let stats = h.sync_without(&left_out, false).await;
    assert!(h.node("Alpha").await.is_some(), "the page");
    assert!(h.node("Beta").await.is_some() && h.has_class().await);
    assert!(h.is_linked("Linker", "Alpha").await);
    assert!(h.is_linked("New", "Alpha").await, "a new link to it");
    assert_eq!(h.marker("knowledge/Alpha.md").await, marker, "its record");
    assert!(h.node("Hidden").await.is_none(), "listed and withdrawn");
    assert!(h.has_question("Alpha").await && h.has_question("Beta").await);
    assert!(!h.has_question("Hidden").await);
    let said: Vec<_> = stats
        .errors
        .iter()
        .filter(|e| e.contains("incomplete listing: 2 known page(s)"))
        .collect();
    assert_eq!(said.len(), 1, "{:?}", stats.errors);
    assert!(!said[0].contains("Alpha"), "a number only");

    // A complete listing without the page says that it is gone.
    h.delete("knowledge/Alpha.md");
    h.delete("knowledge/Beta.md");
    h.complete_sync().await;
    assert!(h.node("Alpha").await.is_none() && h.node("Beta").await.is_none());
    assert!(!h.has_class().await);
    assert_eq!(h.marker("knowledge/Alpha.md").await, None);
    assert!(!h.has_question("Alpha").await && !h.has_question("Beta").await);
    assert!(h.has_question("Stays Too").await);
}

#[actix_rt::test]
async fn a_full_sync_over_an_incomplete_listing_clears_nothing() {
    let h = Harness::synced(&[
        ("knowledge/Alpha.md", &public("Alpha.")),
        ("knowledge/Beta.md", CLASS),
        ("knowledge/Hidden.md", &public("Public at first.")),
    ])
    .await;
    h.write("knowledge/Hidden.md", PRIVATE);
    let left_out = ["knowledge/Alpha.md", "knowledge/Beta.md"];
    h.sync_without(&left_out, true).await;
    assert!(h.node("Alpha").await.is_some() && h.node("Beta").await.is_some());
    assert!(h.has_class().await);
    assert!(h.node("Stays").await.is_some());
    assert!(h.node("Hidden").await.is_none());
}

/// `knowledge/X.md` and `working/X.md` share a node, which shows the knowledge page.
#[actix_rt::test]
async fn an_unlisted_page_keeps_the_node_it_shares() {
    let knowledge = public("From knowledge. #fromknowledge");
    let h = Harness::synced(&[
        ("knowledge/X.md", &knowledge),
        ("working/X.md", &public("From working. #fromworking")),
    ])
    .await;
    let tag = |n: Option<Node>| n.and_then(|n| n.metadata.get("tags").cloned());
    assert_eq!(tag(h.node("X").await).as_deref(), Some("fromknowledge"));

    // The working page changes, then is held back: the knowledge page stays.
    h.write("working/X.md", &public("Changed. #fromworking"));
    h.sync_without(&["knowledge/X.md"], false).await;
    assert_eq!(tag(h.node("X").await).as_deref(), Some("fromknowledge"));
    h.write("working/X.md", PRIVATE);
    h.sync_without(&["knowledge/X.md"], false).await;
    assert_eq!(tag(h.node("X").await).as_deref(), Some("fromknowledge"));
}

/// When nobody can say whose text the node shows, the refused page wins: it goes.
#[actix_rt::test]
async fn a_refused_page_goes_even_if_its_unlisted_twin_cannot_be_read() {
    let h = Harness::synced(&[
        ("knowledge/X.md", &public("From knowledge.")),
        ("working/X.md", &public("From working.")),
    ])
    .await;
    h.write("knowledge/X.md", PRIVATE);
    let unreadable = || h.source.unreadable.lock().unwrap();
    unreadable().insert("working/X.md".into());
    h.sync_without(&["working/X.md"], false).await;
    assert!(h.node("X").await.is_none());

    unreadable().clear();
    h.complete_sync().await;
    assert!(h.node("X").await.is_some(), "listed again, so read again");
}

/// The rule counts as applied after the sync, so it is applied to pages the
/// listing left out as well.
#[actix_rt::test]
async fn a_changed_rule_reaches_the_pages_that_are_not_listed() {
    let h = Harness::synced(&[
        ("knowledge/Alpha.md", &public("Alpha.")),
        ("knowledge/Held.md", &public("Public at first.")),
    ])
    .await;
    h.settings
        .set_sync_config("corpus_publication_rule", "an older rule")
        .await
        .unwrap();
    h.write("knowledge/Held.md", PRIVATE);
    h.sync_without(&["knowledge/Alpha.md", "knowledge/Held.md"], false)
        .await;
    assert!(h.node("Alpha").await.is_some());
    assert!(h.node("Held").await.is_none());
}

/// A full sync empties the store first. If it was stopped, the page the next listing leaves out is
/// not in the store any more, although its marker says that nothing changed.
#[actix_rt::test]
async fn an_unlisted_page_comes_back_after_a_full_sync_that_was_stopped() {
    const LEFT_OUT: &str = "working/Stays Too.md";
    let h = Harness::synced(&[]).await;
    h.settings
        .set_sync_config("corpus_full_sync_unfinished", "1")
        .await
        .unwrap();
    h.graph.clear_graph().await.unwrap();

    h.sync_without(&[LEFT_OUT], false).await;
    h.complete_sync().await;
    assert!(h.node("Stays").await.is_some());
    assert!(h.node("Stays Too").await.is_some());
}

/// `Ns/Page.md` and `Ns___Page.md` are one page. The stored one keeps the node while nothing says
/// that it is gone, and a file that comes to light meanwhile waits.
#[actix_rt::test]
async fn an_unlisted_file_keeps_its_node_from_another_one_of_the_same_name() {
    let stored = "knowledge/Ns___Page.md";
    let h = Harness::synced(&[(stored, &public("The old file. #oldfile"))]).await;
    let tag = |n: Option<Node>| n.and_then(|n| n.metadata.get("tags").cloned());
    let marker = h.marker(stored).await;

    h.write("knowledge/Ns/Page.md", &public("The new file. #newfile"));
    for full in [false, true] {
        h.sync_without(&[stored], full).await;
        assert_eq!(tag(h.node("Page").await).as_deref(), Some("oldfile"));
        assert_eq!(h.marker(stored).await, marker);
        assert_eq!(h.marker("knowledge/Ns/Page.md").await, None);
    }
    h.complete_sync().await;
    assert_eq!(tag(h.node("Page").await).as_deref(), Some("oldfile"));

    h.delete(stored);
    h.complete_sync().await;
    assert_eq!(tag(h.node("Page").await).as_deref(), Some("newfile"));
}

/// The names of the pages that are not published are all known only after a complete listing. Until
/// then the record holds what there is, and once complete a short listing takes nothing off it.
#[actix_rt::test]
async fn the_record_of_unpublished_pages_is_complete_after_a_complete_listing() {
    let h = Harness::synced(&[
        ("knowledge/Alpha.md", PRIVATE),
        ("working/Beta.md", PRIVATE),
    ])
    .await;
    let on_record = || async {
        let mut paths: Vec<String> = h
            .settings
            .withheld_pages()
            .await
            .unwrap()
            .into_iter()
            .filter(|row| !row.gone && !row.unread)
            .map(|row| row.page.path)
            .collect();
        paths.sort();
        (paths, h.settings.withheld_reach().await.unwrap())
    };
    let both = ["knowledge/Alpha.md", "working/Beta.md"].map(String::from);
    // The source does not say which files are no pages.
    assert_eq!(on_record().await, (both.to_vec(), Some(Reach::Listed)));

    let journal = "working/journals/2026-12-24.md".to_string();
    *h.source.no_pages.lock().unwrap() = Some(vec![journal.clone()]);
    let all = [both.as_slice(), &[journal]].concat();
    h.sync_without(&["working/Beta.md"], false).await;
    assert_eq!(on_record().await, (all.clone(), Some(Reach::Listed)));
    let stats = h.sync_without(&[], false).await;
    assert_eq!(on_record().await, (all.clone(), Some(Reach::All)));
    assert_eq!(stats.kg_files_processed, 0, "nothing is read again for it");

    h.sync_without(&["working/Beta.md"], false).await;
    assert_eq!(on_record().await, (all, Some(Reach::All)));
    h.delete("working/Beta.md");
    *h.source.no_pages.lock().unwrap() = Some(Vec::new());
    h.complete_sync().await;
    assert_eq!(on_record().await, (vec![both[0].clone()], Some(Reach::All)));
}

/// Two files of one node can both be stored: held back both, and public during a short listing,
/// which takes nothing away. The one that gives way later leaves the graph, and its names with it;
/// if it cannot be read then, the record says so.
#[actix_rt::test]
async fn a_file_that_gives_way_and_cannot_be_read_is_on_record_as_unread() {
    let (holder, other) = ("knowledge/Ns/Page.md", "knowledge/Ns___Page.md");
    let h = Harness::synced(&[(holder, PRIVATE), (other, PRIVATE)]).await;
    h.write(holder, &public("One."));
    h.write(other, &public("Two."));
    h.sync_without(&["knowledge/Stays.md"], false).await;
    assert!(h.marker(holder).await.is_some() && h.marker(other).await.is_some());
    let record = h.settings.withheld_pages().await.unwrap();
    assert!(record.is_empty(), "both are public: {record:?}");

    h.source.unreadable.lock().unwrap().insert(other.into());
    let stats = h.sync_without(&[], false).await;
    let record = h.settings.withheld_pages().await.unwrap();
    let unread: Vec<_> = record.iter().map(|r| (&*r.page.path, r.unread)).collect();
    assert_eq!(unread, [(other, true)]);
    assert_eq!(stats.unread_pages, 1);

    h.source.unreadable.lock().unwrap().clear();
    let stats = h.sync_without(&[], false).await;
    assert_eq!(stats.unread_pages, 0);
}

/// What reaches the log at info level and above.
struct Heard(Mutex<Vec<String>>);

impl log::Log for Heard {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            self.0.lock().unwrap().push(record.args().to_string());
        }
    }
    fn flush(&self) {}
}

/// ADR-2040: a page that cannot be read may be a private one, so its name is in the answer of
/// the sync and at debug level, and nowhere else in the log.
#[actix_rt::test]
async fn the_log_names_no_page_that_cannot_be_read() {
    static HEARD: Heard = Heard(Mutex::new(Vec::new()));
    log::set_logger(&HEARD).unwrap();
    log::set_max_level(log::LevelFilter::Info);

    let unreadable = |h: &Harness, path: &str| {
        h.source.unreadable.lock().unwrap().insert(path.into());
    };
    // Only what is said while a page cannot be read.
    let forget = || HEARD.0.lock().unwrap().clear();

    // Two files of one node.
    let (holder, other) = (
        "knowledge/Quiet/Marigold.md",
        "knowledge/Quiet___Marigold.md",
    );
    let shared = Harness::synced(&[(holder, PRIVATE), (other, PRIVATE)]).await;
    shared.write(holder, &public("One."));
    shared.write(other, &public("Two."));
    shared.sync_without(&["knowledge/Stays.md"], false).await;
    // An unlisted knowledge page whose working twin changed.
    let (ours, twin) = ("knowledge/Marigold Two.md", "working/Marigold Two.md");
    let paired = Harness::synced(&[(ours, &public("Ours.")), (twin, &public("Twin."))]).await;
    paired.write(twin, &public("Twin, again."));

    forget();
    unreadable(&shared, holder);
    unreadable(&shared, other);
    let stats = shared.sync_without(&[], false).await;
    assert!(stats.unread_pages > 0, "{stats:?}");
    unreadable(&paired, ours);
    paired.sync_without(&[ours], false).await;

    // A link that fits two pages, and a relation the schema does not know.
    let linking = Harness::synced(&[]).await;
    *linking.source.vocabulary.lock().unwrap() = Some(
        "version: 3\nnamespace: \"urn:ngm:class:\"\nrelations:\n  blooms-on: { owl: \"vc:bloomsOn\" }\n"
            .into(),
    );
    linking.write("knowledge/A/Fern.md", &public("One."));
    linking.write("knowledge/B/Fern.md", &public("Two."));
    linking.write("knowledge/Marigold Three.md", &public("See [[Fern]]."));
    linking.write(
        "knowledge/Marigold Four.md",
        "---\ntype: Class\npublic: true\nresource: urn:ngm:class:four\ntitle: Four\nblooms-on: ['[[Fern]]']\n---\n\nA class.\n",
    );
    linking.complete_sync().await;

    let heard = HEARD.0.lock().unwrap();
    let named: Vec<&String> = heard.iter().filter(|l| l.contains("Marigold")).collect();
    assert!(named.is_empty(), "{named:?}");
    assert!(heard.iter().any(|l| l.contains("could not be")));
    assert!(heard.iter().any(|l| l.contains("ambiguous basename")));
    assert!(heard.iter().any(|l| l.contains("quarantined")));
}

fn class(name: &str, public: bool, body: &str) -> String {
    let iri = format!("urn:ngm:class:{}", name.to_lowercase());
    format!(
        "---\ntype: Class\npublic: {public}\nowl-class: \"{iri}\"\ntitle: {name}\n---\n\n{body}\n"
    )
}

fn subclass(sub: &str, of: &str) -> OwlAxiom {
    let iri = |name: &str| format!("urn:ngm:class:{}", name.to_lowercase());
    OwlAxiom {
        id: None,
        axiom_type: AxiomType::SubClassOf,
        subject: iri(sub),
        object: iri(of),
        annotations: Default::default(),
    }
}

/// The inferred links by the names at their ends, then every other link and every page as stored.
async fn stored(
    h: &Harness,
) -> (
    BTreeSet<(String, String)>,
    BTreeSet<String>,
    BTreeSet<String>,
) {
    let graph = h.graph.load_graph().await.unwrap();
    let name = |id: u32| {
        let node = graph.nodes.iter().find(|n| n.id == id);
        node.map_or(format!("?{id}"), |n| n.label.clone())
    };
    let (inferred, others): (Vec<_>, Vec<_>) = graph
        .edges
        .iter()
        .partition(|e| e.provenance == Some(EdgeProvenance::Inferred));
    (
        inferred
            .iter()
            .map(|e| (name(e.source), name(e.target)))
            .collect(),
        others
            .iter()
            .map(|e| {
                let kind = (&e.edge_type, &e.provenance, e.weight);
                format!("{} {} {} {kind:?}", e.id, name(e.source), name(e.target))
            })
            .collect(),
        graph
            .nodes
            .iter()
            .map(|n| format!("{} {}", n.id, n.label))
            .collect(),
    )
}

/// Aa is a Bb both openly and through the hidden Hh. Reduced over everything, the open
/// link would go as redundant, and nobody without sight of Hh would see that Aa is a Bb.
#[actix_rt::test]
async fn a_hidden_class_costs_no_public_link_and_only_inferred_links_are_removed() {
    let h = Harness::synced(&[
        ("knowledge/Aa.md", &class("Aa", true, "See [[Cc]].")),
        ("knowledge/Bb.md", &class("Bb", true, "B.")),
        ("knowledge/Cc.md", &class("Cc", true, "C.")),
        ("knowledge/Hh.md", &class("Hh", false, "H.")),
    ])
    .await;
    for (sub, of) in [("Aa", "Hh"), ("Hh", "Bb"), ("Aa", "Bb"), ("Hh", "Cc")] {
        h.onto.add_axiom(&subclass(sub, of)).await.unwrap();
    }
    // A link somebody drew, stored without provenance.
    let (from, to) = (h.node("Bb").await.unwrap(), h.node("Stays").await.unwrap());
    let mut drawn = Edge::new(from.id, to.id, 0.5);
    drawn.edge_type = Some("drawn_by_hand".into());
    h.graph.batch_add_edges(vec![drawn]).await.unwrap();
    let before = stored(&h).await;

    let link = |from: &str, to: &str| (from.to_string(), to.to_string());
    h.complete_sync().await;
    let first = stored(&h).await;
    assert!(first.0.contains(&link("Aa", "Bb")), "{:?}", first.0);
    assert!(!first.0.contains(&link("Aa", "Cc")), "{:?}", first.0);
    assert_eq!(first.1, before.1);
    h.complete_sync().await;
    assert_eq!(stored(&h).await, first, "the same again");

    // Aa is no longer a Bb openly, and Hh no longer a Cc.
    for axiom in h.onto.get_axioms().await.unwrap() {
        let open = axiom.subject.ends_with(":aa") && axiom.object.ends_with(":bb");
        if open || axiom.object.ends_with(":cc") {
            h.onto.remove_axiom(axiom.id.unwrap()).await.unwrap();
        }
    }
    h.sync_without(&["knowledge/Stays.md"], false).await;
    assert_eq!(stored(&h).await, first, "a partial listing removes nothing");
    h.complete_sync().await;
    let last = stored(&h).await;
    assert!(!last.0.contains(&link("Aa", "Bb")), "{:?}", last.0);
    assert!(!last.0.contains(&link("Hh", "Cc")), "{:?}", last.0);
    assert!(last.0.contains(&link("Aa", "Hh")), "{:?}", last.0);
    assert_eq!((last.1, last.2), (first.1, first.2));
}
