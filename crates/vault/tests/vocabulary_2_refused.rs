//! Vocabulary 2 is refused, with a message that says what to do.
//!
//! VisionClaw read vocabulary 2 beside vocabulary 3 until the corpus was
//! migrated (ADR-2221). It now reads version 3 or later only. This pins the two
//! ways vocabulary 2 can still arrive, through the built `vault` binary: a
//! vault whose `ontology/vocabulary.yaml` declares an older version, and a page
//! whose stamp still uses the `human:` spelling.

use std::path::Path;
use std::process::Command;

const KEY: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";

/// Run `vault validate` over a one-page vault; its exit success and its output.
fn validate(version: u32, verified_by: &str) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "ontology/vocabulary.yaml",
        &format!(
            "version: {version}\nnamespace: \"urn:ngm:class:\"\ntypes:\n  Class: {{ owl: \"owl:Class\", required: [resource, status] }}\nrelations:\n  is-a: {{ owl: rdfs:subClassOf }}\nscalars:\n  domain: {{ type: text }}\n"
        ),
    );
    write(
        "ontology/attribution.yaml",
        &format!("principals:\n  - did: did:nostr:{KEY}\n    label: owner\n    kind: human\n"),
    );
    write(
        "knowledge/A.md",
        &format!(
            "---\ntype: Class\npublic: true\nresource: urn:ngm:class:a\nstatus: stable\ndomain: infrastructure\ngenerated: {{ by: 'did:nostr:{KEY}', via: 'process:vault/1.0', at: '2026-12-01T00:00:00Z' }}\nverified:\n  - {{ by: '{verified_by}', at: '2026-12-01T00:00:00Z' }}\n---\n\nBody.\n"
        ),
    );
    run(dir.path())
}

fn run(repo: &Path) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_vault"))
        .arg("--repo")
        .arg(repo)
        .arg("validate")
        .output()
        .unwrap();
    let text = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8(text).unwrap())
}

#[test]
fn vocabulary_2_input_is_refused_and_the_message_names_the_migration() {
    let did = format!("did:nostr:{KEY}");

    // The control: the same vault under vocabulary 3 validates.
    let (ok, out) = validate(3, &did);
    assert!(ok, "{out}");

    // An older vocabulary stops the command before a page is read.
    for version in [1, 2] {
        let (ok, out) = validate(version, &did);
        assert!(!ok, "version {version} was accepted: {out}");
        for part in [
            &format!("vocabulary version {version} is not supported") as &str,
            "ontomark migrate m0002-vocabulary-v3",
        ] {
            assert!(
                out.contains(part),
                "version {version}: no {part:?} in {out}"
            );
        }
    }

    // A `human:` stamp in a version 3 vault is an error that says what to write.
    let (ok, out) = validate(3, "human:owner");
    assert!(!ok, "{out}");
    for part in [
        "INVALID_STAMP",
        "`verified[0]` is unreadable",
        "\"human:owner\" is the retired vocabulary 2 spelling",
        "did:nostr:<64 hex>",
    ] {
        assert!(out.contains(part), "no {part:?} in {out}");
    }
}
