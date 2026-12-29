//! Link resolution: the rules listed in [`crate::corpus`].

use std::collections::{BTreeSet, HashMap};

use vault_core::slug::slugify;

use super::PageIx;
use crate::names::norm;

/// The rule that resolved a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Match {
    /// Page id, exactly.
    Id,
    /// Page id apart from case.
    IdCaseless,
    /// Title apart from case.
    Title,
    /// Alias apart from case.
    Alias,
    /// `resource` tail or publish slug.
    Slug,
}

impl Match {
    /// Name used in reports.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::IdCaseless => "id_caseless",
            Self::Title => "title",
            Self::Alias => "alias",
            Self::Slug => "slug",
        }
    }
}

/// Why a target resolves to no public page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// Nothing is left after the anchor is removed.
    Empty,
    /// It names a non-public page, by id, title, alias or slug.
    NonPublicPage,
    /// It folds to the same key as a public page's name or slug.
    Variant,
    /// It folds to the same key as a non-public page's name.
    NonPublicVariant,
    /// The link's display label names a public page.
    LabelNamesPage,
    /// `Name (qualifier)` where `Name` is a public page's name.
    QualifiedName,
    /// An IRI or URL.
    ExternalIri,
    /// A path or a file name.
    FileOrPath,
    /// A `YYYY-MM-DD` date.
    Date,
    /// A label the vocabulary maps to an IRI in `tail_iris`.
    VocabularyTail,
    /// Shaped like a slug, and no page has it.
    UnknownSlug,
    /// A name no page has.
    UnknownName,
}

impl Cause {
    /// Name used in reports.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::NonPublicPage => "non_public_page",
            Self::Variant => "variant_of_public_name",
            Self::NonPublicVariant => "variant_of_non_public_name",
            Self::LabelNamesPage => "display_label_names_page",
            Self::QualifiedName => "qualified_form_of_name",
            Self::ExternalIri => "external_iri_or_url",
            Self::FileOrPath => "file_or_path",
            Self::Date => "date",
            Self::VocabularyTail => "vocabulary_tail_iri",
            Self::UnknownSlug => "slug_of_no_page",
            Self::UnknownName => "name_of_no_page",
        }
    }
}

/// Where a link goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A public page.
    Page {
        /// The page.
        page: PageIx,
        /// The rule that found it.
        via: Match,
        /// Another page matched the same rule.
        ambiguous: bool,
    },
    /// No public page.
    Unresolved {
        /// The target without its anchor.
        name: String,
        /// Why.
        cause: Cause,
    },
}

impl Target {
    /// The page, when resolved.
    #[must_use]
    pub fn page(&self) -> Option<PageIx> {
        match self {
            Self::Page { page, .. } => Some(*page),
            Self::Unresolved { .. } => None,
        }
    }
}

/// The names of one set of pages, for resolution.
#[derive(Debug, Default)]
pub(super) struct NameIndex {
    /// id, id caseless, title, alias; each value is (first page, shared).
    exact: HashMap<String, (usize, bool)>,
    id_caseless: HashMap<String, (usize, bool)>,
    title: HashMap<String, (usize, bool)>,
    alias: HashMap<String, (usize, bool)>,
    resource: HashMap<String, (usize, bool)>,
    slug: HashMap<String, (usize, bool)>,
    folded: BTreeSet<String>,
}

fn put(map: &mut HashMap<String, (usize, bool)>, key: String, page: usize) {
    let entry = map.entry(key).or_insert((page, false));
    entry.1 |= entry.0 != page;
}

impl NameIndex {
    pub(super) fn add(
        &mut self,
        i: usize,
        id: &str,
        title: &str,
        aliases: &[String],
        slugs: [&str; 2],
    ) {
        put(&mut self.exact, id.to_owned(), i);
        put(&mut self.id_caseless, id.to_lowercase(), i);
        put(&mut self.title, title.to_lowercase(), i);
        for alias in aliases {
            put(&mut self.alias, alias.to_lowercase(), i);
        }
        put(&mut self.resource, slugs[0].to_lowercase(), i);
        put(&mut self.slug, slugs[1].to_lowercase(), i);
        for name in [id, title, slugs[0], slugs[1]]
            .into_iter()
            .chain(aliases.iter().map(String::as_str))
        {
            let key = norm(name);
            if !key.is_empty() {
                self.folded.insert(key);
            }
        }
    }

    fn by_name(&self, name: &str) -> Option<(usize, bool, Match)> {
        let lower = name.to_lowercase();
        [
            (self.exact.get(name), Match::Id),
            (self.id_caseless.get(&lower), Match::IdCaseless),
            (self.title.get(&lower), Match::Title),
            (self.alias.get(&lower), Match::Alias),
        ]
        .into_iter()
        .find_map(|(hit, via)| hit.map(|&(p, shared)| (p, shared, via)))
    }

    fn by_slug(&self, name: &str) -> Option<(usize, bool)> {
        let lower = name.to_lowercase();
        self.resource
            .get(&lower)
            .or_else(|| self.slug.get(&lower))
            .copied()
    }

    fn knows_folded(&self, name: &str) -> bool {
        let key = norm(name);
        !key.is_empty() && self.folded.contains(&key)
    }
}

/// Strip a `#heading` or `^block` suffix.
#[must_use]
pub fn link_name(target: &str) -> &str {
    target.split(['#', '^']).next().unwrap_or_default().trim()
}

/// Resolves targets against the public and non-public names of a snapshot.
#[derive(Debug, Default)]
pub struct Resolver {
    pub(super) public: NameIndex,
    pub(super) hidden: NameIndex,
    pub(super) tails: BTreeSet<String>,
}

impl Resolver {
    fn known(&self, name: &str) -> bool {
        self.public.by_name(name).is_some()
    }

    /// Resolve `target`, whose display label is `label`.
    #[must_use]
    pub fn resolve(&self, target: &str, label: Option<&str>) -> Target {
        let name = link_name(target);
        let unresolved = |cause| Target::Unresolved {
            name: name.to_owned(),
            cause,
        };
        if name.is_empty() {
            return unresolved(Cause::Empty);
        }
        if let Some((page, ambiguous, via)) = self.public.by_name(name) {
            return Target::Page {
                page,
                via,
                ambiguous,
            };
        }
        if self.hidden.by_name(name).is_some() {
            return unresolved(Cause::NonPublicPage);
        }
        if let Some((page, ambiguous)) = self.public.by_slug(name) {
            return Target::Page {
                page,
                via: Match::Slug,
                ambiguous,
            };
        }
        if self.hidden.by_slug(name).is_some() {
            return unresolved(Cause::NonPublicPage);
        }
        unresolved(self.cause(name, label))
    }

    fn cause(&self, name: &str, label: Option<&str>) -> Cause {
        let lower = name.to_lowercase();
        if self.public.knows_folded(name) {
            Cause::Variant
        } else if self.hidden.knows_folded(name) {
            Cause::NonPublicVariant
        } else if label.is_some_and(|l| self.known(l)) {
            Cause::LabelNamesPage
        } else if name
            .strip_suffix(')')
            .and_then(|n| n.rsplit_once(" ("))
            .is_some_and(|(base, _)| self.known(base))
        {
            Cause::QualifiedName
        } else if lower.contains("://") || lower.starts_with("urn:") || lower.starts_with("did:") {
            Cause::ExternalIri
        } else if name.contains(['/', '\\']) || is_file_name(&lower) {
            Cause::FileOrPath
        } else if vault_core::page::journal_date(name).is_some() {
            Cause::Date
        } else if self.tails.contains(name) {
            Cause::VocabularyTail
        } else if name.contains('-') && slugify(name) == name {
            Cause::UnknownSlug
        } else {
            Cause::UnknownName
        }
    }
}

fn is_file_name(lower: &str) -> bool {
    [
        ".md", ".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".pdf", ".mp4", ".webm", ".mp3",
        ".canvas",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}
