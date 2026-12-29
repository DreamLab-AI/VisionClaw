//! Name folding: a port of `norm` and the allow-list of the corpus
//! repository's `scripts/ontology-hygiene/collision_lint.py`, the rule
//! ADR-2278 calls the stricter one, plus the reader for the reviewed merges.
//!
//! [`norm`] lowercases, folds a fixed list of UK and US spellings, keeps the
//! ASCII letter and digit runs, makes the last one singular and joins them.
//! Parity with the Python is checked by `tests/parity.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::OnceLock;

use regex::Regex;
use serde::Deserialize;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// Spelling folds, applied in this order.
const UK_US: &[(&str, &str)] = &[
    // The Python anchors these two with `\b`. The boundary is written here as
    // "end, or a character Python does not count as part of a word", and kept.
    (
        r"is(ed|ing|ation|ations|e|es|er|ers)($|[^\p{L}\p{N}_])",
        "iz${1}${2}",
    ),
    (r"ys(ed|ing|e|es|er|ers)($|[^\p{L}\p{N}_])", "yz${1}${2}"),
    ("our", "or"),
    ("centre", "center"),
    ("metre", "meter"),
    ("programme", "program"),
    ("catalogue", "catalog"),
    ("modelling", "modeling"),
    ("labelling", "labeling"),
    ("defence", "defense"),
    ("licence", "license"),
    ("analogue", "analog"),
    ("grey", "gray"),
    ("behaviour", "behavior"),
];

struct Rules {
    spelling: Vec<(Regex, &'static str)>,
    word: Regex,
    keep: Regex,
    es: Regex,
    allow: Regex,
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    let compile = |p: &str| Regex::new(p).expect("fixed pattern compiles");
    RULES.get_or_init(|| Rules {
        spelling: UK_US.iter().map(|(p, r)| (compile(p), *r)).collect(),
        word: compile("[a-z0-9]+"),
        keep: compile("(ss|us|is|ics|sis|xis|ous|ws)$"),
        es: compile("(ches|shes|xes|sses|zes)$"),
        allow: compile(r"^\s*-\s*\[(.+?)\s*,\s*(.+?)\]\s*(#.*)?$"),
    })
}

/// Fold a plural ASCII head noun, leaving `-ss`, `-us`, `-is`, `-ics` and
/// `-ws` words alone.
fn singular(word: &str) -> String {
    let r = rules();
    if word.len() < 4 || r.keep.is_match(word) {
        return word.to_owned();
    }
    if let Some(stem) = word.strip_suffix("ies") {
        return format!("{stem}y");
    }
    if r.es.is_match(word) {
        return word[..word.len() - 2].to_owned();
    }
    word.strip_suffix('s').unwrap_or(word).to_owned()
}

/// The key under which two names count as the same name.
///
/// ```
/// use coanalysis::names::norm;
/// assert_eq!(norm("Optimised Widget-Centres"), norm("optimized widget center"));
/// ```
#[must_use]
pub fn norm(name: &str) -> String {
    let r = rules();
    let mut folded = name.to_lowercase();
    for (pattern, replacement) in &r.spelling {
        folded = pattern.replace_all(&folded, *replacement).into_owned();
    }
    let mut words: Vec<String> = r
        .word
        .find_iter(&folded)
        .map(|m| m.as_str().to_owned())
        .collect();
    if let Some(last) = words.last_mut() {
        *last = singular(last);
    }
    words.concat()
}

/// The spelling and plural folds on one lower-case `[a-z0-9]+` run.
fn fold_token(token: &str) -> String {
    let mut folded = token.to_owned();
    for (pattern, replacement) in &rules().spelling {
        if let std::borrow::Cow::Owned(changed) = pattern.replace_all(&folded, *replacement) {
            folded = changed;
        }
    }
    singular(&folded)
}

/// The folded tokens of a text (`PROTOCOL.md` section 3): NFKD, combining marks
/// dropped, lower case, `[a-z0-9]+` runs, then the spelling and plural folds on
/// **every** token. [`norm`] folds only the last word's plural and does not
/// decompose characters.
///
/// ```
/// use coanalysis::names::fold_tokens;
/// assert_eq!(fold_tokens("Café Colours & Widgets"), ["cafe", "color", "widget"]);
/// ```
#[must_use]
pub fn fold_tokens(text: &str) -> Vec<String> {
    let plain: String = text
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect();
    rules()
        .word
        .find_iter(&plain)
        .map(|m| fold_token(m.as_str()))
        .collect()
}

/// [`fold_tokens`] with the bytes of `text` that each token comes from.
///
/// Each character is decomposed alone. That gives the same characters in the
/// same order as decomposing the whole text, because the reordering of NFKD
/// moves combining marks only, and those are dropped.
///
/// ```
/// use coanalysis::names::fold_tokens_at;
/// assert_eq!(fold_tokens_at("— Cafés"), [(4..10, "cafe".to_owned())]);
/// ```
#[must_use]
pub fn fold_tokens_at(text: &str) -> Vec<(Range<usize>, String)> {
    let mut plain = String::with_capacity(text.len());
    // For each byte of `plain`, the character of `text` it comes from.
    let mut origin: Vec<Range<usize>> = Vec::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        for folded in std::iter::once(c)
            .nfkd()
            .filter(|c| !is_combining_mark(*c))
            .flat_map(char::to_lowercase)
        {
            plain.push(folded);
            origin.resize(plain.len(), at..at + c.len_utf8());
        }
    }
    rules()
        .word
        .find_iter(&plain)
        .map(|m| {
            let source = origin[m.start()].start..origin[m.end() - 1].end;
            (source, fold_token(m.as_str()))
        })
        .collect()
}

/// An unordered pair of titles, smaller first.
pub type TitlePair = (String, String);

/// Order two titles into a [`TitlePair`].
#[must_use]
pub fn title_pair(a: &str, b: &str) -> TitlePair {
    if a <= b {
        (a.to_owned(), b.to_owned())
    } else {
        (b.to_owned(), a.to_owned())
    }
}

/// Read the reviewed homonyms from the text of
/// `ontology/collision-allowlist.yaml`, line by line as the lint does.
#[must_use]
pub fn load_allow(text: &str) -> BTreeSet<TitlePair> {
    let unquote = |s: &str| s.trim().trim_matches(['\'', '"']).to_owned();
    text.lines()
        .filter_map(|line| rules().allow.captures(line))
        .map(|c| title_pair(&unquote(&c[1]), &unquote(&c[2])))
        .collect()
}

/// `true` when any two of `titles` are a reviewed homonym pair.
#[must_use]
pub fn any_allowed(allow: &BTreeSet<TitlePair>, titles: &BTreeSet<&str>) -> bool {
    let titles: Vec<&str> = titles.iter().copied().collect();
    titles.iter().enumerate().any(|(i, a)| {
        titles[i + 1..]
            .iter()
            .any(|b| allow.contains(&title_pair(a, b)))
    })
}

/// One reviewed decision of `ontology/collision-decisions.yaml`.
#[derive(Debug, Clone, Deserialize)]
pub struct Decision {
    /// `merge`, `remove-alias`, `rename`, `allow` or `reverted`.
    pub action: String,
    /// How a merge was applied.
    #[serde(default)]
    pub mode: Option<String>,
    /// The page a merge kept.
    #[serde(default)]
    pub winner: Option<String>,
    /// The page a merge folded in.
    #[serde(default)]
    pub loser: Option<String>,
}

/// Read `ontology/collision-decisions.yaml`.
///
/// # Errors
/// When the text is not a mapping with a `decisions` list whose entries each
/// carry an `action`.
pub fn load_decisions(text: &str) -> Result<Vec<Decision>, serde_yaml::Error> {
    #[derive(Deserialize)]
    struct File {
        decisions: Vec<Decision>,
    }
    Ok(serde_yaml::from_str::<File>(text)?.decisions)
}

/// What the lint itself reports for title and alias collisions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LintVerdict {
    /// Unreviewed groups of titles sharing a folded key.
    pub title_variants: Vec<BTreeSet<String>>,
    /// Unreviewed names, compared apart from case only, owned by two or more
    /// titles.
    pub alias_collisions: Vec<(String, BTreeSet<String>)>,
}

/// The lint's two collision rules over `(file stem, aliases)` pairs.
#[must_use]
pub fn lint_verdict<'a>(
    pages: impl IntoIterator<Item = (&'a str, &'a [String])>,
    allow: &BTreeSet<TitlePair>,
) -> LintVerdict {
    let mut groups: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut owners: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for (title, aliases) in pages {
        groups.entry(norm(title)).or_default().push(title);
        for name in std::iter::once(title).chain(aliases.iter().map(String::as_str)) {
            owners.entry(name.to_lowercase()).or_default().insert(title);
        }
    }
    let mut verdict = LintVerdict::default();
    for titles in groups.values().filter(|t| t.len() > 1) {
        let set: BTreeSet<&str> = titles.iter().copied().collect();
        if titles.len() == 2 && any_allowed(allow, &set) {
            continue;
        }
        verdict
            .title_variants
            .push(set.iter().map(|s| (*s).to_owned()).collect());
    }
    for (name, set) in owners {
        if set.len() > 1 && !any_allowed(allow, &set) {
            let set = set.iter().map(|s| (*s).to_owned()).collect();
            verdict.alias_collisions.push((name, set));
        }
    }
    verdict
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_case_punctuation_spelling_and_plural() {
        for (a, b) in [
            ("Zorb-Catalogues", "zorb catalog"),
            ("QuuxBehaviour", "quux behavior"),
            ("Blorp Policies", "blorp policy"),
            ("Frob Boxes", "frob box"),
            ("Organised Snarf", "organized snarf"),
        ] {
            assert_eq!(norm(a), norm(b), "{a} / {b}");
        }
    }

    #[test]
    fn keeps_words_the_lint_keeps() {
        assert_eq!(norm("Zorbics"), "zorbics");
        assert_eq!(norm("Quux Glass"), "quuxglass");
        assert_eq!(norm("gas"), "gas");
        // "ise" inside a longer word is not at a boundary.
        assert_eq!(norm("wisent"), "wisent");
        // Only the last word is made singular.
        assert_eq!(norm("Frogs Ponds"), "frogspond");
    }

    #[test]
    fn fold_tokens_folds_every_token_and_decomposes() {
        // `norm` keeps the first plural and drops the accented letter.
        assert_eq!(norm("Frogs Ponds"), "frogspond");
        assert_eq!(fold_tokens("Frogs Ponds"), ["frog", "pond"]);
        assert_eq!(norm("Zörb"), "zrb");
        assert_eq!(fold_tokens("Zörb"), ["zorb"]);
        assert_eq!(
            fold_tokens("Zo\u{308}rb \u{fb01}ns x²"),
            ["zorb", "fin", "x2"]
        );
        assert_eq!(
            fold_tokens("organised analysed behaviours, Policies' glass: a B"),
            [
                "organized",
                "analyzed",
                "behavior",
                "policy",
                "glass",
                "a",
                "b"
            ]
        );
        assert!(fold_tokens("— …").is_empty());
    }

    #[test]
    fn tokens_with_places_are_the_same_tokens() {
        for text in [
            "Zo\u{308}rb \u{fb01}ns x² — ½ Policies' GLASS: a B",
            "İstanbul e\u{327}\u{301}e\u{301}\u{327} ǆ ㎏s 한글 Ⅷ",
            "",
        ] {
            let placed = fold_tokens_at(text);
            let tokens: Vec<&String> = placed.iter().map(|(_, token)| token).collect();
            assert_eq!(tokens, fold_tokens(text).iter().collect::<Vec<_>>());
            for (range, _) in &placed {
                assert!(text.get(range.clone()).is_some(), "{range:?} cuts a letter");
            }
        }
        assert_eq!(fold_tokens_at("a Zörbs!")[1], (2..8, "zorb".to_owned()));
    }

    #[test]
    fn allow_list_lines_are_read_as_the_lint_reads_them() {
        let allow = load_allow("allow:\n- [Zorb, 'Zorbs']  # invented\n- not a pair\n");
        assert_eq!(allow.len(), 1);
        assert!(allow.contains(&title_pair("Zorbs", "Zorb")));
    }

    #[test]
    fn lint_reports_unreviewed_groups_only() {
        let none: Vec<String> = Vec::new();
        let alias = ["Frob".to_owned()];
        let pages = [
            ("Zorb", &none[..]),
            ("Zorbs", &none[..]),
            ("Frob", &none[..]),
            ("Quux", &alias[..]),
        ];
        let verdict = lint_verdict(pages, &BTreeSet::new());
        assert_eq!(verdict.title_variants.len(), 1);
        assert_eq!(verdict.alias_collisions.len(), 1);
        let allow = load_allow("- [Zorb, Zorbs]\n- [Frob, Quux]\n");
        assert_eq!(lint_verdict(pages, &allow), LintVerdict::default());
    }

    #[test]
    fn decisions_are_read() {
        let d = load_decisions(
            "decisions:\n- {action: merge, winner: Zorb, loser: Zorbs, mode: append, why: x}\n",
        )
        .unwrap();
        assert_eq!(d[0].action, "merge");
        assert_eq!(d[0].loser.as_deref(), Some("Zorbs"));
    }
}
