//! VisionClaw reads vocabulary 3 headers the way ontomark does.
//!
//! The vault is read by two independent toolchains, so every rule that a
//! header carries can drift between them. This test pins the two together over
//! a shared fixture vault: ontomark's own vocabulary-3 fixture
//! (`crates/ontomark-cli/tests/vocab-v3-vault` at ontomark `v0.10.0`, vendored byte-for-byte; see
//! `tests/fixtures/ontomark-vocab-v3/README.md`) plus pages VisionClaw added for
//! the cases the fixture does not reach. `golden.json` holds **ontomark's**
//! answers for every page, produced by calling its predicates
//! (`is_public_under`, `Roster::resolve_principal`,
//! `OkfBlock::is_human_verified_under`, `is_recallable`), not by reading them
//! off the page. The test asserts VisionClaw's readers return the same.
//!
//! Where VisionClaw is deliberately different, the difference is named in
//! [`FAIL_CLOSED`] or [`RETIRED_SPELLING`] with its reason; any other difference fails the build.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;
use vault_core::frontmatter::{self, Frontmatter};
use vault_core::lifecycle::is_recallable;
use vault_core::okf::OkfBlock;
use vault_core::roster::Roster;
use vault_core::visibility::{self, Rules};
use vault_core::Vocabulary;

/// Pages carrying a stamp in the `human:` spelling of vocabulary 2, and the
/// field it is in. ontomark still parses that spelling (its `m0002` migration
/// has to read it) and reports it as an INVALID_STAMP error in its vocabulary 3
/// check. VisionClaw reads vocabulary 3 only: the stamp is unreadable, is
/// listed in `problems`, names no principal and certifies nobody.
const RETIRED_SPELLING: &[(&str, &str)] = &[
    ("knowledge/HumanPrefixVerified", "verified"),
    ("knowledge/VcVerifiedNpub", "verified"),
    ("working/VcHumanName", "generated"),
    ("working/VcHumanNpub", "generated"),
    ("working/VcPublicV2", "generated"),
];

fn is_retired(page: &str, field: &str) -> bool {
    RETIRED_SPELLING.contains(&(page, field))
}

/// The two readings a page can get, beside the `golden.json` column holding
/// ontomark's answer: no vocabulary (ontomark's `v2` column, since both publish
/// by `public: true` alone) and a vocabulary 3 vault.
fn readings(vocab: &Vocabulary) -> [(&'static str, Option<&Vocabulary>); 2] {
    [("v2", None), ("v3", Some(vocab))]
}

fn vocab() -> Vocabulary {
    Vocabulary::from_yaml_str("version: 3\n").unwrap()
}

/// Pages whose publication VisionClaw reads as NOT public where ontomark
/// v0.10.0 (the release `golden.json` was produced by) reads them as public.
/// `(page, golden column, reason)`. The reverse (public in VisionClaw,
/// private in ontomark) is never allowed, with no exception list.
///
/// Every entry is a page where a field says "not public" beside one that says
/// "public". ontomark's own rule now agrees with VisionClaw on all of them
/// (`decide_public`, ontomark `86196d8`, 2026-12-20: a page is public only if
/// no field says otherwise); they stay listed because the golden answers are
/// v0.10.0's and are vendored, not regenerated here.
const FAIL_CLOSED: &[(&str, &str, &str)] = &[
    (
        "working/VcConflictPublic",
        "v3",
        "`public: false` with `visibility: public`: ontomark v0.10.0 let `visibility` decide; \
         VisionClaw fails closed and reports a conflict.",
    ),
    (
        "knowledge/VcKnowledgePublicShared",
        "v2",
        "`public: true` with `visibility: shared` on a knowledge page: ontomark v0.10.0 ignored \
         `visibility` there; VisionClaw (and ontomark since 86196d8) fails closed.",
    ),
    (
        "knowledge/VcKnowledgePublicShared",
        "v3",
        "As with no vocabulary: a knowledge page is published by `public`, and `visibility: \
         shared` vetoes it.",
    ),
    (
        "working/VcConflictShared",
        "v2",
        "`public: true` with `visibility: shared` and no vocabulary: ontomark v0.10.0 ignored \
         `visibility` there; VisionClaw (and ontomark since 86196d8) fails closed.",
    ),
    (
        "working/VcUnknownVis",
        "v2",
        "`public: true` with `visibility: world` and no vocabulary: an unreadable \
         `visibility` vetoes everywhere.",
    ),
];

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ontomark-vocab-v3")
}

fn golden() -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixture().join("golden.json")).unwrap()).unwrap()
}

/// Every page of the fixture, as `knowledge/Name` -> frontmatter. A page of
/// `working/journals/` is keyed by its date (`working/2026-11-25`), the id
/// ontomark's oracle and `Vault::load` both give a journal.
fn pages() -> BTreeMap<String, Frontmatter> {
    let mut out = BTreeMap::new();
    for (dir, sub) in [("knowledge", ""), ("working", ""), ("working", "journals")] {
        for entry in std::fs::read_dir(fixture().join(dir).join(sub)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "md") {
                let text = std::fs::read_to_string(&path).unwrap();
                let fm = frontmatter::split(&text)
                    .yaml
                    .and_then(|y| Frontmatter::parse(y).ok())
                    .unwrap_or_default();
                let stem = path.file_stem().unwrap().to_string_lossy();
                out.insert(format!("{dir}/{stem}"), fm);
            }
        }
    }
    out
}

fn roster() -> Roster {
    Roster::load(&fixture()).unwrap()
}

/// The ontomark release that produced `golden.json`, its commit, and the
/// SHA-256 of the file as vendored. The same three facts are the `golden.json`
/// line of the fixture's upstream record (`README.md`). Regenerating the
/// answers, from any ontomark, fails [`golden_answers_name_the_release_that_produced_them`]
/// until these constants and that line name the new release, so a
/// regeneration is always a visible diff. Do not regenerate from an unreleased
/// ontomark.
const GOLDEN_ONTOMARK_RELEASE: &str = "v0.10.0";
const GOLDEN_ONTOMARK_COMMIT: &str = "fa173a183e65a29944becb6eb4d55b52b9ba6b06";
const GOLDEN_SHA256: &str = "d315cc618c4a414e4ed7bc6496bb1f3fd10a5ef5ffd08e4e5635664df0e71e95";

#[test]
fn golden_answers_name_the_release_that_produced_them() {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(fixture().join("golden.json")).unwrap();
    assert_eq!(
        hex::encode(Sha256::digest(&bytes)),
        GOLDEN_SHA256,
        "golden.json changed: name the ontomark release that produced it here and in README.md"
    );
    assert_eq!(
        golden()["ontomark"].as_str(),
        Some(GOLDEN_ONTOMARK_COMMIT),
        "golden.json's own `ontomark` field names another commit"
    );
    let record = std::fs::read_to_string(fixture().join("README.md")).unwrap();
    let line = format!(
        "`golden.json`: produced by ontomark `{GOLDEN_ONTOMARK_RELEASE}` \
         (commit `{GOLDEN_ONTOMARK_COMMIT}`), SHA-256 `{GOLDEN_SHA256}`."
    );
    assert!(
        record.lines().any(|l| l.trim() == line),
        "the fixture's upstream record (README.md) lacks the line:\n{line}"
    );
}

#[test]
fn the_upstream_fixture_is_vendored_unchanged() {
    use sha2::{Digest, Sha256};
    let manifest = std::fs::read_to_string(fixture().join("UPSTREAM.sha256")).unwrap();
    let mut checked = 0;
    for line in manifest.lines() {
        let (hash, path) = line.split_once("  ").unwrap();
        let bytes = std::fs::read(fixture().join(path)).unwrap();
        assert_eq!(
            hex::encode(Sha256::digest(&bytes)),
            hash,
            "{path} was edited"
        );
        checked += 1;
    }
    assert_eq!(checked, 39, "ontomark's fixture has 39 files");
}

#[test]
fn golden_covers_every_page_and_only_those() {
    let g = golden();
    let have: Vec<&str> = g["pages"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let want: Vec<String> = pages().into_keys().collect();
    assert_eq!(
        have, want,
        "re-run the oracle (see the README) after adding a page"
    );
}

#[test]
fn visibility_is_never_public_where_ontomark_keeps_a_page_private() {
    // Every page, with a vocabulary and without, in its own vault: the reader
    // is given the rules ontomark's `is_public_under` applies, and must not
    // read as public anything ontomark does not. Where it reads LESS (the
    // fail-closed conflict) the page is named in FAIL_CLOSED.
    let (g, vocab) = (golden(), vocab());
    let mut compared = 0;
    for (id, fm) in pages() {
        for (column, vocabulary) in readings(&vocab) {
            let rules = Rules::for_path(&id, vocabulary);
            let ours = visibility::is_public(&fm.map, rules);
            let want = g["pages"][&id][column]["public"].as_bool().unwrap();
            assert!(
                !ours || want,
                "{id} ({column}): VisionClaw reads it as public, ontomark does not"
            );
            if ours != want {
                assert!(
                    FAIL_CLOSED.iter().any(|(p, v, _)| *p == id && *v == column),
                    "{id} ({column}): ontomark says {want}, VisionClaw {ours}"
                );
            }
            compared += 1;
        }
    }
    assert_eq!(compared, pages().len() * 2);
}

#[test]
fn the_reviews_probe_pages_are_not_public_without_a_vocabulary() {
    // A working page with `public: false` + `visibility: public`, and one with
    // `visibility: public` and no `public`, from a source with no vocabulary.
    let fm = pages();
    for id in ["working/VcConflictPublic", "working/VcPublicV3"] {
        let rules = Rules::for_path(id, None);
        assert_eq!(rules, Rules::PublicFlag);
        assert!(!visibility::is_public(&fm[id].map, rules), "{id}");
        assert!(!visibility::read(&fm[id].map, rules).public);
    }
    // In a vault with a vocabulary the second is public and the first fails closed.
    assert!(visibility::is_public(
        &fm["working/VcPublicV3"].map,
        Rules::for_path("working/VcPublicV3", Some(&vocab()))
    ));
    let conflict = visibility::read(
        &fm["working/VcConflictPublic"].map,
        Rules::for_path("working/VcConflictPublic", Some(&vocab())),
    );
    assert!(!conflict.public);
    assert_eq!(conflict.problem, Some(visibility::Problem::Conflict));
}

#[test]
fn a_knowledge_page_is_published_by_public_and_vetoed_by_visibility() {
    let fm = pages();
    let vocab = vocab();
    for (column, vocabulary) in readings(&vocab) {
        let rules = |id: &str| Rules::for_path(id, vocabulary);
        let is = |id: &str| visibility::is_public(&fm[id].map, rules(id));
        assert!(!is("knowledge/VcKnowledgeVisibilityOnly"), "{column}");
        assert!(!is("knowledge/VcKnowledgeVisibilityConflict"), "{column}");
        assert!(!is("knowledge/VcKnowledgePublicShared"), "{column}");
        assert!(is("knowledge/VcKnowledgePublicAndVisible"), "{column}");
    }
}

#[test]
fn a_page_answers_alike_in_either_form_where_ontomark_does() {
    // The same fact in both keys is public in both tools, each where that key
    // is the one read.
    let fm = pages();
    assert!(visibility::is_public(
        &fm["working/VcPublicV2"].map,
        Rules::for_path("working/VcPublicV2", None)
    ));
    assert!(visibility::is_public(
        &fm["working/VcPublicV3"].map,
        Rules::for_path("working/VcPublicV3", Some(&vocab()))
    ));
    let g = golden();
    assert!(g["pages"]["working/VcPublicV2"]["v2"]["public"]
        .as_bool()
        .unwrap());
    assert!(g["pages"]["working/VcPublicV3"]["v3"]["public"]
        .as_bool()
        .unwrap());
}

#[test]
fn principal_and_stamp_readability_match_ontomark() {
    let (g, roster) = (golden(), roster());
    for (id, fm) in pages() {
        let okf = OkfBlock::from_frontmatter(&fm);
        let want = &g["pages"][&id]["v3"];
        // A stamp in the retired spelling is the one difference: unreadable here.
        let generated_retired = is_retired(&id, "generated");
        let verified_retired = is_retired(&id, "verified");
        assert_eq!(
            okf.generated.is_some(),
            want["generated_readable"].as_bool().unwrap() && !generated_retired,
            "{id}: generated readable"
        );
        let principal = okf
            .generated
            .as_ref()
            .and_then(|g| roster.principal_of(&g.by));
        let want_principal = want["principal"].as_str().filter(|_| !generated_retired);
        assert_eq!(principal.as_deref(), want_principal, "{id}: principal");
        let verified: Vec<Option<String>> = okf
            .verified
            .iter()
            .map(|s| roster.principal_of(&s.by))
            .collect();
        let want_verified: Vec<Option<String>> = want["verified_principals"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|_| !verified_retired)
            .map(|v| v.as_str().map(str::to_owned))
            .collect();
        assert_eq!(verified, want_verified, "{id}: verified principals");
    }
}

#[test]
fn unreadable_stamps_are_surfaced_where_ontomark_cannot_read_them() {
    for (id, fm) in pages() {
        let okf = OkfBlock::from_frontmatter(&fm);
        let raw_verified = match fm.get("verified") {
            Some(serde_yaml::Value::Sequence(s)) => s.len(),
            Some(_) => 1,
            None => 0,
        };
        let unreadable = okf
            .problems
            .iter()
            .filter(|p| p.field != "sources[0]")
            .count();
        let expected = usize::from(fm.has("generated") && okf.generated.is_none())
            + (raw_verified - okf.verified.len());
        assert!(
            unreadable >= expected,
            "{id}: {expected} unreadable stamp(s) must each be listed, got {:?}",
            okf.problems
        );
    }
}

#[test]
fn human_certification_matches_ontomark() {
    let (g, roster) = (golden(), roster());
    for (id, fm) in pages() {
        let okf = OkfBlock::from_frontmatter(&fm);
        let want = g["pages"][&id]["v3"]["human_certified"].as_bool().unwrap();
        let ours = okf.is_human_verified(&roster);
        assert_eq!(ours, want, "{id}: ontomark {want}, VisionClaw {ours}");
    }
}

#[test]
fn every_stamp_in_the_retired_spelling_is_named_and_reported() {
    // The list above is exact: these stamps and no others use `human:`, and
    // each is a listed problem that says what to write instead.
    let mut found = Vec::new();
    for (id, fm) in pages() {
        for problem in OkfBlock::from_frontmatter(&fm).problems {
            if problem.reason.contains("retired vocabulary 2 spelling") {
                assert!(problem.reason.contains("did:nostr:<64 hex>"), "{problem:?}");
                let field = problem.field.split('[').next().unwrap().to_owned();
                found.push((id.clone(), field));
            }
        }
    }
    let found: Vec<(&str, &str)> = found
        .iter()
        .map(|(id, field)| (id.as_str(), field.as_str()))
        .collect();
    assert_eq!(found, RETIRED_SPELLING);
}

/// What VisionClaw does with a journal named as a source target. ontomark
/// (v0.10.0) resolves `urn:visionflow:page:<id>` and `[[2026-11-25]]` to the
/// journal; VisionClaw has no source-target resolution at all. A journal is
/// `journals/` furniture: [`Vault::load`] keeps it in `journals`, outside the
/// ontology `pages`, so it has no id a link or an urn could reach, and nothing
/// in VisionClaw looks a `sources` entry up. The page that cites it is read as
/// any working page: both typed sources parse, with `resource`, `rel` and
/// `locator` kept as written.
#[test]
fn a_journal_is_furniture_and_a_source_citing_it_is_kept_not_resolved() {
    use vault_core::page::{Vault, VaultKind};
    let vault = Vault::load(fixture().join("working"), VaultKind::Working).unwrap();
    assert_eq!(
        vault
            .journals
            .iter()
            .map(|j| j.id.as_str())
            .collect::<Vec<_>>(),
        ["2026-11-25"],
        "the journal is read, in its own tree"
    );
    for id in ["2026-11-25", "journals/2026-11-25"] {
        assert!(vault.get(id).is_none(), "{id} is not an ontology page");
    }
    assert!(vault.get("JournalProposal").is_some());

    let fm = &pages()["working/JournalProposal"];
    let okf = OkfBlock::from_frontmatter(fm);
    assert!(okf.problems.is_empty(), "{:?}", okf.problems);
    let by_id: BTreeMap<_, _> = okf.sources.iter().map(|s| (s.id.as_str(), s)).collect();
    assert_eq!(by_id.len(), 2);
    assert_eq!(by_id["day"].rel.as_deref(), Some("origin"));
    assert!(by_id["day"]
        .resource
        .as_deref()
        .is_some_and(|r| r.starts_with("urn:visionflow:page:")));
    assert_eq!(by_id["day-link"].rel.as_deref(), Some("evidence"));
    assert_eq!(by_id["day-link"].locator.as_deref(), Some("line 1"));
    assert_eq!(by_id["day-link"].link().unwrap().target, "2026-11-25");
    // Neither the proposal nor the journal is public, as in ontomark's golden.
    for id in ["working/JournalProposal", "working/2026-11-25"] {
        let rules = Rules::for_path(id, Some(&vocab()));
        assert!(!visibility::is_public(&pages()[id].map, rules), "{id}");
    }
}

#[test]
fn recall_matches_ontomark() {
    let g = golden();
    let now = g["now"].as_i64().unwrap();
    for (id, fm) in pages() {
        let want = g["pages"][&id]["v3"]["recallable"].as_bool().unwrap();
        assert_eq!(is_recallable(&fm.map, now), want, "{id}");
    }
}
