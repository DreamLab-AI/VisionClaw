//! Pages and vaults: the shared reader `VisionClaw`'s ingest and the `vault` CLI
//! both call, so the corpus is parsed by exactly one implementation (Q11).
//!
//! Identity rule (contract C2): a page's id is its path relative to the vault
//! root with the `.md` suffix removed. `knowledge/Knowledge Graph.md` has the
//! id `Knowledge Graph`; `knowledge/ETSI/Domain.md` has the id `ETSI/Domain`.
//! Pages sit at the vault root (owner decision 2026-10-16: the Logseq-era
//! `pages/` folder is gone); the Obsidian furniture beside them —
//! [`FURNITURE_DIRS`] and dot-folders — is not corpus and is never a page.
//!
//! Three fields are *data*, not derivations, and the reader never invents them:
//!
//! * `title` — 313 pages in the corpus have a title that is not the file stem;
//! * `slug` — 343 have a slug that is not `slugify(title)`;
//! * `resource` — 96 classes have an IRI whose tail is not the page slug.
//!
//! When a page omits one, the reader falls back (stem, `slugify(title)`,
//! `namespace + slug`), which is what a newly authored page relies on.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::error::{Result, VaultError};
use crate::frontmatter::{self, Frontmatter, Wikilink};
use crate::okf::OkfBlock;
use crate::roster::Roster;
use crate::slug::slugify;
use crate::vocabulary::Vocabulary;

/// Namespace folders that are **not published**. These pages stay in the
/// vault, are loaded by [`Vault::load`] and are ingested by `VisionClaw` —
/// only the publish scope ignores them (owner decision 2026-09-02, carried
/// over from `jsonld_parser.UNPUBLISHED_DIRS`).
///
/// This list is a *publication* rule and belongs to the projection, not to
/// enumeration. Applying it in [`page_files`] meant `vault validate` never
/// saw a `_misc` page, `vault find` could not retrieve one, and `vault
/// migrate` left them unconverted — a publication decision silently became an
/// existence decision.
pub const UNPUBLISHED_DIRS: &[&str] = &["_misc"];

/// Folders whose pages are **held back** from publication at any depth,
/// besides [`UNPUBLISHED_DIRS`]: `misc` is the owner's 2026-09-02 scratch-tray
/// decision, which the vocabulary 3 migration moved to `working/misc/`.
/// ontomark holds the same list (`HELD_BACK_DIRS` in its `build/publish.rs`),
/// and the published site ignores `**/misc/**`. Like [`UNPUBLISHED_DIRS`] this
/// is a publication rule: the pages are loaded, validated and ingested.
pub const HELD_BACK_DIRS: &[&str] = &["misc"];

/// Top-level vault folders that hold **no pages**: the Obsidian furniture that
/// sits beside the pages at the vault root. `templates/` (Templater sources),
/// `bases/` (`.base` views), `assets/` (binaries) and `journals/` (daily notes,
/// which [`Vault::load`] reads as its own tree, never as pages). A markdown
/// file under one of these is skipped with [`SkipReason::Furniture`].
///
/// The list is the first path component only: a page namespace may be called
/// anything, including `assets`, one level down.
pub const FURNITURE_DIRS: &[&str] = &["templates", "bases", "assets", "journals"];

/// `true` when the first component of a vault-relative path is one of
/// [`FURNITURE_DIRS`].
#[must_use]
pub fn is_furniture(rel: impl AsRef<Path>) -> bool {
    rel.as_ref()
        .iter()
        .next()
        .is_some_and(|p| FURNITURE_DIRS.contains(&p.to_string_lossy().as_ref()))
}

/// The OKF type a `journals/` page carries. Declared in
/// `vocabulary.working_types`.
pub const JOURNAL_TYPE: &str = "Journal";

/// The journal date in a file stem, when the stem is one.
///
/// A journal's identity is its date — `2026-09-22` — not a slugified title, and
/// not a path. Obsidian's daily-note format and Logseq's exported format agree
/// on `YYYY-MM-DD`, so a stem that is not one is not a journal page and is
/// loaded as an ordinary page of the `journals/` tree.
#[must_use]
pub fn journal_date(stem: &str) -> Option<&str> {
    let b = stem.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    (digits(0..4) && digits(5..7) && digits(8..10)).then_some(stem)
}

/// Why the vault walk did not load a markdown file it found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// A path component starts with `.` — `.obsidian/`, `.trash/`,
    /// `.deleted/`. Editor and tombstone state, not corpus.
    HiddenDirectory,
    /// The file sits under one of the [`FURNITURE_DIRS`] at the vault root:
    /// a template, a base, an asset or a journal, not a page.
    Furniture,
}

impl std::fmt::Display for SkipReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::HiddenDirectory => f.write_str("hidden directory"),
            Self::Furniture => f.write_str("vault furniture"),
        }
    }
}

/// A markdown file the walk found and did not load.
///
/// Every skip is reported. A page that is silently absent cannot be
/// distinguished from a page that does not exist, and the two have very
/// different consequences for a link that points at it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skip {
    /// The path, relative to the directory that was walked.
    pub path: PathBuf,
    /// Why it was skipped.
    pub reason: SkipReason,
}

/// The result of walking a page tree: what was loaded, and what was not.
#[derive(Debug, Clone, Default)]
pub struct PageWalk {
    /// Page files in corpus order.
    pub files: Vec<PathBuf>,
    /// Markdown files the walk declined to load, with the reason.
    pub skipped: Vec<Skip>,
}

/// Which of the two vaults a page belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VaultKind {
    /// `knowledge/` — the governed, public-gated OKF bundle. Unknown
    /// frontmatter keys are a validation error.
    Knowledge,
    /// `working/` — the curator's space. Unknown keys are tolerated (OKF §4.1).
    Working,
}

impl VaultKind {
    /// The directory name.
    #[must_use]
    pub fn dir_name(self) -> &'static str {
        match self {
            Self::Knowledge => "knowledge",
            Self::Working => "working",
        }
    }

    /// `true` when unknown frontmatter keys fail validation.
    #[must_use]
    pub fn rejects_unknown_keys(self) -> bool {
        self == Self::Knowledge
    }
}

/// One markdown page.
#[derive(Debug, Clone)]
pub struct Page {
    /// Vault-relative id: the path under the vault root without `.md`.
    pub id: String,
    /// Absolute path on disk.
    pub path: PathBuf,
    /// Path relative to the vault root, e.g. `ETSI/Domain.md`.
    pub rel_path: PathBuf,
    /// Parsed frontmatter, in author key order.
    pub frontmatter: Frontmatter,
    /// Everything after the closing `---`.
    pub body: String,
    /// The 1-based file line [`Page::body`] starts on, so a body offset can be
    /// reported as a file position.
    pub body_line: usize,
    /// Exact parsed source for portable review bindings.
    pub source: String,
}

impl Page {
    /// Parse a page from its text. `id` and `rel_path` come from the caller
    /// because they are positional facts about the vault, not about the file.
    ///
    /// # Errors
    /// [`VaultError::Frontmatter`] when the YAML block is present but invalid.
    pub fn parse(
        path: impl Into<PathBuf>,
        rel_path: impl Into<PathBuf>,
        id: impl Into<String>,
        text: &str,
    ) -> Result<Self> {
        let path = path.into();
        let split = frontmatter::split(text);
        let fm = match split.yaml {
            Some(yaml) => Frontmatter::parse(yaml).map_err(|source| VaultError::Frontmatter {
                path: path.clone(),
                source,
            })?,
            None => Frontmatter::default(),
        };
        Ok(Self {
            id: id.into(),
            path,
            rel_path: rel_path.into(),
            frontmatter: fm,
            body: split.body.to_owned(),
            body_line: split.body_line,
            source: text.to_owned(),
        })
    }

    /// Assess human review against the exact current source using Ontomark. A
    /// `verified` entry is a human's when `roster` says its `by` is
    /// ([`Roster::is_human`]), the rule that certifies a page everywhere else.
    #[must_use]
    pub fn review_assessment(&self, roster: &Roster) -> ontomark_parse::certification::Assessment {
        ontomark_parse::certification::assess_with(
            &ontomark_parse::Document::parse(&self.source),
            "verified",
            &|by| by.parse().is_ok_and(|actor| roster.is_human(&actor)),
        )
    }

    /// Source review freshness, without inferring content authorship or authority.
    #[must_use]
    pub fn review_summary(&self, roster: &Roster) -> ontomark_parse::provenance::ReviewSummary {
        let assessment = self.review_assessment(roster);
        ontomark_parse::provenance::ReviewSummary {
            current: assessment.current,
            stale: assessment.stale,
            unbound: assessment.unbound,
        }
    }

    /// The page's title: the `title` property, else the file stem.
    #[must_use]
    pub fn title(&self) -> String {
        self.frontmatter
            .text("title")
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| {
                Path::new(&self.id)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&self.id)
                    .to_owned()
            })
    }

    /// The page's publish slug: the `slug` property, else `slugify(title)`.
    #[must_use]
    pub fn slug(&self) -> String {
        self.frontmatter
            .text("slug")
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| slugify(&self.title()))
    }

    /// The page's stable IRI: the `resource` property, else
    /// `namespace + slug`.
    #[must_use]
    pub fn resource(&self, namespace: &str) -> String {
        self.frontmatter
            .text("resource")
            .filter(|r| !r.trim().is_empty())
            .unwrap_or_else(|| format!("{namespace}{}", self.slug()))
    }

    /// Is the page public under `rules`? There is no context-free answer:
    /// `public: true` decides for knowledge pages and with no vocabulary,
    /// `visibility: public` for working pages of a vault that has one
    /// (see [`crate::visibility::Rules`]), any field that says otherwise
    /// vetoes, and a page whose [`Page::rel_path`] may not be published
    /// ([`is_publishable_path`]) is never public. Absent, unknown or
    /// contradictory means not public. The fields are read twice, from
    /// [`Page::frontmatter`] and from [`Page::source`], and both readings must
    /// say public ([`crate::visibility::source_is_public`]).
    #[must_use]
    pub fn is_public(&self, rules: crate::visibility::Rules) -> bool {
        let rules = rules.at(&self.rel_path);
        crate::visibility::is_public(&self.frontmatter.map, rules)
            && crate::visibility::source_is_public(&self.source, rules)
    }

    /// The OKF lifecycle and trust block.
    #[must_use]
    pub fn okf(&self) -> OkfBlock {
        OkfBlock::from_frontmatter(&self.frontmatter)
    }

    /// The page's curated outbound wikilinks.
    ///
    /// Prefers the `links` property, which the migration carries over verbatim
    /// from the json-ld fence's `vc:outboundWikilinks`. That set is a curated
    /// one and differs from a naive body scan on roughly half the corpus, so
    /// dropping it would silently change every backlink list the build emits.
    /// A page without `links` falls back to [`Page::body_wikilinks`].
    #[must_use]
    pub fn outbound_links(&self) -> Vec<Wikilink> {
        let declared = self.frontmatter.wikilinks("links");
        if declared.is_empty() && !self.frontmatter.has("links") {
            self.body_wikilinks()
        } else {
            declared
        }
    }

    /// The body's **leading paragraph** — the page's definition after the
    /// migration (`definition_placement: leading-paragraph`).
    ///
    /// Frontmatter is metadata and prose is body (Q4), so the fence
    /// `definition` became the first paragraph rather than a frontmatter key.
    /// The build reads it back from here to derive `scaffold-index`'s `d` and
    /// the OKF `description`, which is what keeps those byte-identical.
    ///
    /// A body that opens with a heading or a bullet has no leading paragraph:
    /// the definition is prose, and a `# Title` or `- item` is not.
    ///
    /// ```
    /// # use vault_core::page::Page;
    /// let page = Page::parse("/p.md", "p.md", "p",
    ///     "---\ntype: Class\n---\nA graph of entities.\n\n## Detail\nmore\n").unwrap();
    /// assert_eq!(page.leading_paragraph(), "A graph of entities.");
    ///
    /// let headed = Page::parse("/q.md", "q.md", "q",
    ///     "---\ntype: Class\n---\n## Detail\nmore\n").unwrap();
    /// assert_eq!(headed.leading_paragraph(), "");
    /// ```
    #[must_use]
    pub fn leading_paragraph(&self) -> String {
        let mut lines: Vec<&str> = Vec::new();
        for raw in self.body.lines() {
            let line = raw.trim();
            if line.is_empty() {
                if lines.is_empty() {
                    continue; // skip the blank run before the paragraph
                }
                break; // the paragraph ends at the first blank line after it
            }
            if lines.is_empty()
                && (line.starts_with('#')
                    || line.starts_with('-')
                    || line.starts_with('*')
                    || line.starts_with("```")
                    || line.starts_with('>'))
            {
                return String::new(); // a heading, bullet, fence or quote, not prose
            }
            lines.push(line);
        }
        lines.join(" ")
    }

    /// Every `[[…]]` in the body, deduplicated by target, in first-seen order.
    #[must_use]
    pub fn body_wikilinks(&self) -> Vec<Wikilink> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for raw in wikilink_tokens(&self.body) {
            if let Some(w) = Wikilink::parse(&raw) {
                if seen.insert(w.target.clone()) {
                    out.push(w);
                }
            }
        }
        out
    }

    /// The wikilink targets under every relation key the vocabulary declares.
    #[must_use]
    pub fn relations<'a>(
        &self,
        relation_keys: impl IntoIterator<Item = &'a str>,
    ) -> BTreeMap<String, Vec<Wikilink>> {
        relation_keys
            .into_iter()
            .filter_map(|key| {
                let links = self.frontmatter.wikilinks(key);
                (!links.is_empty()).then(|| (key.to_owned(), links))
            })
            .collect()
    }

    /// Every credential anywhere in the page, header and body, by file line.
    ///
    /// The header is read twice: as written, which finds comments and gives the
    /// line, and value by value, which finds what the YAML hides (an escape, block
    /// text) and what was set after the page was read. A credential of a kind that
    /// only the second reading finds is reported on line 1.
    #[must_use]
    pub fn credentials(&self) -> Vec<crate::secrets::Finding> {
        use crate::secrets::{scan, scan_header, scan_values, Finding};
        let written = frontmatter::split(&self.source).yaml.unwrap_or_default();
        let mut out: Vec<Finding> = scan_header(written)
            .into_iter()
            // The opening `---` is line 1.
            .map(|f| Finding {
                line: f.line + 1,
                ..f
            })
            .collect();
        for kind in scan_values(&self.frontmatter.map) {
            if !out.iter().any(|known| known.kind == kind) {
                out.push(Finding { line: 1, kind });
            }
        }
        out.extend(scan(&self.body).into_iter().map(|f| Finding {
            line: self.body_line + f.line - 1,
            ..f
        }));
        out.sort_unstable_by_key(|f| (f.line, f.kind));
        out
    }

    /// Re-render the page as it should appear on disk.
    ///
    /// # Errors
    /// Propagates a `serde_yaml` error if a frontmatter value is not
    /// representable.
    pub fn render(&self) -> Result<String> {
        let fm = self
            .frontmatter
            .render()
            .map_err(|source| VaultError::Frontmatter {
                path: self.path.clone(),
                source,
            })?;
        Ok(format!("{fm}{}", self.body))
    }
}

/// Extract the raw `[[…]]` tokens from `text`, skipping fenced code blocks.
fn wikilink_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_fence = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        while i + 1 < bytes.len() {
            if bytes[i] == b'[' && bytes[i + 1] == b'[' {
                if let Some(end) = line[i + 2..].find("]]") {
                    out.push(line[i..i + 2 + end + 2].to_owned());
                    i += 2 + end + 2;
                    continue;
                }
            }
            i += 1;
        }
    }
    out
}

/// A loaded vault: a root directory, the pages at and beneath it, and its
/// `journals/` tree.
#[derive(Debug, Clone)]
pub struct Vault {
    /// The vault root, e.g. `<repo>/knowledge`.
    pub root: PathBuf,
    /// Which vault this is.
    pub kind: VaultKind,
    /// Pages in corpus order (see [`walk_vault_root`]).
    pub pages: Vec<Page>,
    /// The `journals/` tree, in date order. Kept separate from
    /// [`Vault::pages`] deliberately: a journal's identity is its date, its
    /// type is [`JOURNAL_TYPE`], and it is not an ontology page. Mixing the
    /// two would silently enlarge every projection keyed on `pages`.
    pub journals: Vec<Page>,
    /// Markdown files under the root and `journals/` the walk declined to
    /// load, with the reason for each. Never silently empty: an absent page is
    /// reported.
    pub skipped: Vec<Skip>,
}

impl Vault {
    /// Load every page under `root`, excluding the [`FURNITURE_DIRS`] and
    /// dot-folders.
    ///
    /// # Errors
    /// [`VaultError::NotAVault`] when `root` is not a directory;
    /// [`VaultError::Io`] or [`VaultError::Frontmatter`] on a bad page.
    ///
    /// # Panics
    /// Never in practice: the walk only yields paths under `root`, and the
    /// `strip_prefix` calls assert that invariant rather than hide it.
    pub fn load(root: impl AsRef<Path>, kind: VaultKind) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        if !root.is_dir() {
            return Err(VaultError::NotAVault {
                root,
                message: "not a directory".into(),
            });
        }
        let walk = walk_vault_root(&root)?;
        let mut pages = Vec::new();
        for path in walk.files {
            let rel_path = path
                .strip_prefix(&root)
                .expect("walk yields paths under root")
                .to_path_buf();
            let id = rel_path
                .with_extension("")
                .to_string_lossy()
                .replace('\\', "/");
            let text = std::fs::read_to_string(&path).map_err(|e| VaultError::io(&path, e))?;
            pages.push(Page::parse(&path, rel_path, id, &text)?);
        }
        // `journals/` is furniture to the page walk and a tree of its own
        // here. A vault without one is normal.
        let journals_dir = root.join("journals");
        let mut skipped = walk.skipped;
        let mut journals = Vec::new();
        if journals_dir.is_dir() {
            let jwalk = walk_pages(&journals_dir)?;
            for path in jwalk.files {
                let rel_to_journals = path
                    .strip_prefix(&journals_dir)
                    .expect("walk yields paths under journals_dir");
                let stem = rel_to_journals
                    .with_extension("")
                    .to_string_lossy()
                    .replace('\\', "/");
                let rel_path = path
                    .strip_prefix(&root)
                    .expect("walk yields paths under root")
                    .to_path_buf();
                let text = std::fs::read_to_string(&path).map_err(|e| VaultError::io(&path, e))?;
                journals.push(Page::parse(&path, rel_path, stem, &text)?);
            }
            skipped.extend(jwalk.skipped.into_iter().map(|s| Skip {
                path: PathBuf::from("journals").join(s.path),
                reason: s.reason,
            }));
        }
        Ok(Self {
            root,
            kind,
            pages,
            journals,
            skipped,
        })
    }

    /// Look a page up by id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Page> {
        self.pages.iter().find(|p| p.id == id)
    }

    /// Look a page up by id, mutably.
    pub fn get_mut(&mut self, id: &str) -> Option<&mut Page> {
        self.pages.iter_mut().find(|p| p.id == id)
    }

    /// Every page the vault holds: the root tree, then `journals/`.
    ///
    /// What an extent count, a link-integrity check or a secret scan wants —
    /// as opposed to [`Vault::pages`], which is the ontology projection's
    /// input and must not silently grow.
    pub fn all_pages(&self) -> impl Iterator<Item = &Page> {
        self.pages.iter().chain(&self.journals)
    }

    /// The visibility rules for this vault's pages under `vocabulary`
    /// (`None`: the source supplies none).
    #[must_use]
    pub fn rules(&self, vocabulary: Option<&Vocabulary>) -> crate::visibility::Rules {
        crate::visibility::Rules::for_page(self.kind, vocabulary)
    }

    /// Only the public pages, under `vocabulary`.
    pub fn public(&self, vocabulary: Option<&Vocabulary>) -> impl Iterator<Item = &Page> {
        let rules = self.rules(vocabulary);
        self.pages.iter().filter(move |p| p.is_public(rules))
    }
}

/// `true` when `id` can be a knowledge page's filename: one path component,
/// not hidden, no control characters.
///
/// A `/` in a title once created phantom directories (`/pages/A/B-Testing`);
/// knowledge pages are flat, so a creation may not introduce one.
#[must_use]
pub fn is_valid_page_filename(id: &str) -> bool {
    !id.trim().is_empty()
        && id.trim() == id
        && !id.starts_with('.')
        && !id.contains(['/', '\\'])
        && !id.chars().any(char::is_control)
}

/// The vault-relative path (`<id>.md`) of the page `id`, when `id` is one
/// [`Vault::load`] could have given a page: the rules of the vault's own walk
/// ([`walk_vault_root`]), applied to a name instead of a directory listing.
/// Its components are separated by `/` only; none is empty, `.`, `..` or
/// hidden (a dot-name, which the walk skips); the first is not one of the
/// [`FURNITURE_DIRS`]; there is no `\\`, no control character and no
/// leading or trailing space; and it is relative. The vault compares ids
/// byte for byte (no Unicode normalisation, case exact), and so does this.
///
/// # Errors
/// Why `id` cannot name a page inside the vault.
pub fn page_rel_path(id: &str) -> std::result::Result<PathBuf, String> {
    if id.is_empty() || id.trim() != id {
        return Err(format!("page id {id:?} is empty or has surrounding space"));
    }
    if id.chars().any(char::is_control) || id.contains('\\') {
        return Err(format!(
            "page id {id:?} holds a control character or a backslash"
        ));
    }
    if id.starts_with('/') || Path::new(id).is_absolute() {
        return Err(format!("page id {id:?} is an absolute path"));
    }
    let parts: Vec<&str> = id.split('/').collect();
    for part in &parts {
        if part.is_empty() || *part == "." || *part == ".." || part.starts_with('.') {
            return Err(format!(
                "page id {id:?} has an empty, `.`, `..` or hidden component; it would leave the vault or name a page the vault never loads"
            ));
        }
    }
    if FURNITURE_DIRS.contains(&parts[0]) && parts.len() > 1 {
        return Err(format!(
            "page id {id:?} is under `{}`, which is not part of the vault's pages",
            parts[0]
        ));
    }
    Ok(PathBuf::from(format!("{id}.md")))
}

/// Every page file under `dir`, in the corpus order the Python pipeline used.
///
/// Ordering is a **component-wise** sort of the relative path, which is what
/// `sorted(dir.rglob("*.md"))` does in `CPython` (`PurePath.__lt__` compares
/// part tuples). A plain string sort differs whenever a file name contains a
/// byte below `/`, so it is not interchangeable.
///
/// Only dot-directories are skipped, and each skip is reported. [`UNPUBLISHED_DIRS`]
/// is **not** applied here: it is a publication rule, and the publish scope in
/// `vault`'s projection is where it belongs. Nor is [`FURNITURE_DIRS`]: that
/// is a rule about the vault **root**, and this walk is also used on the
/// `journals/` tree, where a `templates/` sub-folder would be a namespace.
/// Use [`walk_vault_root`] for the root.
///
/// # Errors
/// [`VaultError::Io`] when the tree cannot be walked.
pub fn walk_pages(dir: impl AsRef<Path>) -> Result<PageWalk> {
    walk_tree(dir.as_ref(), &[])
}

/// Every page file under a vault **root**: [`walk_pages`] with the
/// [`FURNITURE_DIRS`] excluded at the top level and reported as
/// [`SkipReason::Furniture`].
///
/// # Errors
/// [`VaultError::Io`] when the tree cannot be walked.
pub fn walk_vault_root(root: impl AsRef<Path>) -> Result<PageWalk> {
    walk_tree(root.as_ref(), FURNITURE_DIRS)
}

fn walk_tree(dir: &Path, excluded_top: &[&str]) -> Result<PageWalk> {
    let mut rels: Vec<Vec<OsString>> = Vec::new();
    let mut skipped: Vec<Skip> = Vec::new();
    for entry in walkdir::WalkDir::new(dir).follow_links(false) {
        let entry = entry.map_err(|e| {
            let path = e.path().unwrap_or(dir).to_path_buf();
            VaultError::io(path, e.into())
        })?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Ok(rel) = path.strip_prefix(dir) else {
            continue;
        };
        let parts: Vec<OsString> = rel.iter().map(std::ffi::OsStr::to_os_string).collect();
        if parts.iter().any(|p| p.to_string_lossy().starts_with('.')) {
            skipped.push(Skip {
                path: rel.to_path_buf(),
                reason: SkipReason::HiddenDirectory,
            });
            continue;
        }
        if parts
            .first()
            .is_some_and(|p| excluded_top.contains(&p.to_string_lossy().as_ref()))
        {
            skipped.push(Skip {
                path: rel.to_path_buf(),
                reason: SkipReason::Furniture,
            });
            continue;
        }
        rels.push(parts);
    }
    rels.sort();
    skipped.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(PageWalk {
        files: rels
            .into_iter()
            .map(|parts| parts.iter().fold(dir.to_path_buf(), |a, p| a.join(p)))
            .collect(),
        skipped,
    })
}

/// [`walk_vault_root`], keeping only the files.
///
/// # Errors
/// As [`walk_vault_root`].
pub fn page_files(root: impl AsRef<Path>) -> Result<Vec<PathBuf>> {
    Ok(walk_vault_root(root)?.files)
}

/// `true` when the first path component of `rel` is an [`UNPUBLISHED_DIRS`]
/// folder — the pages that are loaded but never published.
#[must_use]
pub fn is_unpublished(rel: impl AsRef<Path>) -> bool {
    rel.as_ref()
        .iter()
        .next()
        .is_some_and(|p| UNPUBLISHED_DIRS.contains(&p.to_string_lossy().as_ref()))
}

/// `true` when the page at `rel` is **held back** from publication whatever
/// its header says: [`is_unpublished`], or any folder on its path (not the
/// file name) is an [`UNPUBLISHED_DIRS`] or [`HELD_BACK_DIRS`] folder. `rel`
/// may be vault-relative (`misc/x.md`) or repo-relative (`working/misc/x.md`):
/// the folders match at any depth, so the answer is the same.
///
/// This is ontomark's `held_back` (`build/publish.rs`), which its projection
/// applies before it asks whether a page is public. [`crate::visibility`]
/// applies the wider [`is_publishable_path`], which includes it.
#[must_use]
pub fn is_held_back(rel: impl AsRef<Path>) -> bool {
    let rel = rel.as_ref();
    if is_unpublished(rel) {
        return true;
    }
    let mut dirs: Vec<_> = rel.iter().collect();
    dirs.pop();
    dirs.iter().any(|d| {
        let d = d.to_string_lossy();
        UNPUBLISHED_DIRS.contains(&d.as_ref()) || HELD_BACK_DIRS.contains(&d.as_ref())
    })
}

/// `true` when a page at `rel` (relative to its **vault's** root) may be
/// published at all: no component is hidden (starts with `.`), the first
/// folder is not one of the [`FURNITURE_DIRS`], and no folder at any depth is
/// an [`UNPUBLISHED_DIRS`] or [`HELD_BACK_DIRS`] folder. Components are
/// separated by `/` or `\\`, so a name spelled either way is held back alike.
///
/// This is ontomark's `visibility::publishable_path`, the path half of the
/// estate's publication rule. The vault walk and the ingest already leave
/// hidden and furniture files out; the rule holds them back by itself, for a
/// caller that reaches a page by name (the page server) and not by a walk.
///
/// ```
/// use vault_core::page::is_publishable_path;
/// assert!(is_publishable_path("Topic.md"));
/// assert!(!is_publishable_path("a/misc/Topic.md"));
/// assert!(!is_publishable_path("journals/2026-12-21.md"));
/// assert!(!is_publishable_path(".trash/Topic.md"));
/// // Only a top-level `journals` is the journals.
/// assert!(is_publishable_path("a/journals/Topic.md"));
/// ```
#[must_use]
pub fn is_publishable_path(rel: impl AsRef<Path>) -> bool {
    let rel = rel.as_ref().to_string_lossy();
    let parts: Vec<&str> = rel
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.iter().any(|p| p.starts_with('.')) {
        return false;
    }
    let Some((_, dirs)) = parts.split_last() else {
        return false;
    };
    !dirs.first().is_some_and(|d| FURNITURE_DIRS.contains(d))
        && !dirs
            .iter()
            .any(|d| UNPUBLISHED_DIRS.contains(d) || HELD_BACK_DIRS.contains(d))
}

/// Parse a single page given its path and the vault root it sits under.
///
/// The id is `path` relative to `vault_root` without `.md`; a `path` that is
/// not under `vault_root` is its own id. This is the entry point
/// `VisionClaw`'s ingest calls for one file, with the configured base path
/// (`knowledge` or `working`) as the root; [`Vault::load`] is the whole-tree
/// form.
///
/// # Errors
/// [`VaultError::Frontmatter`] on an invalid YAML block.
pub fn parse_page(
    vault_root: impl AsRef<Path>,
    path: impl AsRef<Path>,
    text: &str,
) -> Result<Page> {
    let (vault_root, path) = (vault_root.as_ref(), path.as_ref());
    let rel = path.strip_prefix(vault_root).unwrap_or(path);
    let id = rel.with_extension("").to_string_lossy().replace('\\', "/");
    Page::parse(path, rel.to_path_buf(), id, text)
}

/// Load a vault, inferring its kind from the directory name.
///
/// # Errors
/// As [`Vault::load`].
pub fn load_vault(root: impl AsRef<Path>) -> Result<Vault> {
    let root = root.as_ref();
    Vault::load(root, vault_kind_of(root))
}

/// The kind of the vault rooted at `root`: a directory named `working` is the
/// working vault, anything else is the knowledge vault.
#[must_use]
pub fn vault_kind_of(root: &Path) -> VaultKind {
    if root.file_name().and_then(|n| n.to_str()) == Some("working") {
        VaultKind::Working
    } else {
        VaultKind::Knowledge
    }
}

#[cfg(test)]
mod page_path_tests {
    use super::*;

    /// The ids a page can have, and the ones that
    /// would leave the vault or name what the vault never loads.
    #[test]
    fn page_ids_stay_inside_the_vault() {
        for ok in ["Golden", "ETSI/Domain", "Knowledge Graph", "x.md"] {
            assert_eq!(
                page_rel_path(ok).unwrap(),
                PathBuf::from(format!("{ok}.md")),
                "{ok}"
            );
        }
        for bad in [
            "",
            " Golden",
            "../../outside",
            "/tmp/r19-absolute",
            "sub/../../x",
            "a//b",
            "./a",
            ".hidden",
            "a/.git/x",
            "journals/2026",
            "a\\b",
            "a\u{0}b",
        ] {
            assert!(page_rel_path(bad).is_err(), "{bad:?} was accepted");
        }
    }

    /// Every id the vault's own walk yields is accepted.
    #[test]
    fn every_loaded_page_id_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        for rel in [
            "A.md",
            "ETSI/Domain.md",
            "deep/er/Page.md",
            "templates/T.md",
            ".hidden/H.md",
        ] {
            let p = dir.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "---\ntype: Class\n---\nbody\n").unwrap();
        }
        let vault = Vault::load(dir.path(), VaultKind::Knowledge).unwrap();
        assert_eq!(vault.pages.len(), 3);
        for page in &vault.pages {
            assert_eq!(
                page_rel_path(&page.id).unwrap(),
                page.rel_path,
                "{}",
                page.id
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic; never live.
    const KEY: &str = "sk-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    #[test]
    fn credentials_are_found_in_every_part_of_a_page_by_file_line() {
        let found = |text: &str| -> Vec<(usize, String)> {
            let all = page(text).credentials();
            all.iter().map(|f| (f.line, f.kind.to_string())).collect()
        };
        let key = |line| (line, "openai_key".to_owned());
        for (text, expected) in [
            (
                format!("---\ntype: Note\nnote: {KEY}\n---\nText.\n"),
                vec![key(3)],
            ),
            (
                format!("---\ntype: Note\nlist:\n  - a: [x, {KEY}]\n---\n"),
                vec![key(4)],
            ),
            (
                format!("---\ntype: Note # {KEY}\n---\nText.\n"),
                vec![key(2)],
            ),
            (format!("---\n{KEY}: x\n---\nText.\n"), vec![key(2)]),
            (
                format!("---\nnote: |\n  a\n  {KEY}\n---\n{KEY}\n"),
                vec![key(4), key(6)],
            ),
            (format!("{KEY}\n"), vec![key(1)]),
            // Escaped, it is only seen in what would be published.
            (
                format!("---\ntype: Note\nnote: \"\\x73{}\"\n---\n", &KEY[1..]),
                vec![key(1)],
            ),
            // An escaped tab: written, the `t` touches the key and hides its start.
            (format!("---\ntitle: \"Key:\\t{KEY}\"\n---\n"), vec![key(1)]),
            (format!("---\n\"a\\t{KEY}\": x\n---\n"), vec![key(1)]),
            (
                "---\ntype: Note\npassword: \"AAAAAAAAAA\"\n---\n".to_owned(),
                vec![(3, "password_literal".to_owned())],
            ),
        ] {
            assert_eq!(found(&text), expected, "{text}");
        }
        // Under a key that names a secret, however YAML writes the value.
        for (header, kind) in [
            ("password: |\n  AAAAAAAAAA\n", "password_literal"),
            ("password:\n  - AAAAAAAAAA\n", "password_literal"),
            ("password: !secret AAAAAAAAAA\n", "password_literal"),
            ("password: AAAA@AAAA!\n", "password_literal"),
            ("a: {db-password: AAAA#AAAA}\n", "password_literal"),
            ("password: 1234567890\n", "password_literal"),
            ("openai_api_key: AAAAAAAAAAAA\n", "api_key_literal"),
        ] {
            let all = page(&format!("---\n{header}---\nText.\n")).credentials();
            let kinds: Vec<_> = all.iter().map(|f| f.kind.as_str()).collect();
            assert_eq!(kinds, [kind], "{header}");
        }
        for clean in [
            "---\npassword: \"${DB_PASSWORD}\"\napi_key: \"[[Authentication]]\"\n---\n",
            "---\npassword: |\n  see the vault of the team\n---\n",
            "---\npassword-policy: at-least-twelve\n---\n",
            "---\ntitle: 'Password: authentication'\napi_key: $OPENAI_API_KEY\n---\nText.\n",
            "---\ntitle: API key: \n---\n",
            "---\npassword: short\nabout: api-key-management-in-practice\n---\n",
        ] {
            if let Ok(p) = Page::parse("/v/A.md", "A.md", "A", clean) {
                assert!(p.credentials().is_empty(), "{clean}");
            }
        }
    }

    #[test]
    fn a_credential_set_after_reading_is_found_too() {
        let mut p = page("---\ntype: Note\n---\nText.\n");
        assert!(p.credentials().is_empty());
        p.frontmatter.set("note", KEY.into());
        assert_eq!(p.credentials().len(), 1);
    }

    fn page(text: &str) -> Page {
        Page::parse(
            "/v/Knowledge Graph.md",
            "Knowledge Graph.md",
            "Knowledge Graph",
            text,
        )
        .unwrap()
    }

    #[test]
    fn falls_back_to_the_stem_and_derived_slug() {
        let p = page("---\npublic: true\n---\nbody\n");
        assert_eq!(p.title(), "Knowledge Graph");
        assert_eq!(p.slug(), "knowledge-graph");
        assert_eq!(
            p.resource("urn:ngm:class:"),
            "urn:ngm:class:knowledge-graph"
        );
        assert!(p.is_public(crate::visibility::Rules::PublicFlag));
    }

    #[test]
    fn declared_slug_and_resource_win_over_derivation() {
        let p =
            page("---\ntitle: 2D LiDAR\nslug: 2-d-li-dar\nresource: urn:ngm:class:lidar\n---\n");
        assert_eq!(p.slug(), "2-d-li-dar");
        assert_eq!(p.resource("urn:ngm:class:"), "urn:ngm:class:lidar");
    }

    #[test]
    fn a_page_with_no_frontmatter_is_private() {
        let p = page("# Just a body\n");
        assert!(!p.is_public(crate::visibility::Rules::PublicFlag));
        assert!(p.frontmatter.map.is_empty());
    }

    #[test]
    fn body_wikilinks_dedupe_and_skip_code_fences() {
        let p = page("---\na: 1\n---\nSee [[Ontology]] and [[Ontology]] and [[Triple Store|TS]].\n\n```\n[[Not A Link]]\n```\n");
        let links = p.body_wikilinks();
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].target, "Ontology");
        assert_eq!(links[1].label(), "TS");
    }

    #[test]
    fn declared_links_override_the_body_scan() {
        let p = page("---\nlinks: [\"[[Curated]]\"]\n---\n[[Body Only]]\n");
        let links = p.outbound_links();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target, "Curated");
    }

    #[test]
    fn the_leading_paragraph_joins_wrapped_lines() {
        let p = page("---\na: 1\n---\nA graph\nof entities.\n\n## Detail\n");
        assert_eq!(p.leading_paragraph(), "A graph of entities.");
    }

    #[test]
    fn a_body_opening_with_structure_has_no_leading_paragraph() {
        for body in [
            "## Heading\ntext\n",
            "- bullet\n",
            "> quote\n",
            "```\ncode\n```\n",
        ] {
            let p = page(&format!("---\na: 1\n---\n{body}"));
            assert_eq!(p.leading_paragraph(), "", "{body:?}");
        }
    }

    #[test]
    fn blank_lines_before_the_paragraph_are_skipped() {
        let p = page("---\na: 1\n---\n\n\nThe definition.\n\nmore\n");
        assert_eq!(p.leading_paragraph(), "The definition.");
    }

    #[test]
    fn an_empty_body_has_no_leading_paragraph() {
        assert_eq!(page("---\na: 1\n---\n").leading_paragraph(), "");
    }

    #[test]
    fn render_round_trips() {
        let text = "---\npublic: true\n---\n# Title\n\nbody\n";
        assert_eq!(page(text).render().unwrap(), text);
    }

    #[test]
    fn corpus_order_is_component_wise() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(root.join("_misc")).unwrap();
        std::fs::create_dir_all(root.join(".trash")).unwrap();
        for rel in ["a-b.md", "a/c.md", "_misc/hidden.md", ".trash/gone.md"] {
            std::fs::write(root.join(rel), "---\npublic: true\n---\n").unwrap();
        }
        let walk = walk_vault_root(root).unwrap();
        let names: Vec<String> = walk
            .files
            .iter()
            .map(|p| p.strip_prefix(root).unwrap().to_string_lossy().into_owned())
            .collect();
        // ("a",) < ("a-b.md",) component-wise, though "a-b.md" < "a/c.md" as
        // strings. `_misc/` is enumerated: it is a publication rule, not an
        // existence rule, so the page is loaded and simply never published.
        assert_eq!(
            names,
            vec![
                "_misc/hidden.md".to_owned(),
                "a/c.md".to_owned(),
                "a-b.md".to_owned()
            ]
        );
        // The dot-directory is the only skip, and it is reported.
        assert_eq!(
            walk.skipped,
            vec![Skip {
                path: PathBuf::from(".trash/gone.md"),
                reason: SkipReason::HiddenDirectory
            }]
        );
    }

    #[test]
    fn an_unpublished_dir_is_loaded_but_outside_the_publish_scope() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("_misc")).unwrap();
        std::fs::write(
            root.join("_misc/Held.md"),
            "---\ntype: Class\npublic: true\n---\n",
        )
        .unwrap();
        let vault = Vault::load(root, VaultKind::Knowledge).unwrap();
        // Reachable by validate and the build…
        assert_eq!(vault.pages.len(), 1);
        assert_eq!(vault.pages[0].id, "_misc/Held");
        assert_eq!(vault.skipped, []);
        // …and still outside the publish scope.
        assert!(is_unpublished("_misc/Held.md"));
        assert!(!is_unpublished("a/Held.md"));
    }

    #[test]
    fn a_held_back_folder_holds_at_any_depth_and_never_by_file_name() {
        for rel in [
            "_misc/x.md",
            "a/_misc/x.md",
            "misc/x.md",
            "working/misc/x.md",
            "working/a/misc/x.md",
        ] {
            assert!(is_held_back(rel), "{rel} must be held back");
        }
        for rel in [
            "a/b.md",
            "misc.md",
            "a/misc.md",
            "miscellany/b.md",
            "a/_miscx/b.md",
        ] {
            assert!(!is_held_back(rel), "{rel} must not be held back");
        }
        for d in HELD_BACK_DIRS {
            assert!(!UNPUBLISHED_DIRS.contains(d), "{d} is in both lists");
        }
    }

    #[test]
    fn a_page_in_a_held_back_folder_is_not_public_whatever_its_rules() {
        use crate::visibility::Rules;
        let text = "---\npublic: true\nvisibility: public\n---\n\nBody.\n";
        let held = parse_page("working", "working/misc/Held Scratch.md", text).unwrap();
        let open = parse_page("working", "working/Open Note.md", text).unwrap();
        for rules in [Rules::PublicFlag, Rules::Visibility] {
            assert!(!held.is_public(rules), "{rules:?}");
            assert!(open.is_public(rules), "{rules:?}");
        }
    }

    #[test]
    fn ids_are_vault_relative_paths_without_the_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("ETSI")).unwrap();
        std::fs::write(root.join("ETSI/Domain.md"), "---\npublic: true\n---\n").unwrap();
        let vault = Vault::load(root, VaultKind::Knowledge).unwrap();
        assert_eq!(vault.pages.len(), 1);
        assert_eq!(vault.pages[0].id, "ETSI/Domain");
        assert_eq!(vault.pages[0].rel_path, Path::new("ETSI/Domain.md"));
    }

    /// The Obsidian furniture at the vault root is not corpus: a markdown
    /// file under `templates/`, `bases/` or `assets/` is skipped and reported,
    /// and `journals/` is read as its own tree rather than as pages.
    #[test]
    fn furniture_folders_yield_no_pages_and_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for d in ["templates", "bases", "assets", "journals", ".obsidian"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("Page.md"), "---\npublic: true\n---\n").unwrap();
        std::fs::write(root.join("templates/Class.md"), "---\ntype: Class\n---\n").unwrap();
        std::fs::write(root.join("bases/All.md"), "not a page\n").unwrap();
        std::fs::write(root.join("assets/diagram.md"), "not a page\n").unwrap();
        std::fs::write(root.join("journals/2026-09-22.md"), "daily\n").unwrap();
        std::fs::write(root.join(".obsidian/types.md"), "editor state\n").unwrap();

        let vault = Vault::load(root, VaultKind::Working).unwrap();
        let ids: Vec<&str> = vault.pages.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["Page"]);
        assert_eq!(vault.journals.len(), 1, "journals are their own tree");
        assert_eq!(vault.journals[0].id, "2026-09-22");

        let skipped: Vec<(String, SkipReason)> = vault
            .skipped
            .iter()
            .map(|s| (s.path.to_string_lossy().into_owned(), s.reason))
            .collect();
        assert_eq!(
            skipped,
            [
                (".obsidian/types.md".to_owned(), SkipReason::HiddenDirectory),
                ("assets/diagram.md".to_owned(), SkipReason::Furniture),
                ("bases/All.md".to_owned(), SkipReason::Furniture),
                ("journals/2026-09-22.md".to_owned(), SkipReason::Furniture),
                ("templates/Class.md".to_owned(), SkipReason::Furniture),
            ]
        );
        for d in FURNITURE_DIRS {
            assert!(is_furniture(format!("{d}/x.md")), "{d}");
        }
        // A namespace one level down may use the same name.
        assert!(!is_furniture("Ns/templates/x.md"));
    }

    #[test]
    fn a_missing_root_is_not_a_vault() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            Vault::load(dir.path().join("absent"), VaultKind::Knowledge),
            Err(VaultError::NotAVault { .. })
        ));
    }
}
