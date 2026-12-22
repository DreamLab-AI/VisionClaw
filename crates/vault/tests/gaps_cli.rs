//! `vault gaps` through the real binary, on a synthetic vault: what it prints, what it keeps to
//! itself, and that it changes nothing.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

const VOCABULARY: &str = r#"version: 3
namespace: "urn:ngm:class:"
types:
  Class: { owl: "owl:Class", required: [resource, status] }
relations:
  is-a: { owl: "rdfs:subClassOf" }
"#;

fn write(repo: &Path, path: &str, text: &str) {
    let path = repo.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let page = |path: &str, header: &str, body: &str| {
        write(
            dir.path(),
            path,
            &format!("---\ntype: Class\n{header}\n---\n{body}\n"),
        );
    };
    write(dir.path(), "ontology/vocabulary.yaml", VOCABULARY);
    page("knowledge/Hub.md", "public: true", "text");
    page(
        "knowledge/Reader.md",
        "public: true\nstale_after: 2020-01-01T00:00:00Z",
        "[[Hub]] [[Hidden Hub]]",
    );
    page("knowledge/Hidden Hub.md", "public: false", "text");
    page(
        "knowledge/Hidden Island.md",
        "stale_after: 2020-01-01T00:00:00Z",
        "text",
    );
    // `public: true` with a private `visibility` is private: any field that says so wins.
    page(
        "knowledge/Hidden Clash.md",
        "public: true\nvisibility: private",
        "text",
    );
    page("working/Hidden Note.md", "visibility: shared", "text");
    page("working/Open Note.md", "visibility: public", "text");
    dir
}

fn run(repo: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_vault"))
        .arg("--repo")
        .arg(repo)
        .args(args)
        .output()
        .unwrap();
    let all = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    assert!(out.status.success(), "{all}");
    all
}

fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .map(Result::unwrap)
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            (
                e.path().display().to_string(),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn it_counts_everything_and_names_only_public_pages() {
    let dir = repo();
    let before = snapshot(dir.path());
    for args in [
        &["gaps", "--vault", "all"][..],
        &["gaps", "--vault", "all", "--json"],
    ] {
        let text = run(dir.path(), args);
        assert!(!text.contains("Hidden"), "a private name leaked: {text}");
        for public in [
            "knowledge/Hub.md",
            "knowledge/Reader.md",
            "working/Open Note.md",
        ] {
            assert!(text.contains(public), "{public} missing: {text}");
        }
        assert_eq!(text, run(dir.path(), args), "same input, same output");
    }
    assert_eq!(
        before,
        snapshot(dir.path()),
        "the command wrote to the vault"
    );

    let json: serde_json::Value =
        serde_json::from_str(&run(dir.path(), &["gaps", "--json"])).unwrap();
    let count = |list: &str| {
        let list = &json["knowledge"][list];
        (
            list["public"].as_u64().unwrap(),
            list["private"].as_u64().unwrap(),
        )
    };
    assert_eq!(count("unsourced"), (1, 1));
    assert_eq!(count("orphaned"), (1, 2));
    assert_eq!(count("overdue"), (1, 1));
}

#[test]
fn private_names_appear_only_when_asked_for() {
    let dir = repo();
    let text = run(dir.path(), &["gaps", "--vault", "all", "--show-private"]);
    for private in ["Hidden Hub", "Hidden Island", "Hidden Clash", "Hidden Note"] {
        assert!(text.contains(private), "{private} missing: {text}");
    }
}

#[test]
fn the_limit_shortens_the_names_and_not_the_counts() {
    let dir = repo();
    let text = run(dir.path(), &["gaps", "--limit", "0"]);
    assert!(!text.contains(".md"), "{text}");
    assert!(text.contains("orphaned: 1 public, 2 private"), "{text}");
}
