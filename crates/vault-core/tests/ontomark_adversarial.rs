//! VisionClaw's publication predicate against ontomark's adversarial bundle.
//!
//! The bundle (`tests/fixtures/ontomark-adversarial/`, vendored byte-for-byte
//! from ontomark `conformance/adversarial/`; see `PROVENANCE.md`) is a small
//! vocabulary 3 corpus with a hand-written contract, `expected/inclusion.json`.
//! For every page of its `vault/` this test asks
//! [`vault_core::visibility::is_public`], with the rules
//! [`Rules::for_path`] picks for the page's path and the vocabulary version,
//! and compares the answer with the contract. The pages are read with
//! vault-core's own `frontmatter` and `Vocabulary` readers.
//!
//! Each page is asked under the bundle's own vocabulary (3) and with no
//! vocabulary, because ontomark fails closed on both. VisionClaw's set of
//! public pages must equal the contract's exactly under each: there are no named differences.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};
use vault_core::frontmatter::{self, Frontmatter};
use vault_core::slug::slugify;
use vault_core::visibility::{is_public, Rules};
use vault_core::Vocabulary;

/// The upstream commit the bundle was vendored from.
const UPSTREAM_COMMIT: &str = "fc466f9894d293e226663f8ba352abec42c39cba";

/// sha256 of the bundle's `SHA256SUMS` file, as pinned by ontomark's owner.
const SHA256SUMS_DIGEST: &str = "d48640a97f9eb732ca6d4194834e08a4d176147a76debc39f09f14331a0a9e56";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ontomark-adversarial")
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn read_json(rel: &str) -> Value {
    let text = std::fs::read_to_string(fixture().join(rel)).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// `(digest, path)` for every line of a `sha256sum`-format manifest.
fn manifest(name: &str) -> Vec<(String, String)> {
    std::fs::read_to_string(fixture().join(name))
        .unwrap()
        .lines()
        .map(|l| {
            let (h, p) = l.split_once("  ").unwrap();
            (h.to_owned(), p.trim_start_matches("./").to_owned())
        })
        .collect()
}

#[test]
fn the_bundle_is_vendored_unchanged() {
    let sums = std::fs::read(fixture().join("SHA256SUMS")).unwrap();
    assert_eq!(digest(&sums), SHA256SUMS_DIGEST, "SHA256SUMS was edited");

    let upstream = manifest("SHA256SUMS");
    assert_eq!(
        upstream.len(),
        26,
        "the bundle has 26 files besides SHA256SUMS"
    );
    for (hash, path) in &upstream {
        let bytes = std::fs::read(fixture().join(path)).unwrap();
        assert_eq!(&digest(&bytes), hash, "{path} was edited");
    }

    // UPSTREAM.sha256 is the same list, then SHA256SUMS itself.
    let recorded = manifest("UPSTREAM.sha256");
    let mut want = upstream;
    want.push((SHA256SUMS_DIGEST.to_owned(), "SHA256SUMS".to_owned()));
    assert_eq!(recorded, want, "UPSTREAM.sha256 disagrees with SHA256SUMS");

    let provenance = std::fs::read_to_string(fixture().join("PROVENANCE.md")).unwrap();
    assert!(provenance.contains(UPSTREAM_COMMIT));
    assert!(provenance.contains(SHA256SUMS_DIGEST));

    // No file beyond the recorded ones and the provenance note.
    let mut on_disk = BTreeSet::new();
    walk(&fixture(), &fixture(), &mut on_disk);
    let mut expected: BTreeSet<String> = want.into_iter().map(|(_, p)| p).collect();
    expected.insert("UPSTREAM.sha256".to_owned());
    expected.insert("PROVENANCE.md".to_owned());
    assert_eq!(on_disk, expected, "unrecorded file in the vendored bundle");
}

fn walk(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(root, &path, out);
        } else {
            let rel = path.strip_prefix(root).unwrap();
            out.insert(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// One page of the bundle's `vault/`.
struct Case {
    /// `knowledge/Name` or `working/dir/Name`, without the extension.
    id: String,
    /// Path relative to the vault, with the extension.
    rel: String,
    fm: Frontmatter,
}

fn cases() -> Vec<Case> {
    let vault = fixture().join("vault");
    let mut files = BTreeSet::new();
    walk(&vault, &vault, &mut files);
    files
        .into_iter()
        .filter(|rel| {
            (rel.starts_with("knowledge/") || rel.starts_with("working/")) && rel.ends_with(".md")
        })
        .map(|rel| {
            let text = std::fs::read_to_string(vault.join(&rel)).unwrap();
            let fm = frontmatter::split(&text)
                .yaml
                .map(|y| Frontmatter::parse(y).unwrap())
                .unwrap_or_default();
            Case {
                id: rel.trim_end_matches(".md").to_owned(),
                rel,
                fm,
            }
        })
        .collect()
}

fn string_set(v: &Value) -> BTreeSet<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_owned())
        .collect()
}

/// ontomark's answer for a page, from `expected/inclusion.json`: public when
/// its identity is among the machine scope's page ids (a superset of the
/// public scope's), private when it is among the IRIs of `private_pages`. A
/// page in neither, or in both, fails the test: the contract must name every
/// page.
fn expected_public(case: &Case, inclusion: &Value) -> bool {
    let published = string_set(&inclusion["machine"]["page_ids"]);
    let never: BTreeSet<String> = inclusion["private_pages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|p| string_set(&p["iris"]))
        .collect();
    let stem = case.id.rsplit('/').next().unwrap();
    let ids: Vec<String> = if case.id.starts_with("knowledge/") {
        vec![case.fm.text("resource").unwrap()]
    } else {
        let resource = case.fm.text("page_resource").unwrap();
        vec![
            resource,
            format!("urn:visionflow:page:working/{}", slugify(stem)),
        ]
    };
    let yes = ids.iter().any(|i| published.contains(i));
    let no = ids.iter().any(|i| never.contains(i));
    assert!(
        yes != no,
        "{}: the contract must name the page exactly once (published={yes}, never={no}, ids={ids:?})",
        case.id
    );
    yes
}

#[test]
fn visionclaw_publishes_exactly_what_the_bundle_expects() {
    let inclusion = read_json("expected/inclusion.json");
    assert_eq!(inclusion["contract"], "ontomark adversarial bundle 4");

    let vocab = Vocabulary::load(fixture().join("vault/ontology/vocabulary.yaml")).unwrap();
    assert_eq!(vocab.version, 3, "the bundle is a vocabulary 3 corpus");

    let cases = cases();
    assert_eq!(cases.len(), 15, "8 knowledge pages and 7 working pages");

    // The bundle's own vocabulary, then none: ontomark fails closed on both
    // and holds a folder back whatever the vocabulary, so the same expectation
    // applies to each.
    for vocabulary in [Some(&vocab), None] {
        let expected: BTreeSet<&str> = cases
            .iter()
            .filter(|c| expected_public(c, &inclusion))
            .map(|c| c.id.as_str())
            .collect();
        let ours: BTreeSet<&str> = cases
            .iter()
            .filter(|c| is_public(&c.fm.map, Rules::for_path(&c.rel, vocabulary)))
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(ours, expected, "vocabulary: {}", vocabulary.is_some());
    }
}

/// A governed `vault apply` (VisionClaw ADR-2234) does not change what is
/// published: every page of the bundle, promoted by a human decision (a body
/// line appended by the approved diff, then `Approve` with its stamp and
/// `status: stable`), is public exactly when the contract says the page is.
/// Promotion writes only `status` and `verified`, which the visibility rule
/// does not read; this pins that.
#[test]
fn a_promotion_does_not_change_what_is_published() {
    use vault_core::apply::{apply_promotion, case_id_for, page_digest, Citation};
    use vault_core::proposal::{Level, PatchProposal};
    use vault_core::roster::Roster;

    const HUMAN: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
    let roster = Roster::from_yaml_str(&format!(
        "principals:\n  - did: did:nostr:{HUMAN}\n    label: owner\n    kind: human\n"
    ));
    let inclusion = read_json("expected/inclusion.json");
    let vault = fixture().join("vault");
    let vocab = Vocabulary::load(vault.join("ontology/vocabulary.yaml")).unwrap();
    for case in cases() {
        let text = std::fs::read_to_string(vault.join(&case.rel)).unwrap();
        assert!(
            text.ends_with('\n'),
            "{}: the diff below needs a final newline",
            case.id
        );
        let page = case.id.rsplit('/').next().unwrap();
        let n = text.lines().count();
        let mut diff = format!("--- a/{page}\n+++ b/{page}\n@@ -1,{n} +1,{} @@\n", n + 1);
        for line in text.split_inclusive('\n') {
            diff.push(' ');
            diff.push_str(line);
        }
        diff.push_str("+Reviewed.\n");
        let proposal = PatchProposal::new(
            Level::Content,
            "urn:example:adversarial",
            page,
            "a body line",
            diff,
            vec![],
            "process:vault/1.0",
            "g@1",
            "2027-01-04T00:00:00Z",
        )
        .with_base(page_digest(Some(&text)));
        let citation = Citation {
            case_id: case_id_for(&proposal),
            proposal_event_id: "a".repeat(64),
            proposal_signed_at: "2026-12-20T10:00:00Z".into(),
            decision_event_id: "b".repeat(64),
            decision_signed_at: "2026-12-21T10:00:00Z".into(),
            decider: HUMAN.into(),
            human: true,
        };
        let promoted = apply_promotion(page, Some(&text), &proposal, &citation, &roster)
            .unwrap_or_else(|e| panic!("{}: {e}", case.id))
            .text;
        let fm = frontmatter::split(&promoted)
            .yaml
            .map(|y| Frontmatter::parse(y).unwrap())
            .unwrap_or_default();
        assert_eq!(fm.text("status").as_deref(), Some("stable"), "{}", case.id);
        for vocabulary in [Some(&vocab), None] {
            assert_eq!(
                is_public(&fm.map, Rules::for_path(&case.rel, vocabulary)),
                expected_public(&case, &inclusion),
                "{} (vocabulary: {}): a promotion changed what is published",
                case.id,
                vocabulary.is_some()
            );
        }
    }
}
