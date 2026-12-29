//! Vaults and requests for the tests of the candidate bundle.

#![allow(dead_code, reason = "each test program uses a part of it")]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use coanalysis::bundle::{make, Made, Request};
use coanalysis::corpus::Snapshot;
use coanalysis::run::synthetic;
use coanalysis::synth::{Size, Spec};
use coanalysis::text::split_units;
use visionclaw_candidate::{Bundle, Kind, PassageRef, Sha256Digest};

const VOCABULARY: &str = r#"
version: 3
namespace: "urn:ngm:class:"
relations:
  is-a: { owl: "rdfs:subClassOf", characteristics: [transitive] }
  uses: { owl: "vc:uses" }
  contrasts-with: { owl: "vc:contrastsWith" }
  disjoint-with: { owl: "owl:disjointWith" }
  same-as: { owl: "skos:exactMatch", emitted: false }
scalars:
  domain: { type: text }
"#;

pub const SN: usize = 1;

/// A request for kinds that have a rule.
pub fn ruled(kinds: impl IntoIterator<Item = Kind>, limit: u32) -> Request {
    Request {
        method: None,
        kinds: kinds.into_iter().collect(),
        limit,
        seed: 1,
        synthetic: true,
        real_corpus: false,
    }
}

/// A request for one kind that a simple method selects.
pub fn request(method: usize, kind: Kind, limit: u32) -> Request {
    Request {
        method: Some(method),
        ..ruled([kind], limit)
    }
}

/// An empty marked vault.
pub fn vault() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("knowledge")).unwrap();
    fs::create_dir_all(root.join("ontology")).unwrap();
    fs::write(root.join("SYNTHETIC"), "").unwrap();
    for (file, text) in [
        ("vocabulary.yaml", VOCABULARY),
        ("collision-allowlist.yaml", "allow: []\n"),
        ("collision-decisions.yaml", "decisions: []\n"),
    ] {
        fs::write(root.join("ontology").join(file), text).unwrap();
    }
    dir
}

pub fn page(root: &Path, path: &str, header: &str, body: &str) {
    let file = root.join("knowledge").join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let public = if header.contains("public:") {
        ""
    } else {
        "public: true\n"
    };
    fs::write(
        file,
        format!("---\ntype: Class\n{public}{header}---\n{body}\n"),
    )
    .unwrap();
}

pub fn synthetic_vault() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    synthetic::write(&Spec::wording_only(Size::Small), dir.path()).unwrap();
    dir
}

pub fn on_threads(threads: usize, root: &Path, request: &Request) -> String {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    pool.install(|| make(root, request).unwrap().bundle.to_json().unwrap())
}

/// The bundle holds no text of the vault, every place it gives is in the file
/// whose digest it has, and it reads back.
pub fn check_references(root: &Path, made: &Made) {
    let bundle = &made.bundle;
    let json = bundle.to_json().unwrap();
    assert_eq!(&Bundle::from_json(&json).unwrap(), bundle);
    assert!(bundle.run().synthetic);
    let names: BTreeSet<&str> = bundle.pages().iter().map(|p| p.page.as_str()).collect();
    for record in Snapshot::load(root).unwrap().corpus.pages {
        for unit in split_units(&record.body) {
            let text = &record.body[unit.range];
            // A line that is only a page's name is no more than the name.
            if !names.contains(text.trim_end_matches('.')) {
                assert!(!json.contains(text), "{text}");
            }
        }
    }
    for candidate in bundle.candidates() {
        let evidence = &candidate.evidence;
        assert!(!evidence.disproof.is_empty());
        assert_eq!(candidate.finding.comparison, None);
        for passage in evidence
            .passages_for
            .iter()
            .chain(&evidence.passages_against)
        {
            let PassageRef::Page { page, excerpt } = passage else {
                panic!("no address is made");
            };
            let file = fs::read(root.join(format!("knowledge/{page}.md"))).unwrap();
            assert!(excerpt.read(&file).is_some(), "{page}");
            let digest = bundle.pages().iter().find(|p| p.page == *page).unwrap();
            assert_eq!(digest.digest, Sha256Digest::of(&file));
        }
    }
}

/// What the passages of a candidate say.
pub fn read(root: &Path, passages: &[PassageRef]) -> Vec<String> {
    let text = |passage: &PassageRef| {
        let PassageRef::Page { page, excerpt } = passage else {
            panic!("no address is made");
        };
        let file = fs::read(root.join(format!("knowledge/{page}.md"))).unwrap();
        format!("{page}: {}", excerpt.read(&file).unwrap())
    };
    passages.iter().map(text).collect()
}

/// A synthetic vault with `plants` cases of each kind, and what was planted, as
/// the names of the pages.
pub fn planted(
    spec: Spec,
    plants: usize,
) -> (
    tempfile::TempDir,
    Vec<(coanalysis::synth::PlantKind, Vec<String>)>,
) {
    let dir = tempfile::tempdir().unwrap();
    let truth =
        coanalysis::synth::write(&spec.with_plants(plants), dir.path(), &Default::default())
            .unwrap();
    fs::write(dir.path().join("SYNTHETIC"), "").unwrap();
    let cases = truth.plants.iter().map(|plant| {
        let names = plant.pages.iter().map(|&p| truth.pages[p].title.clone());
        (plant.kind, names.collect())
    });
    let cases = cases.collect();
    (dir, cases)
}

/// The same vault gives the same bundle on one thread and on several.
pub fn check_threads(root: &Path, request: &Request) {
    let one = on_threads(1, root, request);
    assert_eq!(one, on_threads(5, root, request));
    let again = make(root, request).unwrap();
    assert_eq!(one, again.bundle.to_json().unwrap());
}
