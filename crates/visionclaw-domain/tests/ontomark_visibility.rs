//! ontomark's publication table through the reader the corpus sync, the
//! ontology loader and the file mirror share: `vault::parse` with the rules
//! `Rules::for_path` picks. The table is vendored by hash in `vault-core`,
//! whose own test pins the digest.

use visionclaw_domain::vault::{parse, Rules};

#[test]
fn the_domain_reader_agrees_with_every_case_of_ontomarks_table() {
    let table: serde_json::Value = serde_json::from_str(include_str!(
        "../../vault-core/tests/fixtures/ontomark-visibility/cases.json"
    ))
    .unwrap();
    let cases = table["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 38);
    let mut differ = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let text = |k: &str| case[k].as_str().unwrap();
        let public = case["public"].as_bool().unwrap();
        let repo_path = format!("{}/{}", text("vault"), text("path"));
        let page = format!("---\ntype: Note\n{}---\nBody.\n", text("fields"));
        let meta = parse(&page, Rules::for_path(&repo_path, Some(3)));
        if meta.public != public
            || meta.is_kg_included() != public
            || meta.is_publishable() != public
        {
            differ.push(format!("case {}: {repo_path}: {}", i + 1, text("why")));
        }
    }
    assert!(differ.is_empty(), "{differ:#?}");
}

/// Generated pages with ontomark's answers (`ORACLE.md` beside them). The one
/// difference allowed holds a page back: this reader sees no header behind a
/// byte-order mark.
#[test]
fn the_domain_reader_publishes_no_generated_page_ontomark_holds_back() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(include_str!(
        "../../vault-core/tests/fixtures/ontomark-visibility/generated.json"
    ))
    .unwrap();
    assert_eq!(rows.len(), 600);
    for row in &rows {
        let (path, text) = (row["path"].as_str().unwrap(), row["text"].as_str().unwrap());
        let expected = row["public"].as_bool().unwrap() && !text.starts_with('\u{feff}');
        let public = parse(text, Rules::for_path(path, Some(3))).public;
        assert_eq!(public, expected, "{path}: {text:?}");
    }
}
