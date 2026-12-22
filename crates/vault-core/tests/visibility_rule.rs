//! VisionClaw's publication rule against ontomark's, case by case.
//!
//! [`ontomark`] below is a transcription of the rule ontomark applies since
//! its 2026-12-20 fixes (the ontomark repository, branch
//! `fix/estate-audit-2026-12-20`): `decide_public` behind `is_public_under`
//! and `is_public_in` in `crates/ontomark-compile/src/check/v3/state.rs`
//! (commit `36f75d8`), and `held_back` in `build/publish.rs`, which the
//! projection's `hold_back` applies to every page before it asks
//! (`ir/projection.rs`, commit `2ed9446`).
//!
//! The matrix crosses every spelling of `public` and `visibility` (absent,
//! each boolean, a YAML null, a string, each `visibility` value, an unknown
//! one) with a knowledge page, a working page and pages in held-back folders,
//! with no vocabulary and under vocabulary 3. For each cell it asks
//! [`vault_core::visibility::is_public`] with the rules
//! [`Rules::for_path`] picks, which is how the corpus sync, the ontology
//! loader and the census reach the rule, and [`Page::is_public`] with the
//! rules its vault would pass, which is how the vault build, the graph and
//! the page API reach it.

use serde_yaml::{Mapping, Value};
use vault_core::page::parse_page;
use vault_core::visibility::{is_public, Rules};
use vault_core::Vocabulary;

/// Folders ontomark holds back at any depth: `UNPUBLISHED_DIRS` (`_misc`)
/// and `HELD_BACK_DIRS` (`misc`).
const ONTOMARK_HELD: &[&str] = &["_misc", "misc"];

/// ontomark's `held_back`: the top-level `_misc`, or any directory component
/// (not the file name) that is a held folder.
fn ontomark_held_back(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    parts.iter().any(|d| ONTOMARK_HELD.contains(d))
}

/// ontomark's answer for a page at `path` (repo-relative) with header `map`,
/// in a vault with a vocabulary (3 or later) or without one.
fn ontomark(map: &Mapping, path: &str, has_vocabulary: bool) -> bool {
    if ontomark_held_back(path) {
        return false;
    }
    let get = |k: &str| map.get(Value::String(k.to_owned()));
    let text = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    };
    let flag_true = matches!(get("public"), Some(Value::Bool(true)));
    if get("public").is_some() && !flag_true {
        return false;
    }
    let visibility = get("visibility").and_then(text);
    if visibility.as_deref().is_some_and(|v| v != "public") {
        return false;
    }
    if get("visibility").is_some() && visibility.is_none() {
        return false;
    }
    let needs_visibility = has_vocabulary && path.starts_with("working/");
    if needs_visibility {
        visibility.as_deref() == Some("public")
    } else {
        flag_true
    }
}

const PUBLIC: &[Option<&str>] = &[None, Some("true"), Some("false"), Some("~"), Some("'true'")];
const VISIBILITY: &[Option<&str>] = &[
    None,
    Some("public"),
    Some("shared"),
    Some("private"),
    Some("world"),
    Some("~"),
];
const PATHS: &[&str] = &[
    "knowledge/A.md",
    "working/A.md",
    "working/notes/A.md",
    "working/miscellany/A.md",
    "working/misc.md",
    "working/misc/A.md",
    "working/notes/misc/A.md",
    "working/_misc/A.md",
    "knowledge/misc/A.md",
    "knowledge/_misc/A.md",
];

fn vocab() -> Vocabulary {
    Vocabulary::from_yaml_str("version: 3\n").unwrap()
}

/// One cell of the matrix.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Cell {
    path: &'static str,
    has_vocabulary: bool,
    header: String,
}

/// `(cell, VisionClaw by rules, VisionClaw by page, ontomark)` for every cell.
fn matrix() -> Vec<(Cell, bool, bool, bool)> {
    let vocab = vocab();
    let mut out = Vec::new();
    for public in PUBLIC {
        for visibility in VISIBILITY {
            let mut header = String::new();
            if let Some(p) = public {
                header.push_str(&format!("public: {p}\n"));
            }
            if let Some(v) = visibility {
                header.push_str(&format!("visibility: {v}\n"));
            }
            let map: Mapping = if header.is_empty() {
                Mapping::new()
            } else {
                serde_yaml::from_str(&header).unwrap()
            };
            for path in PATHS {
                for vocabulary in [None, Some(&vocab)] {
                    let by_rules = is_public(&map, Rules::for_path(path, vocabulary));
                    // The vault build and the page API: a page parsed under its
                    // vault root, asked with the rules its vault passes.
                    let (root, kind) = if path.starts_with("working/") {
                        ("working", vault_core::page::VaultKind::Working)
                    } else {
                        ("knowledge", vault_core::page::VaultKind::Knowledge)
                    };
                    let page =
                        parse_page(root, path, &format!("---\n{header}---\n\nBody.\n")).unwrap();
                    let by_page = page.is_public(Rules::for_page(kind, vocabulary));
                    let theirs = ontomark(&map, path, vocabulary.is_some());
                    out.push((
                        Cell {
                            path,
                            has_vocabulary: vocabulary.is_some(),
                            header: header.trim_end().replace('\n', ", "),
                        },
                        by_rules,
                        by_page,
                        theirs,
                    ));
                }
            }
        }
    }
    out
}

#[test]
fn visionclaw_publishes_exactly_what_ontomark_publishes_in_every_cell() {
    let mut differ = Vec::new();
    let mut public_cells = 0;
    for (cell, by_rules, by_page, theirs) in matrix() {
        if by_rules != theirs || by_page != theirs {
            differ.push((cell, by_rules, by_page, theirs));
        } else if theirs {
            public_cells += 1;
        }
    }
    assert!(
        differ.is_empty(),
        "(cell, by rules, by page, ontomark): {differ:#?}"
    );
    // The matrix is not vacuous: public pages exist under both rules.
    // `public: true` alone or with `visibility: public` in the 6 cells read
    // by `public` (5 unheld paths with no vocabulary, and the knowledge one
    // with a vocabulary): 2 x 6 = 12; `visibility: public` alone or with `public: true` in the
    // 4 unheld working paths with a vocabulary: 2 x 4 = 8.
    assert_eq!(public_cells, 20);
}

#[test]
fn a_held_back_folder_is_held_at_any_depth_and_only_as_a_folder() {
    let vocab = vocab();
    let map: Mapping = serde_yaml::from_str("public: true\nvisibility: public").unwrap();
    for path in [
        "working/misc/Held Scratch.md",
        "working/a/b/misc/x.md",
        "misc/x.md",
        "_misc/x.md",
        "working/_misc/x.md",
        "knowledge/misc/x.md",
    ] {
        for vocabulary in [None, Some(&vocab)] {
            let rules = Rules::for_path(path, vocabulary);
            assert_eq!(rules, Rules::HeldBack, "{path}");
            assert!(!is_public(&map, rules), "{path} {}", vocabulary.is_some());
        }
    }
    for path in [
        "working/misc.md",
        "working/miscellany/x.md",
        "working/_miscx/x.md",
        "knowledge/x.md",
    ] {
        assert!(
            is_public(&map, Rules::for_path(path, Some(&vocab))),
            "{path}"
        );
    }
}
