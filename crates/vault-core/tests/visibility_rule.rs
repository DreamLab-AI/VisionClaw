//! VisionClaw's publication rule against ontomark's, case by case.
//!
//! [`ontomark`] below is a transcription of the rule ontomark applies since
//! its 2026-12-20 fixes (`/projects/ontomark`, branch
//! `fix/estate-audit-2026-12-20`): `decide_public` behind `is_public_under`
//! and `is_public_in` in `crates/ontomark-compile/src/check/v3/state.rs`
//! (commit `36f75d8`), and `held_back` in `build/publish.rs`, which the
//! projection's `hold_back` applies to every page before it asks
//! (`ir/projection.rs`, commit `2ed9446`).
//!
//! The matrix crosses every spelling of `public` and `visibility` (absent,
//! each boolean, a YAML null, a string, each `visibility` value, an unknown
//! one) with a knowledge page, a working page and pages in held-back folders,
//! under no vocabulary, vocabulary 2 and vocabulary 3. For each cell it asks
//! [`vault_core::visibility::is_public`] with the rules
//! [`Rules::for_path`] picks, which is how the corpus sync, the ontology
//! loader and the census reach the rule, and [`Page::is_public`] with the
//! rules its vault would pass, which is how the vault build, the graph and
//! the page API reach it.

use std::collections::BTreeMap;

use serde_yaml::{Mapping, Value};
use vault_core::page::parse_page;
use vault_core::visibility::{is_public, Rules};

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
/// under vocabulary `version` (`None`: no vocabulary).
fn ontomark(map: &Mapping, path: &str, version: Option<u32>) -> bool {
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
    let needs_visibility = version.is_some_and(|v| v >= 3) && path.starts_with("working/");
    if needs_visibility {
        visibility.as_deref() == Some("public")
    } else {
        flag_true
    }
}

const PUBLIC: &[Option<&str>] = &[
    None,
    Some("true"),
    Some("false"),
    Some("~"),
    Some("'true'"),
];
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
const VERSIONS: &[Option<u32>] = &[None, Some(2), Some(3)];

/// One cell of the matrix.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Cell {
    path: &'static str,
    version: Option<u32>,
    header: String,
}

/// `(cell, VisionClaw by rules, VisionClaw by page, ontomark)` for every cell.
fn matrix() -> Vec<(Cell, bool, bool, bool)> {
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
                for version in VERSIONS {
                    let by_rules = is_public(&map, Rules::for_path(path, *version));
                    // The vault build and the page API: a page parsed under its
                    // vault root, asked with the rules its vault passes.
                    let (root, kind) = if path.starts_with("working/") {
                        ("working", vault_core::page::VaultKind::Working)
                    } else {
                        ("knowledge", vault_core::page::VaultKind::Knowledge)
                    };
                    let page = parse_page(root, path, &format!("---\n{header}---\n\nBody.\n"))
                        .unwrap();
                    let by_page = page.is_public(Rules::for_page(kind, *version));
                    let theirs = ontomark(&map, path, *version);
                    out.push((
                        Cell {
                            path,
                            version: *version,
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

/// Why a cell differs, as far as the rule as it stands explains it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Gap {
    /// A page in a held-back folder that its header publishes: VisionClaw's
    /// rule has no location, and `page::is_unpublished` covers only a
    /// top-level `_misc`.
    HeldBackFolder,
    /// `Rules::PublicFlag` (every knowledge page, every page without
    /// vocabulary 3) ignores `visibility`, so `public: true` publishes a page
    /// whose `visibility` says `shared`, `private`, an unknown value or null.
    VisibilityIgnored,
    /// `Rules::Visibility` reads a `public` that is null or a string as
    /// absent, so `visibility: public` still publishes the page.
    UnreadablePublicIgnored,
}

/// `ours` is VisionClaw's answer: a held-back page is a gap exactly when its
/// header alone would publish it.
fn classify(cell: &Cell, ours: bool) -> Option<Gap> {
    let v3_working = cell.version == Some(3) && cell.path.starts_with("working/");
    let h = cell.header.as_str();
    if ontomark_held_back(cell.path) {
        return ours.then_some(Gap::HeldBackFolder);
    }
    if !v3_working && h.starts_with("public: true, visibility:") && !h.ends_with("visibility: public")
    {
        return Some(Gap::VisibilityIgnored);
    }
    if v3_working
        && (h == "public: ~, visibility: public" || h == "public: 'true', visibility: public")
    {
        return Some(Gap::UnreadablePublicIgnored);
    }
    None
}

#[test]
fn the_rule_as_it_stands_differs_from_ontomark_in_three_named_ways() {
    let mut by_gap: BTreeMap<Gap, Vec<Cell>> = BTreeMap::new();
    let mut unexplained = Vec::new();
    let mut compared = 0;
    for (cell, by_rules, by_page, theirs) in matrix() {
        compared += 1;
        assert_eq!(by_rules, by_page, "{cell:?}: the two ways in disagree");
        match (by_rules == theirs, classify(&cell, by_rules)) {
            (true, None) => {}
            (false, Some(gap)) => {
                // Every gap runs one way: VisionClaw publishes, ontomark does not.
                assert!(by_rules && !theirs, "{cell:?}");
                by_gap.entry(gap).or_default().push(cell);
            }
            (same, gap) => unexplained.push((cell, same, gap)),
        }
    }
    assert_eq!(compared, PUBLIC.len() * VISIBILITY.len() * PATHS.len() * VERSIONS.len());
    assert!(unexplained.is_empty(), "{unexplained:#?}");
    let counts: BTreeMap<Gap, usize> = by_gap.iter().map(|(g, c)| (*g, c.len())).collect();
    // Held back: 5 held paths. Under `public` rules (both knowledge paths at
    // 3 versions, the three working paths at 2) the 6 headers with
    // `public: true` publish: 12 x 6 = 72; under `visibility` rules (the three
    // working paths at version 3) the 4 headers with `visibility: public` and
    // no `public: false`: 3 x 4 = 12. 84 in all.
    // Visibility ignored: 4 headers (`public: true` with `visibility` shared,
    // private, world or null) x 11 cells under `public` rules = 44.
    // Unreadable public ignored: 2 headers x 4 working paths at version 3 = 8.
    assert_eq!(
        counts,
        BTreeMap::from([
            (Gap::HeldBackFolder, 84),
            (Gap::VisibilityIgnored, 44),
            (Gap::UnreadablePublicIgnored, 8),
        ]),
        "{by_gap:#?}"
    );
}
