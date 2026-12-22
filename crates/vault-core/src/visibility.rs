//! Page visibility: which key decides, and when (ADR-VG-012 §5, ruling B9).
//!
//! Two keys state publication. A knowledge page says `public: true`. A working
//! page says `visibility: public` (`private`, `shared` or `public`, default
//! `shared`). A corpus that supplies no vocabulary has no such distinction and
//! publishes every page by `public: true`. The publisher and the gate (ontomark
//! `is_public_under`) decide by the vault, whether there is a vocabulary, and
//! the page's folder, so this reader must too, or
//! `VisionClaw` would serve on the anonymous wire a page ontomark keeps
//! private. [`Rules`] carries that choice and every caller passes one; there
//! is no context-free reading.
//!
//! The rule **fails closed on every vocabulary** (2026-12-20, agreeing with
//! ontomark's `decide_public`): a page is public only if no field and no
//! held-back folder says otherwise.
//!
//! - `public`, when present, must be the YAML boolean `true`; `false`, null, a
//!   string or anything else makes the page not public.
//! - `visibility`, when present, must be `public`; `shared`, `private`, null or
//!   an unknown value makes the page not public. This holds on knowledge pages
//!   too.
//! - A page whose path may not be published
//!   ([`crate::page::is_publishable_path`]) is never public, whatever its
//!   header says ([`Rules::HeldBack`]): a `misc` or `_misc` folder at any
//!   depth, a hidden file or folder, or a top-level `templates`, `bases`,
//!   `assets` or `journals`.
//! - The two fields must be written plainly. A tagged value (`!!str public`,
//!   `!!bool true`) does not publish, although `serde_yaml` resolves the tag
//!   and hands over a plain string or boolean. The mapping cannot show the
//!   tag, so a caller with the page's text also asks [`source_is_public`],
//!   which reads the fields with `ontomark-parse`, as ontomark does.
//!
//! ontomark's own table of cases runs against this rule in
//! `tests/ontomark_visibility.rs`.
//!
//! Then the key the rules name must say public:
//!
//! | rules | the page is public when, besides the above |
//! |---|---|
//! | [`Rules::PublicFlag`] (every knowledge page; every page of a source with no vocabulary) | `public: true` |
//! | [`Rules::Visibility`] (a working page) | `visibility: public`; `public: true` alone is an unmigrated page and is not public |
//! | [`Rules::HeldBack`] (a page whose path may not be published) | never |
//!
//! Two readable keys that disagree are reported as [`Problem::Conflict`], an
//! unreadable value as [`Problem::InvalidPublic`] or
//! [`Problem::InvalidVisibility`]; a key written with no value (YAML null) is
//! not public and is not reported. The problems do not depend on the rules.
//!
//! ```
//! use vault_core::visibility::{is_public, Rules};
//!
//! let knowledge: serde_yaml::Mapping = serde_yaml::from_str("public: true").unwrap();
//! let working: serde_yaml::Mapping = serde_yaml::from_str("visibility: public").unwrap();
//! assert!(is_public(&knowledge, Rules::PublicFlag));
//! assert!(is_public(&working, Rules::Visibility));
//! // `visibility: public` alone does not publish a knowledge page ...
//! assert!(!is_public(&working, Rules::PublicFlag));
//! // ... and any field that says otherwise keeps the page private.
//! let diary: serde_yaml::Mapping =
//!     serde_yaml::from_str("public: true\nvisibility: private").unwrap();
//! assert!(!is_public(&diary, Rules::PublicFlag));
//! // A held-back folder keeps the page private whatever it says.
//! assert!(!is_public(&working, Rules::for_path("working/misc/Held Scratch.md", None)));
//! ```

use serde_yaml::{Mapping, Value};

use crate::page::VaultKind;
use crate::vocabulary::Vocabulary;

/// Which key decides a page's publication (see the module table).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rules {
    /// `public: true` decides; a `visibility` that is not `public` vetoes.
    PublicFlag,
    /// `visibility: public` decides; a `public` that is not `true` vetoes.
    Visibility,
    /// The page's path may not be published: nothing publishes it.
    HeldBack,
}

impl Rules {
    /// The rules for a page of `kind`, as ontomark's `is_public_in` decides
    /// them: `visibility` for a working page, `public` for a knowledge page.
    /// `vocabulary` is `None` when the source supplies none, and then `public`
    /// decides every page.
    ///
    /// These are a vault's rules, before any page's folder is known; a caller
    /// with a page applies [`Rules::at`] (as [`crate::page::Page::is_public`]
    /// does), or starts from [`Rules::for_path`].
    #[must_use]
    pub fn for_page(kind: VaultKind, vocabulary: Option<&Vocabulary>) -> Self {
        match (kind, vocabulary) {
            (VaultKind::Working, Some(_)) => Self::Visibility,
            _ => Self::PublicFlag,
        }
    }

    /// The rules for a page identified by its repository path
    /// (`knowledge/A.md`, `working/A.md`) or, for a knowledge page, its
    /// vault-relative path: only a page under `working/` is a working page,
    /// and the rest of the path goes through [`Rules::at`].
    #[must_use]
    pub fn for_path(path: &str, vocabulary: Option<&Vocabulary>) -> Self {
        let (kind, rel) = split_vault(path);
        Self::for_page(kind, vocabulary).at(rel)
    }

    /// [`Rules::for_path`] for a caller that cannot load the vault's
    /// vocabulary: a working page is held to `visibility: public`, as it is
    /// in every vault that has one.
    #[must_use]
    pub fn strictest_for_path(path: &str) -> Self {
        let (kind, rel) = split_vault(path);
        match kind {
            VaultKind::Working => Self::Visibility,
            VaultKind::Knowledge => Self::PublicFlag,
        }
        .at(rel)
    }

    /// These rules for the page at `path`, relative to its **vault's** root:
    /// [`Rules::HeldBack`] when the path may not be published
    /// ([`crate::page::is_publishable_path`]), otherwise unchanged.
    #[must_use]
    pub fn at(self, path: impl AsRef<std::path::Path>) -> Self {
        if crate::page::is_publishable_path(path) {
            self
        } else {
            Self::HeldBack
        }
    }
}

/// The vault a repository path names, and the rest of the path. Only a page
/// under `working/` is a working page.
fn split_vault(path: &str) -> (VaultKind, &str) {
    let path = path.trim_start_matches("./").trim_start_matches('/');
    path.strip_prefix("working/").map_or_else(
        || {
            (
                VaultKind::Knowledge,
                path.strip_prefix("knowledge/").unwrap_or(path),
            )
        },
        |rel| (VaultKind::Working, rel),
    )
}

/// A page's visibility (ADR-VG-012 §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Visibility {
    /// Never leaves the owner's store. Not supported by any store yet.
    Private,
    /// Readable inside the estate, never published. The default.
    Shared,
    /// Published, and part of the public half of the knowledge graph.
    Public,
}

impl Visibility {
    /// The frontmatter spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Shared => "shared",
            Self::Public => "public",
        }
    }

    /// Parse the exact frontmatter spelling; `None` for anything else.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "private" => Some(Self::Private),
            "shared" => Some(Self::Shared),
            "public" => Some(Self::Public),
            _ => None,
        }
    }
}

/// Which key carried the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// `visibility:` (vocabulary 3).
    Visibility,
    /// `public:`.
    LegacyPublic,
    /// Neither key; the default applies.
    Default,
}

/// Why a header could not be read cleanly. The page is not public either way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// `visibility` is not `private`, `shared` or `public` (the text as written).
    InvalidVisibility(String),
    /// `public` is present and is not a YAML boolean (the text as written).
    InvalidPublic(String),
    /// Both keys are present and disagree.
    Conflict,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVisibility(v) => {
                write!(f, "`visibility: {v}` is not private, shared or public")
            }
            Self::InvalidPublic(v) => write!(f, "`public: {v}` is not a YAML boolean"),
            Self::Conflict => f.write_str("`public` and `visibility` disagree"),
        }
    }
}

/// The reading of one header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The effective visibility; [`Visibility::Shared`] when nothing says more.
    pub visibility: Visibility,
    /// The one publication answer: `true` only for an affirmative, consistent
    /// `public: true` or `visibility: public`.
    pub public: bool,
    /// The key the answer came from.
    pub form: Form,
    /// `public: false` was written explicitly (as opposed to absent). The
    /// class-marker interaction of ADR-2014 turns on the difference; the
    /// `visibility: shared|private` spelling counts the same way.
    pub declared_not_public: bool,
    /// Why the header is not clean, if it is not.
    pub problem: Option<Problem>,
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => format!("{other:?}"),
    }
}

/// Read the visibility of a page from its frontmatter mapping under `rules`.
///
/// This is the one place the mapping's answer is decided; [`is_public`],
/// [`crate::page::Page::is_public`] and every caller in `VisionClaw` read it
/// from here. A caller that holds the page's text must also ask
/// [`source_is_public`]: the mapping no longer shows a value's tag.
#[must_use]
pub fn read(map: &Mapping, rules: Rules) -> Reading {
    let get = |k: &str| map.get(Value::String(k.to_owned()));
    let (vis, legacy) = (get("visibility"), get("public"));

    // `public`: a real YAML boolean, never the string "true" (§FLAG).
    let (legacy_bool, legacy_problem) = match legacy {
        Some(Value::Bool(b)) => (Some(*b), None),
        Some(Value::Null) | None => (None, None),
        Some(other) => (None, Some(Problem::InvalidPublic(text_of(other)))),
    };
    // `visibility`: the exact spelling, or a problem.
    let (vis_parsed, vis_problem) = match vis {
        Some(Value::String(s)) => match Visibility::parse(s) {
            Some(v) => (Some(v), None),
            None => (None, Some(Problem::InvalidVisibility(s.clone()))),
        },
        Some(Value::Null) | None => (None, None),
        Some(other) => (None, Some(Problem::InvalidVisibility(text_of(other)))),
    };
    let conflict = matches!((vis_parsed, legacy_bool),
        (Some(v), Some(b)) if (v == Visibility::Public) != b);
    let problem = vis_problem
        .or(legacy_problem)
        .or(conflict.then_some(Problem::Conflict));

    // Fails closed on every vocabulary: a key that is present and does not
    // say public (including a null or unreadable one) vetoes, whatever the
    // rules; then the key the rules name must say public.
    let vetoed = (legacy.is_some() && legacy_bool != Some(true))
        || (vis.is_some() && vis_parsed != Some(Visibility::Public));
    let public = !vetoed
        && match rules {
            Rules::PublicFlag => legacy_bool == Some(true),
            Rules::Visibility => vis_parsed == Some(Visibility::Public),
            Rules::HeldBack => false,
        };
    let declared_not_public = legacy_bool == Some(false)
        || matches!(vis_parsed, Some(Visibility::Shared | Visibility::Private));
    Reading {
        visibility: if public {
            Visibility::Public
        } else {
            vis_parsed
                .filter(|v| *v != Visibility::Public)
                .unwrap_or(Visibility::Shared)
        },
        public,
        form: if vis.is_some_and(|v| !v.is_null()) {
            Form::Visibility
        } else if legacy_bool.is_some() {
            Form::LegacyPublic
        } else {
            Form::Default
        },
        declared_not_public,
        problem,
    }
}

/// `true` when the page is public under `rules` ([`read`]'s answer). The
/// knowledge-graph gate, the corpus history, the page API, the publisher-facing
/// predicates and the publication census all reach the rule through [`read`],
/// this or [`crate::page::Page::is_public`]; a caller with the page's path
/// passes [`Rules::for_path`] or [`Rules::at`] so a held-back folder counts.
///
/// The mapping alone cannot show that a value was tagged; see
/// [`source_is_public`].
#[must_use]
pub fn is_public(map: &Mapping, rules: Rules) -> bool {
    read(map, rules).public
}

/// `true` when the page's text, read by `ontomark-parse`, says public under
/// `rules`: the second of the two readings a public page must pass, as in
/// ontomark's `decide_public`. That reader refuses a tagged value, an anchor
/// or a repeated key where `serde_yaml` resolves it, so a page the two read
/// differently is not public. `text` is the whole page, frontmatter and body.
///
/// ```
/// use vault_core::visibility::{source_is_public, Rules};
/// assert!(source_is_public("---\npublic: true\n---\n", Rules::PublicFlag));
/// assert!(!source_is_public("---\npublic: !!bool true\n---\n", Rules::PublicFlag));
/// ```
#[must_use]
pub fn source_is_public(text: &str, rules: Rules) -> bool {
    use ontomark_parse::Value as Source;
    let doc = ontomark_parse::Document::parse(text);
    let flag = doc.value("public").map(|v| matches!(v, Source::Bool(true)));
    let stated = doc
        .value("visibility")
        .map(|v| matches!(v, Source::String(s) if s == "public"));
    if flag == Some(false) || stated == Some(false) {
        return false;
    }
    match rules {
        Rules::PublicFlag => flag == Some(true),
        Rules::Visibility => stated == Some(true),
        Rules::HeldBack => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(yaml: &str, rules: Rules) -> Reading {
        read(&serde_yaml::from_str::<Mapping>(yaml).unwrap(), rules)
    }
    const FLAG: Rules = Rules::PublicFlag;
    const VIS: Rules = Rules::Visibility;

    #[test]
    fn the_rules_follow_the_vault_and_whether_there_is_a_vocabulary() {
        use VaultKind::{Knowledge, Working};
        let vocab = Vocabulary::from_yaml_str("version: 3\n").unwrap();
        let some = Some(&vocab);
        assert_eq!(Rules::for_page(Working, some), VIS);
        assert_eq!(Rules::for_page(Working, None), FLAG);
        assert_eq!(Rules::for_page(Knowledge, some), FLAG);
        assert_eq!(Rules::for_path("working/A.md", some), VIS);
        assert_eq!(Rules::for_path("./working/A.md", some), VIS);
        assert_eq!(Rules::for_path("knowledge/A.md", some), FLAG);
        assert_eq!(Rules::for_path("A.md", some), FLAG);
        assert_eq!(Rules::for_path("working/A.md", None), FLAG);
        for path in [
            "working/A.md",
            "./working/A.md",
            "knowledge/A.md",
            "A.md",
            "working/misc/A.md",
        ] {
            assert_eq!(Rules::strictest_for_path(path), Rules::for_path(path, some));
        }
    }

    #[test]
    fn the_public_flag_decides_and_any_other_field_vetoes() {
        // ontomark's `decide_public` since 2026-12-20: a page is public only
        // if no field says otherwise, on every vocabulary.
        for (y, public, problem) in [
            ("public: true", true, None),
            ("public: true\nvisibility: public", true, None),
            ("public: false", false, None),
            ("type: Note", false, None),
            ("visibility: public", false, None),
            (
                "public: false\nvisibility: public",
                false,
                Some(Problem::Conflict),
            ),
            // The "Private Diary" of ontomark's adversarial bundle.
            (
                "public: true\nvisibility: private",
                false,
                Some(Problem::Conflict),
            ),
            (
                "public: true\nvisibility: shared",
                false,
                Some(Problem::Conflict),
            ),
            (
                "visibility: world\npublic: true",
                false,
                Some(Problem::InvalidVisibility("world".into())),
            ),
            ("public: true\nvisibility:", false, None),
        ] {
            let x = r(y, FLAG);
            assert_eq!(x.public, public, "{y}");
            assert_eq!(x.problem, problem, "{y}");
        }
        let x = r("public: 'true'", FLAG);
        assert!(!x.public);
        assert!(matches!(x.problem, Some(Problem::InvalidPublic(_))));
    }

    #[test]
    fn visibility_decides_and_a_conflict_fails_closed() {
        for (y, public, conflict) in [
            ("visibility: public", true, false),
            ("public: true\nvisibility: public", true, false),
            ("visibility: shared", false, false),
            ("visibility: private", false, false),
            ("public: false\nvisibility: shared", false, false),
            // Contradictions are not public, and say so.
            ("public: false\nvisibility: public", false, true),
            ("public: true\nvisibility: shared", false, true),
            ("public: true\nvisibility: private", false, true),
            // A working page that never says `visibility` is not public.
            ("public: true", false, false),
            ("type: Note", false, false),
            // A `public` with no value or a string value vetoes too.
            ("public:\nvisibility: public", false, false),
            ("public: 'true'\nvisibility: public", false, false),
        ] {
            let x = r(y, VIS);
            assert_eq!(x.public, public, "{y}");
            assert_eq!(x.problem == Some(Problem::Conflict), conflict, "{y}");
        }
    }

    #[test]
    fn a_held_back_folder_is_never_public_and_its_header_is_still_read() {
        let held = Rules::for_path("working/misc/Held Scratch.md", None);
        assert_eq!(held, Rules::HeldBack);
        assert_eq!(
            Rules::for_path("knowledge/_misc/A.md", None),
            Rules::HeldBack
        );
        assert_eq!(Rules::Visibility.at("misc/A.md"), Rules::HeldBack);
        assert_eq!(Rules::Visibility.at("notes/A.md"), Rules::Visibility);
        let x = r("public: true\nvisibility: public", held);
        assert!(!x.public);
        assert_eq!(x.visibility, Visibility::Shared);
        assert_eq!(x.problem, None);
        assert_eq!(
            r("public: true\nvisibility: shared", held).problem,
            Some(Problem::Conflict),
            "a held page's header problems are still reported"
        );
    }

    #[test]
    fn anything_unreadable_is_not_public_and_is_reported() {
        for y in [
            "visibility: Public",
            "visibility: world",
            "visibility: true",
            "visibility: 1",
            "public: true\nvisibility: world",
        ] {
            let x = r(y, VIS);
            assert!(!x.public, "{y}");
            assert!(
                matches!(x.problem, Some(Problem::InvalidVisibility(_))),
                "{y}"
            );
        }
        for y in ["public: 'true'", "public: yes please", "public: 1"] {
            let x = r(y, FLAG);
            assert!(!x.public, "{y}");
            assert!(matches!(x.problem, Some(Problem::InvalidPublic(_))), "{y}");
        }
    }

    #[test]
    fn private_and_shared_are_not_public() {
        assert_eq!(
            r("visibility: private", VIS).visibility,
            Visibility::Private
        );
        assert_eq!(r("type: Note", VIS).visibility, Visibility::Shared);
        assert_eq!(r("type: Note", FLAG).visibility, Visibility::Shared);
    }

    #[test]
    fn explicit_false_is_distinct_from_absent() {
        assert!(r("public: false", FLAG).declared_not_public);
        assert!(!r("type: Note", FLAG).declared_not_public);
        assert!(!r("public: true", FLAG).declared_not_public);
        // `visibility: shared` is the same declaration under every vocabulary,
        // now that it vetoes publication on every vocabulary.
        assert!(r("visibility: shared", FLAG).declared_not_public);
        assert!(r("visibility: shared", VIS).declared_not_public);
    }

    #[test]
    fn the_form_names_the_key_that_answered() {
        assert_eq!(r("public: true", FLAG).form, Form::LegacyPublic);
        assert_eq!(r("visibility: public", VIS).form, Form::Visibility);
        assert_eq!(r("type: Note", VIS).form, Form::Default);
    }
}
