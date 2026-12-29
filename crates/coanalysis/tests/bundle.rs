//! The candidate bundle over invented and synthetic vaults (`WIRING-PLAN.md`
//! tests T5 and T6).
//!
//! `tests/fixtures/candidate-bundle.json`, at the root of the repository, is
//! made by these two commands, run in `crates/coanalysis`:
//!
//! ```sh
//! cargo run --release --bin coanalysis -- synthetic-vault \
//!     --row wording-only --size small --out /tmp/bundle-vault
//! cargo run --release --bin coanalysis -- bundle --snapshot /tmp/bundle-vault \
//!     --synthetic --method KW --kind open-chain --k 8 --seed 1 \
//!     --out ../../tests/fixtures/candidate-bundle.json
//! ```
//!
//! Its `sourceDigest` names the code that made it, so it changes with every
//! change to this crate or `vault-core`; the rest must not.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use coanalysis::bundle::{make, MakeError, Request};
use coanalysis::corpus::Snapshot;
use coanalysis::run::synthetic;
use coanalysis::synth::{Size, Spec};
use coanalysis::text::split_units;
use serde_json::Value;
use visionclaw_candidate::{
    Bundle, BundleError, CounterCode, Kind, Novelty, PassageRef, Sha256Digest, UnreadableClass,
};
use visionclaw_domain::vault::page_name_from_repo_path;

const VOCABULARY: &str = r#"
version: 3
namespace: "urn:ngm:class:"
relations:
  is-a: { owl: "rdfs:subClassOf" }
  uses: { owl: "vc:uses" }
scalars:
  domain: { type: text }
"#;

const SN: usize = 1;

fn request(method: usize, kind: Kind, limit: u32) -> Request {
    Request {
        method,
        kind,
        limit,
        seed: 1,
        synthetic: true,
        real_corpus: false,
    }
}

/// An empty marked vault.
fn vault() -> tempfile::TempDir {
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

fn page(root: &Path, path: &str, header: &str, body: &str) {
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

fn pages_of(bundle: &Bundle) -> BTreeSet<&str> {
    bundle.pages().iter().map(|p| p.page.as_str()).collect()
}

#[derive(serde::Deserialize)]
struct Names {
    base: String,
    files: Vec<NameCase>,
}

#[derive(serde::Deserialize)]
struct NameCase {
    path: String,
    name: Option<String>,
    named: bool,
}

/// T5.
#[test]
fn a_page_has_the_name_the_server_gives_it() {
    let names: Names = serde_json::from_str(include_str!("fixtures/page-names.json")).unwrap();
    let bases = [names.base.clone()];
    let dir = vault();
    page(dir.path(), "Hub.md", "", "An invented hub.");
    for case in &names.files {
        let repository = format!("{}/{}", names.base, case.path);
        assert_eq!(
            page_name_from_repo_path(&repository, &bases),
            case.name,
            "{repository}"
        );
        page(
            dir.path(),
            &case.path,
            "uses: ['[[Hub]]']\n",
            "Invented words only.",
        );
    }
    // Every pair shares the hub, so every page that may be named is in a pair.
    let made = make(dir.path(), &request(SN, Kind::MissingLink, 10_000)).unwrap();
    let expected: BTreeSet<&str> = names
        .files
        .iter()
        .filter(|case| case.named)
        .map(|case| case.name.as_deref().unwrap())
        .chain(["Hub"])
        .collect();
    assert_eq!(pages_of(&made.bundle), expected);
}

const NAMING: &str = "The sentinel sentence says that a Glimmer Lamp is beside it.";

/// Invented pages: `Amber Kettle` and `Violet Spoon` share two neighbours and
/// name pages in words; some pairs are linked, one page is private.
fn invented() -> tempfile::TempDir {
    let dir = vault();
    let root = dir.path();
    let source = "sources: [{id: s, resource: 'https://example.org/one'}]\n";
    page(root, "Shared Bowl.md", "domain: a\n", "An invented bowl.");
    page(root, "Secret Jar.md", "public: false\n", "A private jar.");
    page(
        root,
        "Amber Kettle.md",
        &format!("domain: a\nis-a: ['[[Shared Bowl]]']\n{source}"),
        &format!("Intro words here.\n\n{NAMING} Its Shared Bowl holds water."),
    );
    page(
        root,
        "Violet Spoon.md",
        &format!("domain: b\nuses: ['[[Shared Bowl]]', '[[Secret Jar]]']\n{source}"),
        "Sentinel: every Shared Bowl wants a spoon.",
    );
    page(
        root,
        "Glimmer Lamp.md",
        "domain: b\nuses: ['[[Amber Kettle]]']\n",
        "Sentinel: it glows.",
    );
    page(
        root,
        "Copper Ladle.md",
        "domain: b\nuses: ['[[Shared Bowl]]']\n",
        "Sentinel: see [[Violet Spoon]] for more.",
    );
    dir
}

#[test]
fn candidates_are_unlinked_public_pairs_with_references_and_no_text() {
    let dir = invented();
    for kind in [Kind::MissingLink, Kind::OpenChain] {
        let made = make(dir.path(), &request(SN, kind, 100)).unwrap();
        let bundle = &made.bundle;
        assert!(bundle.run().synthetic);
        assert_eq!(made.ranks.len(), bundle.candidates().len());
        assert!(!bundle.candidates().is_empty());
        let json = bundle.to_json().unwrap();
        assert!(!json.contains("Secret Jar"));
        assert!(!json.to_lowercase().contains("sentinel"));
        for record in Snapshot::load(dir.path()).unwrap().corpus.pages {
            for unit in split_units(&record.body) {
                assert!(!json.contains(&record.body[unit.range]));
            }
        }
        for candidate in bundle.candidates() {
            let question = &candidate.question;
            assert_eq!(question.kind(), kind);
            let pages = question.pages();
            let ends = [pages[0].as_str(), pages[pages.len() - 1].as_str()];
            // Linked by a relation or by a body wikilink: never asked.
            for linked in [
                ["Amber Kettle", "Shared Bowl"],
                ["Amber Kettle", "Glimmer Lamp"],
                ["Copper Ladle", "Violet Spoon"],
            ] {
                assert_ne!(ends, linked);
            }
            for passage in &candidate.evidence.passages_for {
                let PassageRef::Page { page, excerpt } = passage else {
                    panic!("no address is made");
                };
                let file = fs::read(dir.path().join(format!("knowledge/{page}.md"))).unwrap();
                assert!(excerpt.read(&file).is_some(), "{page}");
                let digest = bundle.pages().iter().find(|p| p.page == *page).unwrap();
                assert_eq!(digest.digest, Sha256Digest::of(&file));
            }
        }
    }

    let chains = make(dir.path(), &request(SN, Kind::OpenChain, 100)).unwrap();
    let chain = chains
        .bundle
        .candidates()
        .iter()
        .find(|c| {
            let pages = c.question.pages();
            pages[0].as_str() == "Amber Kettle" && pages[2].as_str() == "Violet Spoon"
        })
        .expect("two domains, one shared neighbour");
    assert_eq!(chain.question.pages()[1].as_str(), "Shared Bowl");
    assert_eq!(chain.evidence.paths.len(), 1);
    assert_eq!(chain.evidence.passages_for.len(), 2);
    let codes: Vec<_> = chain.evidence.counter.iter().map(|n| n.code).collect();
    assert_eq!(codes, [CounterCode::OneSource]);
    assert_eq!(chain.finding.comparison, None);
    assert_ne!(chain.finding.novelty, Some(Novelty::D2));
}

/// Both pages are a kind of one thing and one of them of the other: the link
/// follows from recorded links, and the finding says so.
#[test]
fn a_link_that_follows_by_logic_is_marked() {
    let dir = vault();
    page(dir.path(), "Vell.md", "", "Invented.");
    page(dir.path(), "Quux.md", "is-a: ['[[Vell]]']\n", "Invented.");
    page(dir.path(), "Zorb.md", "is-a: ['[[Quux]]']\n", "Invented.");
    let made = make(dir.path(), &request(SN, Kind::MissingLink, 10)).unwrap();
    let [candidate] = made.bundle.candidates() else {
        panic!("one unlinked pair");
    };
    assert_eq!(candidate.finding.novelty, Some(Novelty::D2));
}

fn synthetic_vault() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    synthetic::write(&Spec::wording_only(Size::Small), dir.path()).unwrap();
    dir
}

fn on_threads(threads: usize, root: &Path, request: &Request) -> String {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    pool.install(|| make(root, request).unwrap().bundle.to_json().unwrap())
}

/// The fixture's content without the digest of the code that made it.
fn without_source(json: &str) -> Value {
    let mut content = serde_json::from_str::<Value>(json).unwrap()["content"].take();
    content["run"]["sourceDigest"].take();
    content
}

/// T6, first half; and the committed fixture is what its command makes.
#[test]
fn the_same_inputs_and_seed_give_the_same_bytes() {
    let dir = synthetic_vault();
    let asked = request(3, Kind::OpenChain, 8);
    let one = on_threads(1, dir.path(), &asked);
    assert_eq!(one, on_threads(5, dir.path(), &asked));

    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/candidate-bundle.json");
    let fixture = fs::read_to_string(fixture).unwrap();
    assert!(Bundle::from_json(&fixture).unwrap().run().synthetic);
    assert_eq!(without_source(&fixture), without_source(&one));

    // Every pair of the invented vault shares one neighbour, so there the seed
    // chooses.
    let dir = invented();
    let first = |seed| {
        let asked = Request {
            seed,
            ..request(SN, Kind::MissingLink, 1)
        };
        let made = make(dir.path(), &asked).unwrap();
        made.bundle.candidates()[0].question.clone()
    };
    assert_eq!(first(1), first(1));
    assert!((2..30).any(|seed| first(seed) != first(1)));
}

/// A file with this content and its right digest.
fn sealed(content: &str) -> String {
    format!(
        "{{\"digest\":\"{}\",\"content\":{content}}}",
        Sha256Digest::of(content.as_bytes())
    )
}

/// Put `text` in the place of the `at`th string of `value`, counting down.
fn replace_string(value: &mut Value, at: &mut usize, text: &str) -> bool {
    match value {
        Value::String(s) if *at == 0 => {
            *s = text.to_owned();
            true
        }
        Value::String(_) => {
            *at -= 1;
            false
        }
        Value::Array(list) => list.iter_mut().any(|v| replace_string(v, at, text)),
        Value::Object(map) => map.values_mut().any(|v| replace_string(v, at, text)),
        _ => false,
    }
}

/// T6, second half.
#[test]
fn a_changed_bundle_is_refused() {
    let dir = invented();
    let made = make(dir.path(), &request(SN, Kind::OpenChain, 100)).unwrap();
    let json = made.bundle.to_json().unwrap();
    assert!(Bundle::from_json(&json).is_ok());

    let changed = json.replacen("Amber", "Ambar", 1);
    assert!(matches!(
        Bundle::from_json(&changed),
        Err(BundleError::WrongDigest)
    ));

    let content = serde_json::from_str::<Value>(&json).unwrap()["content"].take();
    let unknown = content.to_string().replace("open-chain", "same-shape");
    // Refused, and told by its place alone: an error never repeats words of the file.
    let error = Bundle::from_json(&sealed(&unknown)).unwrap_err();
    assert!(
        matches!(&error, BundleError::Json(at) if at.class == UnreadableClass::Data),
        "{error}"
    );
    assert!(!format!("{error} {error:?}").contains("same-shape"));

    let sentence = "Some words of a page, as free text.";
    let mut strings = 0;
    loop {
        let mut altered = content.clone();
        let mut at = strings;
        if !replace_string(&mut altered, &mut at, sentence) {
            break;
        }
        let file = sealed(&altered.to_string());
        assert!(Bundle::from_json(&file).is_err(), "string {strings}");
        strings += 1;
    }
    assert!(strings > 20);

    // The shared crate ignores a field it does not know, so such text is read
    // over, not refused. It does not survive being written again.
    let mut altered = content.clone();
    altered["candidates"][0]["note"] = sentence.into();
    let read = Bundle::from_json(&sealed(&altered.to_string())).unwrap();
    assert!(!read.to_json().unwrap().contains(sentence));
}

#[test]
fn what_is_not_marked_synthetic_is_refused() {
    let dir = invented();
    let unsaid = Request {
        synthetic: false,
        ..request(SN, Kind::MissingLink, 1)
    };
    assert!(matches!(
        make(dir.path(), &unsaid),
        Err(MakeError::Refused(_))
    ));
    fs::remove_file(dir.path().join("SYNTHETIC")).unwrap();
    assert!(matches!(
        make(dir.path(), &request(SN, Kind::MissingLink, 1)),
        Err(MakeError::Refused(_))
    ));
}

#[test]
fn a_kind_that_is_not_built_is_refused() {
    let dir = invented();
    for kind in [
        Kind::ConflictingEvidence,
        Kind::MissingStep,
        Kind::UnexpectedLink,
    ] {
        assert!(matches!(
            make(dir.path(), &request(SN, kind, 1)),
            Err(MakeError::Request(_))
        ));
    }
}
