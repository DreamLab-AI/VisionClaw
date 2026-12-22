//! The domain parser (`vault::parse`, which feeds the sync and the KG gate)
//! gives the same publication answer as ontomark for every page of the shared
//! fixture vault, and reports the same unreadable stamps.
//!
//! The fixture and `golden.json` live with `vault-core`
//! (`crates/vault-core/tests/fixtures/ontomark-vocab-v3`, see its README):
//! ontomark's own vocabulary-3 fixture plus VisionClaw's additions, and
//! ontomark's answers for each page.

use std::path::{Path, PathBuf};

use serde_json::Value;
use vault_core::Vocabulary;
use visionclaw_domain::vault::{parse, Rules};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../vault-core/tests/fixtures/ontomark-vocab-v3")
}

fn pages() -> Vec<(String, String)> {
    let mut out = Vec::new();
    // `working/journals/<date>` is keyed `working/<date>`, as ontomark's oracle does.
    for (dir, sub) in [("knowledge", ""), ("working", ""), ("working", "journals")] {
        for entry in std::fs::read_dir(fixture().join(dir).join(sub)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "md") {
                let id = format!("{dir}/{}", path.file_stem().unwrap().to_string_lossy());
                out.push((id, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn golden() -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixture().join("golden.json")).unwrap()).unwrap()
}

/// `(page, golden column)` where VisionClaw reads a page as NOT public
/// although ontomark v0.10.0, which produced `golden.json`, read it as public.
/// The reverse is never allowed. Each is a page where one field says "not
/// public" beside one that says "public"; ontomark's own rule agrees with
/// VisionClaw on all of them since its 2026-12-20 fail-closed ruling
/// (`decide_public`, ontomark `36f75d8`). The same list, with reasons, is
/// `FAIL_CLOSED` in `vault-core/tests/ontomark_v3_parity.rs`.
const FAIL_CLOSED: &[(&str, &str)] = &[
    ("working/VcConflictPublic", "v3"),
    ("knowledge/VcKnowledgePublicShared", "v2"),
    ("knowledge/VcKnowledgePublicShared", "v3"),
    ("working/VcConflictShared", "v2"),
    ("working/VcUnknownVis", "v2"),
];

/// Pages with one stamp in the retired `human:` spelling, which ontomark still
/// parses and VisionClaw reports as unreadable (`RETIRED_SPELLING` in the same
/// vault-core test).
const RETIRED_SPELLING: &[&str] = &[
    "knowledge/HumanPrefixVerified",
    "knowledge/VcVerifiedNpub",
    "working/VcHumanName",
    "working/VcHumanNpub",
    "working/VcPublicV2",
];

fn vocab() -> Vocabulary {
    Vocabulary::from_yaml_str("version: 3\n").unwrap()
}

#[test]
fn the_kg_gate_and_the_publisher_predicate_match_ontomark() {
    let (g, vocab) = (golden(), vocab());
    let mut public = 0;
    for (id, text) in pages() {
        // ontomark's `v2` column is also its answer with no vocabulary.
        for (column, vocabulary) in [("v2", None), ("v3", Some(&vocab))] {
            let meta = parse(&text, Rules::for_path(&id, vocabulary));
            let want = g["pages"][&id][column]["public"].as_bool().unwrap();
            // None of the fixture's pages carries an `owl-class`, so the gate
            // is the publication answer; both predicates read the one function.
            assert_eq!(
                meta.is_publishable(),
                meta.is_kg_included(),
                "{id} {column}"
            );
            let ours = meta.is_kg_included();
            assert!(
                !ours || want,
                "{id} ({column}): VisionClaw publishes a page ontomark keeps private"
            );
            if ours != want {
                assert!(
                    FAIL_CLOSED.contains(&(id.as_str(), column)),
                    "{id} ({column}): ontomark {want}, VisionClaw {ours}"
                );
            }
            public += usize::from(ours);
        }
    }
    assert!(
        public >= 16,
        "the fixture must exercise the public path, got {public}"
    );
}

#[test]
fn unreadable_stamps_are_reported_not_discarded() {
    let (g, vocab) = (golden(), vocab());
    for (id, text) in pages() {
        let meta = parse(&text, Rules::for_path(&id, Some(&vocab)));
        let want = &g["pages"][&id]["v3"];
        let raw = meta.raw.clone().unwrap_or_default();
        let has = |k: &str| raw.contains_key(serde_yaml::Value::String(k.into()));
        let verified_raw = match raw.get(serde_yaml::Value::String("verified".into())) {
            Some(serde_yaml::Value::Sequence(s)) => s.len(),
            Some(_) => 1,
            None => 0,
        };
        let expected =
            usize::from(has("generated") && !want["generated_readable"].as_bool().unwrap())
                + (verified_raw - want["verified_readable"].as_u64().unwrap() as usize)
                + usize::from(RETIRED_SPELLING.contains(&id.as_str()));
        assert_eq!(
            meta.stamp_problems.len(),
            expected,
            "{id}: {:?}",
            meta.stamp_problems
        );
    }
}
