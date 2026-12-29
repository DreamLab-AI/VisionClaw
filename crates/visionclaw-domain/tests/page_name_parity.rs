//! T5, the server's side: the page names of the fixture that the offline bundle command is tested
//! against (`crates/coanalysis/tests/bundle.rs`), so that the two sides cannot drift.

use serde::Deserialize;
use visionclaw_domain::vault::page_name_from_repo_path;

#[derive(Deserialize)]
struct Names {
    base: String,
    files: Vec<NameCase>,
}

#[derive(Deserialize)]
struct NameCase {
    path: String,
    name: Option<String>,
    named: bool,
}

#[test]
fn a_page_has_the_name_that_the_offline_side_expects() {
    let names: Names = serde_json::from_str(include_str!(
        "../../coanalysis/tests/fixtures/page-names.json"
    ))
    .expect("the fixture reads");
    assert!(names.files.iter().any(|case| case.name.is_none()));
    assert!(names.files.iter().any(|case| case.named));
    let bases = [names.base.clone()];
    for case in &names.files {
        let repository = format!("{}/{}", names.base, case.path);
        let got = page_name_from_repo_path(&repository, &bases);
        assert_eq!(got, case.name, "{repository}");
    }
    // `named` is false for a path that is no page and where two files get one name.
    for case in names.files.iter().filter(|case| case.name.is_some()) {
        let sharing = names.files.iter().filter(|other| other.name == case.name);
        assert_eq!(case.named, sharing.count() == 1, "{}", case.path);
    }
}
