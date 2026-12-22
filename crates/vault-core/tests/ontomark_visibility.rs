//! ontomark's publication table (`conformance/visibility/cases.json`), run
//! through this crate's rule. A mismatch is a possible privacy defect: where
//! the table says a page is not public and this crate says it is, `VisionClaw`
//! would serve a page the published site holds back.
//!
//! The table is vendored by hash (`tests/fixtures/ontomark-visibility`). The
//! page server, the corpus sync and the domain reader run the same file in
//! their own tests.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use vault_core::page::{parse_page, VaultKind};
use vault_core::visibility::Rules;
use vault_core::vocabulary::Vocabulary;

const CASES: &str = include_str!("fixtures/ontomark-visibility/cases.json");
const UPSTREAM: &str = include_str!("fixtures/ontomark-visibility/UPSTREAM.sha256");

#[derive(Debug, Deserialize)]
struct Table {
    cases: Vec<Case>,
}

#[derive(Debug, Deserialize)]
struct Case {
    vault: String,
    path: String,
    fields: String,
    public: bool,
    why: String,
}

fn vocab() -> Vocabulary {
    Vocabulary::from_yaml_str("version: 3\n").unwrap()
}

fn table() -> Vec<Case> {
    serde_json::from_str::<Table>(CASES).unwrap().cases
}

/// `(as the vault build and the graph ask, as a caller with a repo path asks)`.
fn verdicts(case: &Case) -> (bool, bool) {
    let kind = match case.vault.as_str() {
        "knowledge" => VaultKind::Knowledge,
        "working" => VaultKind::Working,
        other => panic!("unknown vault {other}"),
    };
    let repo_path = format!("{}/{}", case.vault, case.path);
    let text = format!("---\ntype: Note\n{}---\nBody.\n", case.fields);
    let page = parse_page(&case.vault, &repo_path, &text).unwrap();
    (
        page.is_public(Rules::for_page(kind, Some(&vocab()))),
        page.is_public(Rules::for_path(&repo_path, Some(&vocab()))),
    )
}

#[test]
fn the_vendored_table_is_ontomarks_file() {
    let digest = hex::encode(Sha256::digest(CASES.as_bytes()));
    assert_eq!(UPSTREAM.trim(), format!("{digest}  ./cases.json"));
    assert_eq!(table().len(), 38);
}

#[test]
fn every_case_of_ontomarks_table_reads_the_same() {
    let differ: Vec<String> = table()
        .iter()
        .enumerate()
        .filter_map(|(i, case)| {
            let (by_page, by_path) = verdicts(case);
            (by_page != case.public || by_path != case.public).then(|| {
                format!(
                    "case {}: {}/{} {:?}: ontomark {}, by page {by_page}, by path {by_path} ({})",
                    i + 1,
                    case.vault,
                    case.path,
                    case.fields,
                    case.public,
                    case.why
                )
            })
        })
        .collect();
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

/// The table's folder cases, named, so that breaking the held-back rule fails
/// here and not only in the sweep above.
#[test]
fn a_page_in_a_held_back_folder_is_never_public() {
    let held: Vec<Case> = table()
        .into_iter()
        .filter(|c| c.path.split('/').any(|d| d == "misc" || d == "_misc"))
        .collect();
    assert_eq!(held.len(), 7);
    for case in &held {
        assert_eq!(verdicts(case), (false, false), "{case:?}");
    }
}

/// Pages beyond the table, generated and answered by ontomark's compiler
/// (`fixtures/ontomark-visibility/ORACLE.md`).
#[test]
fn every_generated_page_reads_as_ontomark_reads_it() {
    #[derive(Deserialize)]
    struct Row {
        path: String,
        text: String,
        public: bool,
    }
    let rows: Vec<Row> =
        serde_json::from_str(include_str!("fixtures/ontomark-visibility/generated.json")).unwrap();
    assert_eq!(rows.iter().filter(|r| r.public).count(), 300);
    assert_eq!(rows.len(), 600);
    let mut differ = Vec::new();
    for row in &rows {
        let vault = row.path.split('/').next().unwrap();
        let public = parse_page(vault, &row.path, &row.text)
            .is_ok_and(|page| page.is_public(Rules::for_path(&row.path, Some(&vocab()))));
        if public != row.public {
            differ.push(format!(
                "{}: ontomark {}, here {public}: {:?}",
                row.path, row.public, row.text
            ));
        }
    }
    assert!(differ.is_empty(), "{} differ: {differ:#?}", differ.len());
}
