//! The draft that the server makes of a co-analysis candidate (ADR-2281, point 11) goes into the
//! real `vault propose` as it is (ADR-2116). A dry run, so nothing is sent; the key is thrown away.

use std::process::Command;

use serde_json::Value;

/// A draft as the server sends it. The crate that makes it checks this file
/// (`the_draft_that_vault_is_tested_with_is_one`); this one may not link it (ADR-2005).
const DRAFT: &str = include_str!("../../visionclaw-candidate/tests/fixtures/proposal-draft.json");

/// A throwaway secp256k1 secret with no standing anywhere.
const SECRET: &str = "0101010101010101010101010101010101010101010101010101010101010101";

fn page(text: &str) -> String {
    format!("---\npublic: true\n---\n{text}\n")
}

/// The draft, with `change` written by the person.
fn propose(draft: &Value, change: &str) -> (bool, String) {
    let field = |name: &str| draft[name].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    for (path, text) in [
        (
            "ontology/vocabulary.yaml",
            "version: 3\nnamespace: \"urn:ngm:class:\"\n".to_string(),
        ),
        ("knowledge/Kettle.md", page("A kettle.")),
    ] {
        let path = repo.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let diff = dir.path().join("change.md");
    std::fs::write(&diff, change).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vault"))
        .arg("--repo")
        .arg(&repo)
        .args(["--json", "propose", "--dry-run", "--level", field("level")])
        .arg("--diff")
        .arg(&diff)
        .args(["--hypothesis", field("hypothesis")])
        .arg(field("page"))
        .env("VAULT_NOSTR_SECRET", SECRET)
        .output()
        .expect("the vault binary runs");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let said = text(&output.stdout) + &text(&output.stderr);
    (output.status.success(), said)
}

#[test]
fn the_draft_is_accepted_and_the_proposal_cites_only_the_reference() {
    let draft: Value = serde_json::from_str(DRAFT).unwrap();
    let reference = draft["reference"].as_str().unwrap();
    let (accepted, said) = propose(&draft, &page("A kettle, and what belongs to it."));
    assert!(accepted, "{said}");
    assert!(said.contains(reference), "{said}");
    assert!(said.contains("Kettle"), "{said}");
    for hint in ["Teapot", "urn:visionclaw:candidate"] {
        assert!(!said.contains(hint), "{hint} in {said}");
    }
}
