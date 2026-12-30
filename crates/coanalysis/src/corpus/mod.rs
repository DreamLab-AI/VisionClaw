//! The public knowledge pages of one corpus snapshot as a deterministic graph.
//!
//! Pages are read by `vault-core` (`Vault::load`, ADR-2113) and kept when its
//! visibility rule says public. Pages keep the corpus walk order, so a
//! [`PageIx`] is stable for a snapshot. Non-public pages give up only their
//! names, to say why a link does not resolve.
//!
//! # Link resolution
//!
//! A wikilink target loses any `#heading` or `^block` suffix and surrounding
//! space, then takes the first rule that matches:
//!
//! 1. a public page's id (file stem), exactly;
//! 2. a public page's id, apart from case;
//! 3. a public page's title, apart from case;
//! 4. a public page's alias, apart from case;
//! 5. a non-public page's id, title or alias ([`Cause::NonPublicPage`]);
//! 6. a public page's `resource` tail, then its publish slug, apart from case;
//! 7. otherwise unresolved, with one [`Cause`] (tested in the order the
//!    variants are declared).
//!
//! When several pages match one rule, the first in corpus order wins and the
//! resolution is marked ambiguous. Names that only fold to the same key
//! ([`crate::names::norm`]) are **not** resolved: they are reported as
//! [`Cause::Variant`].
//!
//! # Typed links and pairs
//!
//! Typed links come from the frontmatter keys the vocabulary declares as
//! relations, directed as authored. A [`Pair`] merges every typed link between
//! two pages. Where the vocabulary declares an inverse (in either direction of
//! declaration), both keys are written as the one declared first, with the
//! direction flipped, so a link and its inverse are one [`PairRelation`].

mod resolve;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use vault_core::okf::Actor;
use vault_core::slug::ref_slug;
use vault_core::{Frontmatter, Page, Vault, VaultKind, Vocabulary, Wikilink};

pub use resolve::{link_name, Cause, Match, Resolver, Target};

/// A public page's position in [`Corpus::pages`].
pub type PageIx = usize;
/// A relation's position in [`Corpus::relations`].
pub type RelationIx = usize;

/// One public page.
#[derive(Debug, Clone)]
pub struct PageRecord {
    /// Vault-relative id (file stem for a flat vault).
    pub id: String,
    /// Display title (`title`, else the file stem).
    pub title: String,
    /// Publish slug (`slug`, else the slugged title).
    pub slug: String,
    /// The last segment of the stable `resource` IRI.
    pub resource_slug: String,
    /// The `aliases` list.
    pub aliases: Vec<String>,
    /// The `loose-names` list: more names the page goes by. They are removed and
    /// searched for as names, but do not make two pages equivalent.
    pub loose_names: Vec<String>,
    /// The class of tools it is matched within: `match-group`, else the tool.
    pub match_group: Option<String>,
    /// The `domain` field.
    pub domain: Option<String>,
    /// The tool stamped in `generated.via`.
    pub tool: Option<Tool>,
    /// The entries of the `sources` list.
    pub sources: Vec<SourceRef>,
    /// Everything after the frontmatter.
    pub body: String,
    /// The distinct wikilink targets of the body, outside code fences.
    pub body_links: Vec<Wikilink>,
    /// The curated, untyped `links` list.
    pub curated_links: Vec<Wikilink>,
}

/// The instrument a `generated` stamp names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    /// The whole `via` value.
    pub via: String,
    /// Its name without the actor kind and version.
    pub name: String,
}

/// One entry of a page's `sources`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRef {
    /// The `resource` value.
    pub resource: Option<String>,
    /// The `rel` value.
    pub rel: Option<String>,
}

/// A relation key of the vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationType {
    /// Frontmatter key.
    pub key: String,
    /// The declared inverse, read from whichever side declares it.
    pub inverse: Option<RelationIx>,
}

/// One typed link, directed as authored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The page whose frontmatter holds the link.
    pub source: PageIx,
    /// The relation key.
    pub relation: RelationIx,
    /// Where it goes.
    pub target: Target,
}

/// A relation between the two pages of a [`Pair`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PairRelation {
    /// The relation, with inverses written as the key declared first.
    pub relation: RelationIx,
    /// `true` when it reads from [`Pair::a`] to [`Pair::b`].
    pub forward: bool,
}

/// Every typed link between two pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    /// The lower page index.
    pub a: PageIx,
    /// The higher page index.
    pub b: PageIx,
    /// The distinct relations, sorted.
    pub relations: Vec<PairRelation>,
}

/// A file read for the census, for the input digest.
pub type InputFile = (String, Vec<u8>);

/// The public graph of one snapshot.
#[derive(Debug)]
pub struct Corpus {
    /// Public pages in corpus order.
    pub pages: Vec<PageRecord>,
    /// The vocabulary's relations in declaration order.
    pub relations: Vec<RelationType>,
    /// Typed links in page order, then relation order, then authored order.
    pub links: Vec<Link>,
    /// Merged unordered pairs, sorted by `(a, b)`. Self-links are left out.
    pub pairs: Vec<Pair>,
    /// Resolver for any other target.
    pub resolver: Resolver,
    /// Knowledge pages that are not public.
    pub non_public_pages: usize,
    /// Entries under relation keys that are not wikilinks.
    pub non_wikilink_entries: usize,
}

/// A loaded snapshot: the graph, the parsed inputs and their digest.
#[derive(Debug)]
pub struct Snapshot {
    /// The public graph.
    pub corpus: Corpus,
    /// The whole knowledge vault, for counts over all pages.
    pub vault: Vault,
    /// The vocabulary the snapshot was read under.
    pub vocabulary: Vocabulary,
    /// The vocabulary's version number.
    pub vocabulary_version: u32,
    /// The text of `ontology/collision-allowlist.yaml`.
    pub allow_list: String,
    /// The text of `ontology/collision-decisions.yaml`.
    pub decisions: String,
    /// SHA-256 over every input read, by path and content.
    pub input_digest: String,
}

/// A failure to load a snapshot.
#[derive(Debug)]
pub enum LoadError {
    /// `vault-core` refused the vocabulary or a page.
    Vault(vault_core::VaultError),
    /// A reviewed file could not be read.
    Io(PathBuf, std::io::Error),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Vault(e) => write!(f, "{e}"),
            Self::Io(path, e) => write!(f, "{}: {e}", path.display()),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<vault_core::VaultError> for LoadError {
    fn from(e: vault_core::VaultError) -> Self {
        Self::Vault(e)
    }
}

/// SHA-256 over `(path, content)` entries, sorted by path, each length-prefixed.
#[must_use]
pub fn digest(mut inputs: Vec<InputFile>) -> String {
    inputs.sort();
    let mut hasher = Sha256::new();
    for (path, bytes) in inputs {
        hasher.update((path.len() as u64).to_le_bytes());
        hasher.update(path.as_bytes());
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    crate::hex(&hasher.finalize())
}

impl Snapshot {
    /// Load `<root>/knowledge` under `<root>/ontology/vocabulary.yaml`.
    /// Nothing is written.
    ///
    /// # Errors
    /// [`LoadError`] when an input is missing or does not parse.
    pub fn load(root: &Path) -> Result<Self, LoadError> {
        let read = |rel: &str| {
            let path = root.join(rel);
            std::fs::read_to_string(&path).map_err(|e| LoadError::Io(path, e))
        };
        let vocabulary_text = read("ontology/vocabulary.yaml")?;
        let allow_list = read("ontology/collision-allowlist.yaml")?;
        let decisions = read("ontology/collision-decisions.yaml")?;
        let vocabulary = Vocabulary::load(root.join("ontology/vocabulary.yaml"))?;
        let vault = Vault::load(root.join("knowledge"), VaultKind::Knowledge)?;
        let mut inputs: Vec<InputFile> = vec![
            ("ontology/vocabulary.yaml".into(), vocabulary_text.into()),
            (
                "ontology/collision-allowlist.yaml".into(),
                allow_list.clone().into(),
            ),
            (
                "ontology/collision-decisions.yaml".into(),
                decisions.clone().into(),
            ),
        ];
        inputs.extend(vault.pages.iter().map(|p| {
            let path = format!("knowledge/{}", p.rel_path.to_string_lossy());
            (path, p.source.clone().into_bytes())
        }));
        Ok(Self {
            corpus: Corpus::build(&vault, &vocabulary),
            vault,
            vocabulary_version: vocabulary.version,
            vocabulary,
            allow_list,
            decisions,
            input_digest: digest(inputs),
        })
    }
}

fn resource_slug(page: &Page, vocabulary: &Vocabulary) -> String {
    ref_slug(&page.resource(&vocabulary.namespace))
}

fn text_field(fm: &Frontmatter, key: &str) -> Option<String> {
    fm.text(key).filter(|v| !v.trim().is_empty())
}

fn tool_of(fm: &Frontmatter) -> Option<Tool> {
    let via = fm
        .get("generated")?
        .as_mapping()?
        .get("via")?
        .as_str()?
        .trim()
        .to_owned();
    let name = match via.parse::<Actor>() {
        Ok(Actor::Agent { producer, .. }) => producer,
        Ok(Actor::Process { name, .. }) => name,
        _ => via.clone(),
    };
    (!via.is_empty()).then_some(Tool { via, name })
}

fn sources_of(fm: &Frontmatter) -> Vec<SourceRef> {
    let Some(entries) = fm.get("sources").and_then(|v| v.as_sequence()) else {
        return Vec::new();
    };
    entries
        .iter()
        .map(|entry| {
            let field = |key: &str| {
                entry
                    .as_mapping()
                    .and_then(|m| m.get(key))
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            };
            SourceRef {
                resource: field("resource").or_else(|| entry.as_str().map(str::to_owned)),
                rel: field("rel"),
            }
        })
        .collect()
}

fn relation_types(vocabulary: &Vocabulary) -> Vec<RelationType> {
    let keys: Vec<&String> = vocabulary.relations.keys().collect();
    let index = |k: &str| keys.iter().position(|key| *key == k);
    let mut inverse: Vec<Option<RelationIx>> = vec![None; keys.len()];
    for (i, definition) in vocabulary.relations.values().enumerate() {
        if let Some(j) = definition.inverse.as_deref().and_then(index) {
            inverse[i] = Some(j);
        }
    }
    // Read a one-sided declaration from the other side too.
    for i in 0..inverse.len() {
        if let Some(j) = inverse[i] {
            inverse[j].get_or_insert(i);
        }
    }
    keys.iter()
        .zip(inverse)
        .map(|(key, inverse)| RelationType {
            key: (*key).clone(),
            inverse,
        })
        .collect()
}

/// Merge typed links into unordered pairs under the inverse rule.
fn merge_pairs(links: &[Link], relations: &[RelationType]) -> Vec<Pair> {
    let mut merged: BTreeMap<(PageIx, PageIx), BTreeSet<PairRelation>> = BTreeMap::new();
    for link in links {
        let Some(target) = link.target.page() else {
            continue;
        };
        if target == link.source {
            continue;
        }
        let (mut from, mut to, mut relation) = (link.source, target, link.relation);
        if let Some(inverse) = relations[relation].inverse.filter(|&i| i < relation) {
            (from, to, relation) = (to, from, inverse);
        }
        merged
            .entry((from.min(to), from.max(to)))
            .or_default()
            .insert(PairRelation {
                relation,
                forward: from < to,
            });
    }
    merged
        .into_iter()
        .map(|((a, b), set)| Pair {
            a,
            b,
            relations: set.into_iter().collect(),
        })
        .collect()
}

impl Corpus {
    /// Build the public graph from a loaded knowledge vault.
    #[must_use]
    pub fn build(vault: &Vault, vocabulary: &Vocabulary) -> Self {
        let rules = vault.rules(Some(vocabulary));
        let relations = relation_types(vocabulary);
        let mut resolver = Resolver {
            tails: vocabulary.tail_iris.keys().cloned().collect(),
            ..Resolver::default()
        };
        let mut pages = Vec::new();
        let mut public = Vec::new();
        let mut non_public_pages = 0;
        for page in &vault.pages {
            let title = page.title();
            let slug = page.slug();
            let tail = resource_slug(page, vocabulary);
            let aliases: Vec<String> = page
                .frontmatter
                .strings("aliases")
                .into_iter()
                .filter(|a| !a.trim().is_empty())
                .collect();
            let slugs = [tail.as_str(), slug.as_str()];
            if !page.is_public(rules) {
                resolver
                    .hidden
                    .add(non_public_pages, &page.id, &title, &aliases, slugs);
                non_public_pages += 1;
                continue;
            }
            resolver
                .public
                .add(pages.len(), &page.id, &title, &aliases, slugs);
            public.push(page);
            let tool = tool_of(&page.frontmatter);
            pages.push(PageRecord {
                loose_names: page.frontmatter.strings("loose-names"),
                match_group: text_field(&page.frontmatter, "match-group")
                    .or_else(|| tool.as_ref().map(|t| t.via.clone())),
                id: page.id.clone(),
                title,
                slug,
                resource_slug: tail,
                aliases,
                domain: text_field(&page.frontmatter, "domain"),
                tool,
                sources: sources_of(&page.frontmatter),
                body: page.body.clone(),
                body_links: page.body_wikilinks(),
                curated_links: page.frontmatter.wikilinks("links"),
            });
        }
        let mut links = Vec::new();
        let mut non_wikilink_entries = 0;
        for (source, page) in public.iter().enumerate() {
            for (relation, kind) in relations.iter().enumerate() {
                let wikilinks = page.frontmatter.wikilinks(&kind.key);
                let entries = match page.frontmatter.get(&kind.key) {
                    Some(v) => v.as_sequence().map_or(1, Vec::len),
                    None => 0,
                };
                non_wikilink_entries += entries - wikilinks.len().min(entries);
                links.extend(wikilinks.into_iter().map(|w| Link {
                    source,
                    relation,
                    target: resolver.resolve(&w.target, w.alias.as_deref()),
                }));
            }
        }
        let pairs = merge_pairs(&links, &relations);
        Self {
            pages,
            relations,
            links,
            pairs,
            resolver,
            non_public_pages,
            non_wikilink_entries,
        }
    }
}
