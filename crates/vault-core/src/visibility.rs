//! Page visibility: which key decides, and when (ADR-VG-012 §5, ruling B9).
//!
//! Two spellings state the same fact. Vocabulary 2 publishes a page with
//! `public: true`. Vocabulary 3 states it as `visibility: public` (`private`,
//! `shared` or `public`, default `shared`), **on working pages only**. The
//! publisher and the gate (ontomark `is_public_under`) decide by the vault, the
//! vocabulary version and the page's folder, so this reader must too, or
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
//!   an unknown value makes the page not public. This holds under vocabulary 2
//!   and on knowledge pages too.
//! - A page in a held-back folder ([`crate::page::is_held_back`]: `misc` or
//!   `_misc` at any depth) is never public, whatever its header says
//!   ([`Rules::HeldBack`]).
//!
//! Then the key the rules name must say public:
//!
//! | rules | the page is public when, besides the above |
//! |---|---|
//! | [`Rules::PublicFlag`] (every knowledge page, any vocabulary; every page under vocabulary 2; a source with no vocabulary) | `public: true` |
//! | [`Rules::Visibility`] (a working page under vocabulary 3 or later) | `visibility: public`; `public: true` alone is an unmigrated page and is not public |
//! | [`Rules::HeldBack`] (a page in a held-back folder) | never |
//!
//! Two readable keys that disagree are reported as [`Problem::Conflict`], an
//! unreadable value as [`Problem::InvalidPublic`] or
//! [`Problem::InvalidVisibility`]; a key written with no value (YAML null) is
//! not public and is not reported. The problems do not depend on the rules.
//!
//! ```
//! use vault_core::visibility::{is_public, Rules};
//!
//! let v2: serde_yaml::Mapping = serde_yaml::from_str("public: true").unwrap();
//! let v3: serde_yaml::Mapping = serde_yaml::from_str("visibility: public").unwrap();
//! assert!(is_public(&v2, Rules::PublicFlag));
//! assert!(is_public(&v3, Rules::Visibility));
//! // `visibility: public` alone does not publish under vocabulary 2 ...
//! assert!(!is_public(&v3, Rules::PublicFlag));
//! // ... and any field that says otherwise keeps the page private.
//! let diary: serde_yaml::Mapping =
//!     serde_yaml::from_str("public: true\nvisibility: private").unwrap();
//! assert!(!is_public(&diary, Rules::PublicFlag));
//! // A held-back folder keeps the page private whatever it says.
//! assert!(!is_public(&v3, Rules::for_path("working/misc/Held Scratch.md", Some(3))));
//! ```

use serde_yaml::{Mapping, Value};

use crate::page::VaultKind;

/// The first vocabulary version that reads `visibility` on working pages.
pub const VISIBILITY_FROM_VERSION: u32 = 3;

/// Which key decides a page's publication (see the module table).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rules {
    /// `public: true` decides; a `visibility` that is not `public` vetoes.
    PublicFlag,
    /// `visibility: public` decides; a `public` that is not `true` vetoes.
    Visibility,
    /// The page sits in a held-back folder: nothing publishes it.
    HeldBack,
}

impl Rules {
    /// The rules for a page of `kind` under a vocabulary of `version`, as
    /// ontomark's `is_public_in` decides them: `visibility` only for a working
    /// page under version 3 or later. `version` is `None` when the source
    /// supplies no vocabulary, which reads as version 2.
    ///
    /// These are a vault's rules, before any page's folder is known; a caller
    /// with a page applies [`Rules::at`] (as [`crate::page::Page::is_public`]
    /// does), or starts from [`Rules::for_path`].
    #[must_use]
    pub fn for_page(kind: VaultKind, version: Option<u32>) -> Self {
        match (kind, version) {
            (VaultKind::Working, Some(v)) if v >= VISIBILITY_FROM_VERSION => Self::Visibility,
            _ => Self::PublicFlag,
        }
    }

    /// The rules for a page identified by its vault-relative or repo path:
    /// only a page under `working/` is a working page, and a page in a
    /// held-back folder is [`Rules::HeldBack`].
    #[must_use]
    pub fn for_path(path: &str, version: Option<u32>) -> Self {
        let path = path.trim_start_matches("./").trim_start_matches('/');
        let kind = if path.starts_with("working/") {
            VaultKind::Working
        } else {
            VaultKind::Knowledge
        };
        Self::for_page(kind, version).at(path)
    }

    /// These rules for the page at `path` (vault-relative or repo-relative):
    /// [`Rules::HeldBack`] when the page sits in a held-back folder
    /// ([`crate::page::is_held_back`]), otherwise unchanged.
    #[must_use]
    pub fn at(self, path: impl AsRef<std::path::Path>) -> Self {
        if crate::page::is_held_back(path) {
            Self::HeldBack
        } else {
            self
        }
    }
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
    /// `public:` (vocabulary 2).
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
/// This is the one place the publication answer is decided; [`is_public`],
/// [`crate::page::Page::is_public`] and every caller in `VisionClaw` read it
/// from here.
#[must_use]
pub fn read(map: &Mapping, rules: Rules) -> Reading {
    let get = |k: &str| map.get(Value::String(k.to_owned()));
    let (vis, legacy) = (get("visibility"), get("public"));

    // `public`: a real YAML boolean, never the string "true" (§V2).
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
#[must_use]
pub fn is_public(map: &Mapping, rules: Rules) -> bool {
    read(map, rules).public
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(yaml: &str, rules: Rules) -> Reading {
        read(&serde_yaml::from_str::<Mapping>(yaml).unwrap(), rules)
    }
    const V2: Rules = Rules::PublicFlag;
    const V3: Rules = Rules::Visibility;

    #[test]
    fn the_rules_follow_the_vault_and_the_vocabulary_version() {
        use VaultKind::{Knowledge, Working};
        assert_eq!(Rules::for_page(Working, Some(3)), V3);
        assert_eq!(Rules::for_page(Working, Some(4)), V3);
        assert_eq!(Rules::for_page(Working, Some(2)), V2);
        assert_eq!(Rules::for_page(Working, None), V2);
        assert_eq!(
            Rules::for_page(Knowledge, Some(3)),
            V2,
            "knowledge: public alone"
        );
        assert_eq!(Rules::for_path("working/A.md", Some(3)), V3);
        assert_eq!(Rules::for_path("./working/A.md", Some(3)), V3);
        assert_eq!(Rules::for_path("knowledge/A.md", Some(3)), V2);
        assert_eq!(Rules::for_path("A.md", Some(3)), V2);
        assert_eq!(Rules::for_path("working/A.md", Some(2)), V2);
    }

    #[test]
    fn under_vocabulary_2_public_decides_and_any_other_field_vetoes() {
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
            let x = r(y, V2);
            assert_eq!(x.public, public, "{y}");
            assert_eq!(x.problem, problem, "{y}");
        }
        let x = r("public: 'true'", V2);
        assert!(!x.public);
        assert!(matches!(x.problem, Some(Problem::InvalidPublic(_))));
    }

    #[test]
    fn under_vocabulary_3_visibility_decides_and_a_conflict_fails_closed() {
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
            // An unmigrated page is not public under 3.
            ("public: true", false, false),
            ("type: Note", false, false),
            // A `public` with no value or a string value vetoes too.
            ("public:\nvisibility: public", false, false),
            ("public: 'true'\nvisibility: public", false, false),
        ] {
            let x = r(y, V3);
            assert_eq!(x.public, public, "{y}");
            assert_eq!(x.problem == Some(Problem::Conflict), conflict, "{y}");
        }
    }

    #[test]
    fn a_held_back_folder_is_never_public_and_its_header_is_still_read() {
        let held = Rules::for_path("working/misc/Held Scratch.md", Some(3));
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
            let x = r(y, V3);
            assert!(!x.public, "{y}");
            assert!(
                matches!(x.problem, Some(Problem::InvalidVisibility(_))),
                "{y}"
            );
        }
        for y in ["public: 'true'", "public: yes please", "public: 1"] {
            let x = r(y, V2);
            assert!(!x.public, "{y}");
            assert!(matches!(x.problem, Some(Problem::InvalidPublic(_))), "{y}");
        }
    }

    #[test]
    fn private_and_shared_are_not_public() {
        assert_eq!(r("visibility: private", V3).visibility, Visibility::Private);
        assert_eq!(r("type: Note", V3).visibility, Visibility::Shared);
        assert_eq!(r("type: Note", V2).visibility, Visibility::Shared);
    }

    #[test]
    fn explicit_false_is_distinct_from_absent() {
        assert!(r("public: false", V2).declared_not_public);
        assert!(!r("type: Note", V2).declared_not_public);
        assert!(!r("public: true", V2).declared_not_public);
        // `visibility: shared` is the same declaration under every vocabulary,
        // now that it vetoes publication on every vocabulary.
        assert!(r("visibility: shared", V2).declared_not_public);
        assert!(r("visibility: shared", V3).declared_not_public);
    }

    #[test]
    fn the_form_names_the_key_that_answered() {
        assert_eq!(r("public: true", V2).form, Form::LegacyPublic);
        assert_eq!(r("visibility: public", V3).form, Form::Visibility);
        assert_eq!(r("type: Note", V3).form, Form::Default);
    }
}
