//! What the command `load_ontology` stores of a relation to a private page, run as it is installed.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use visionclaw_server::adapters::OxigraphOntologyRepository;
use visionclaw_server::ports::ontology_repository::OntologyRepository;

fn write(vault: &Path, rel: &str, text: impl AsRef<[u8]>) {
    let path = vault.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The reads know a private page behind a folder only by the IRI that the command makes of it, so
/// the command has to know which pages are private: by file name, title and alias, and those it
/// cannot read.
#[tokio::test]
async fn the_command_knows_the_private_pages() {
    let (data, vault) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let vault = vault.path();
    write(
        vault,
        "ontology/vocabulary.yaml",
        "version: 3\nnamespace: \"urn:ngm:class:\"\nrelations:\n  \
         is-a: { owl: \"rdfs:subClassOf\", characteristics: [transitive] }\n",
    );
    write(
        vault,
        "knowledge/Company.md",
        "---\ntype: Class\ntitle: Company\npublic: true\nis-a:\n- '[[Else/Gullfile]]'\n\
         - '[[Else/Gulltitle]]'\n- '[[Else/Gullalias]]'\n- '[[Else/Gullbroken]]'\n\
         - '[[Else/Gullclass]]'\n- '[[Else/Nobody]]'\n- '[[Else/Open]]'\n---\n\nOpen.\n",
    );
    write(
        vault,
        "knowledge/Open.md",
        "---\npublic: true\n---\n\nOpen.\n",
    );
    write(vault, "working/Gullfile.md", "Private.\n");
    write(
        vault,
        "working/Diary.md",
        "---\npublic: false\ntitle: Gulltitle\naliases: [Gullalias]\n---\n\nPrivate.\n",
    );
    write(
        vault,
        "knowledge/Gullclass.md",
        "---\ntype: Class\npublic: false\n---\n\nPrivate.\n",
    );
    write(vault, "working/Gullbroken.md", b"\xff\xfe\xff");

    let out = Command::new(env!("CARGO_BIN_EXE_load_ontology"))
        .arg(vault)
        .env("DATA_DIR", data.path())
        .env("VAULT_BASE_PATHS", "knowledge,working")
        .env("CUDA_VISIBLE_DEVICES", "")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");

    let store = OxigraphOntologyRepository::open(&data.path().join("oxigraph")).await;
    let axioms = store.unwrap().get_axioms().await.unwrap();
    let parents: BTreeSet<&str> = axioms
        .iter()
        .map(|axiom| axiom.object.trim_start_matches("urn:ngm:class:"))
        .collect();
    let expected = [
        "else-nobody",
        "else-open",
        "gullalias--else",
        "gullbroken--else",
        "gullclass--else",
        "gullfile--else",
        "gulltitle--else",
    ];
    assert_eq!(parents, BTreeSet::from(expected), "{said}");
}
