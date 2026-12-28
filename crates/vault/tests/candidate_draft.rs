//! The draft that the server makes of a co-analysis candidate (ADR-2281, point 11) goes into the
//! real `vault propose` as it is (ADR-2116). A dry run, so nothing is sent; the key is thrown away.

use std::process::Command;

use visionclaw_candidate::{PageName, ProposalDraft, Question, Relation};

/// A throwaway secp256k1 secret with no standing anywhere.
const SECRET: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const REFERENCE: &str = "0123456789abcdef0123456789abcdef";

fn page(text: &str) -> String {
    format!("---\npublic: true\n---\n{text}\n")
}

/// The draft, with `change` written by the person.
fn propose(draft: &ProposalDraft, change: &str) -> (bool, String) {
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
        .args(["--json", "propose", "--dry-run", "--level", &draft.level])
        .arg("--diff")
        .arg(&diff)
        .args(["--hypothesis", &draft.hypothesis])
        .arg(draft.page.as_str())
        .env("VAULT_NOSTR_SECRET", SECRET)
        .output()
        .expect("the vault binary runs");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let said = text(&output.stdout) + &text(&output.stderr);
    (output.status.success(), said)
}

#[test]
fn the_draft_is_accepted_and_the_proposal_cites_only_the_reference() {
    let name = |name: &str| PageName::new(name).unwrap();
    let asked = Question::missing_link(name("Kettle"), name("Teapot"), Relation::Unstated).unwrap();
    let draft = ProposalDraft::new(&asked, REFERENCE);
    let (accepted, said) = propose(&draft, &page("A kettle, and what belongs to it."));
    assert!(accepted, "{said}");
    assert!(said.contains(REFERENCE), "{said}");
    assert!(said.contains("Kettle"), "{said}");
    for hint in ["Teapot", "urn:visionclaw:candidate"] {
        assert!(!said.contains(hint), "{hint} in {said}");
    }
}
