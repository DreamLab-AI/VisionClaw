//! `vault build` — pages in, one generation out (contract C3).
//!
//! The pipeline, in the order it must run:
//!
//! 1. census the inputs (refuses a non-boolean `public` flag);
//! 2. load and project the corpus (redaction precedes the closure, so a
//!    private intermediate class never enters inferred ancestry);
//! 3. validate — **errors block the bundle**;
//! 4. structural closure (`reason.py`'s BFS, whose ordering the scaffold index
//!    encodes) and Whelk's EL++ closure (which `ontology-inferred.ttl` carries);
//! 5. emit every artefact into a staging directory;
//! 6. promote the staging directory atomically.
//!
//! Step 6 matters: a failed build leaves the previous bundle intact, and a
//! successful one never leaves an obsolete page export behind, because the
//! whole tree is replaced rather than written over.

pub mod attribution;
pub mod generation;
pub mod graph_tiers;
pub mod indexes;
pub mod ngg1;
pub mod okf;
pub mod page_api;
pub mod publish;
pub mod rvdb;
pub mod turtle;
pub mod webvowl;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use serde_json::Value;
use vault_core::json::{to_compact, to_default_ascii, to_default_utf8, to_indented};
use vault_core::page::{load_vault, Vault};
use vault_core::vocabulary::Vocabulary;

use crate::closure;
use crate::model::Corpus;
use crate::projection;
use crate::validate;
use crate::whelk;

/// What to build and where.
#[derive(Debug, Clone)]
pub struct Options {
    /// The vault root, e.g. `<repo>/knowledge`.
    pub vault_root: PathBuf,
    /// The bundle destination.
    pub out: PathBuf,
    /// The repository the generation sha is read from.
    pub repo_root: PathBuf,
    /// Embed the corpus and emit the portable `ontology-corpus.records.jsonl`.
    pub with_rvdb: bool,
    /// Emit `api/markdown/` — the title-form markdown mirror.
    ///
    /// Off by default (decided 2026-09-22): it has no consumer, weighs 124 MB
    /// and the Pages budget is 1 GB.
    pub with_markdown_mirror: bool,
    /// Xinference endpoint for `--with-rvdb`.
    pub embed_endpoint: String,
    /// Optional bundle expiry, carried into `.generation.json`.
    pub stale_after: Option<String>,
    /// Write the `publish/` staging to this directory instead of
    /// `<out>/publish`, so the markdown can be promoted separately from the C3
    /// bundle. The credential gate applies either way.
    pub publish_out: Option<PathBuf>,
    /// Also stage `working/`'s `public: true` pages under `publish/`.
    ///
    /// The ontology projections stay `knowledge/`-only regardless: publication
    /// is a per-page decision, OWL membership is not.
    pub with_working_publish: bool,
}

/// What the build produced.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Report {
    /// The generation stamp.
    pub generation: generation::Generation,
    /// Public OWL classes.
    pub class_count: usize,
    /// Public pages.
    pub page_count: usize,
    /// Asserted triples.
    pub triples: usize,
    /// Inferred `subClassOf` pairs.
    pub inferred_triples: usize,
    /// Search index entries.
    pub search_entries: usize,
    /// Graph-tier node count.
    pub graph_nodes: usize,
    /// Graph-tier resolvable edge count.
    pub graph_edges: usize,
    /// Classes Whelk found unsatisfiable. Non-empty is a broken corpus.
    pub unsatisfiable: Vec<String>,
    /// The restriction mode the reasoner ran under (`skip` or `relevant`;
    /// ADR-2124): decided by whether any class carries a `defines-as`.
    pub reasoner_mode: &'static str,
    /// Existential restrictions the reasoner saturated over.
    pub restrictions_kept: usize,
    /// Classes with a `defines-as` definition the reasoner was given.
    pub defined_classes: usize,
    /// Pages staged under `publish/`, per vault. What `--stats` prints, and
    /// the answer to "did `working/` contribute anything?".
    pub published: std::collections::BTreeMap<String, publish::VaultPublished>,
    /// Artefacts written into the bundle. A build that writes none has not
    /// built anything, and the CLI treats that as a failure.
    pub written: usize,
    /// Where the bundle was written.
    pub out: PathBuf,
}

/// Two artefacts claimed one output path. The build refuses rather than let
/// the second silently overwrite the first — which is exactly how four
/// `api/pages/<slug>.json` records went missing while the generation stamp
/// still recorded the first writer's hash.
///
/// A distinct type so the CLI exits **2**, the code for "the corpus does not
/// permit this build", naming every clash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputCollision {
    /// `(path, first claimant, second claimant)` for every clash, in order.
    pub clashes: Vec<(String, String, String)>,
}

impl std::fmt::Display for OutputCollision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} output path(s) claimed twice; nothing was written: ",
            self.clashes.len()
        )?;
        for (path, first, second) in &self.clashes {
            write!(f, "{path} <- `{first}` and `{second}`; ")?;
        }
        Ok(())
    }
}

impl std::error::Error for OutputCollision {}

/// The claimant named for an artefact the build itself emits, rather than
/// one page.
const BUILD_OWNER: &str = "the build";

/// Files staged for one bundle, kept in memory so the promotion is atomic.
///
/// Every path is **write-once**: a second claim on a path is recorded, not
/// applied, and [`Staged::ensure_single_claims`] refuses the build before
/// anything is stamped or promoted. No emitter can overwrite another silently.
struct Staged {
    files: Vec<(String, Vec<u8>)>,
    owners: HashMap<String, String>,
    clashes: Vec<(String, String, String)>,
}

impl Staged {
    fn new() -> Self {
        Self {
            files: Vec::new(),
            owners: HashMap::new(),
            clashes: Vec::new(),
        }
    }

    /// Stage a build-level artefact.
    fn add(&mut self, path: impl Into<String>, content: impl Into<Vec<u8>>) {
        self.add_for(path, content, BUILD_OWNER);
    }

    /// Stage an artefact on behalf of `owner` (a page id, where there is one),
    /// so a clash names both claimants.
    fn add_for(
        &mut self,
        path: impl Into<String>,
        content: impl Into<Vec<u8>>,
        owner: impl Into<String>,
    ) {
        let (path, owner) = (path.into(), owner.into());
        match self.owners.entry(path.clone()) {
            std::collections::hash_map::Entry::Occupied(first) => {
                self.clashes.push((path, first.get().clone(), owner));
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(owner);
                self.files.push((path, content.into()));
            }
        }
    }

    /// Refuse the build if any path was claimed twice.
    fn ensure_single_claims(&self) -> Result<(), OutputCollision> {
        if self.clashes.is_empty() {
            Ok(())
        } else {
            Err(OutputCollision {
                clashes: self.clashes.clone(),
            })
        }
    }

    fn artifacts(&self) -> Vec<generation::Artifact> {
        self.files
            .iter()
            .map(|(name, content)| generation::Artifact::of(name.clone(), content))
            .collect()
    }

    /// Write into a fresh staging directory beside `out`, then swap it in.
    fn promote(&self, out: &Path) -> anyhow::Result<()> {
        let parent = out.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
        let stage = parent.join(format!(".publication-{}", std::process::id()));
        if stage.exists() {
            std::fs::remove_dir_all(&stage)?;
        }
        std::fs::create_dir_all(&stage)?;

        for (name, content) in &self.files {
            let target = stage.join(name);
            if let Some(dir) = target.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&target, content)
                .with_context(|| format!("writing {}", target.display()))?;
        }

        // Replace the destination wholesale so no obsolete export survives.
        let retired = parent.join(format!(".publication-retired-{}", std::process::id()));
        if out.exists() {
            std::fs::rename(out, &retired)?;
        }
        match std::fs::rename(&stage, out) {
            Ok(()) => {
                if retired.exists() {
                    let _ = std::fs::remove_dir_all(&retired);
                }
                Ok(())
            }
            Err(e) => {
                // Put the previous bundle back before surfacing the failure.
                if retired.exists() {
                    let _ = std::fs::rename(&retired, out);
                }
                let _ = std::fs::remove_dir_all(&stage);
                Err(e).context("promoting the staged bundle")
            }
        }
    }
}

/// An ISO-8601 UTC instant in `CPython`'s `datetime.isoformat()` shape.
#[must_use]
pub fn now_iso() -> String {
    let now = time::OffsetDateTime::now_utc();
    let format = time::macros::format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:6]+00:00"
    );
    now.format(&format)
        .unwrap_or_else(|_| "1970-01-01T00:00:00.000000+00:00".to_owned())
}

/// Today in `YYYY-MM-DD`, matching Python's `date.today().isoformat()`.
#[must_use]
pub fn today() -> String {
    let now = time::OffsetDateTime::now_utc();
    let format = time::macros::format_description!("[year]-[month]-[day]");
    now.format(&format)
        .unwrap_or_else(|_| "1970-01-01".to_owned())
}

/// Every alias declared by each page, keyed by page id — the search index's
/// `labels` source.
fn alias_map(vault: &Vault) -> HashMap<String, Vec<String>> {
    vault
        .pages
        .iter()
        .map(|p| (p.id.clone(), p.frontmatter.strings("aliases")))
        .collect()
}

/// Run the whole build.
///
/// # Errors
/// The census refusing an input, an identity collision, a validation error,
/// a [`whelk::ReasoningError`] (a definition the reasoner would not finish
/// on), or any I/O failure while staging or promoting the bundle.
#[allow(clippy::too_many_lines)] // The pipeline, in the order it must run.
pub fn run(options: &Options, vocab: &Vocabulary) -> anyhow::Result<Report> {
    // Pages sit at the vault root; the census and the held-identity scan walk
    // it with the furniture folders excluded, exactly as `load_vault` does.
    let pages_dir = options.vault_root.clone();
    let rules = vault_core::visibility::Rules::for_page(
        vault_core::page::vault_kind_of(&pages_dir),
        Some(vocab),
    );
    let census = projection::inspect_inputs(&pages_dir, rules)?;

    let vault = load_vault(&options.vault_root)?;
    let aliases = alias_map(&vault);
    let raw = Corpus::build(&vault, vocab);

    // --- the credential gate, FIRST ------------------------------------------
    //
    // The union of both vaults' `public: true` pages, and the last gate before
    // bytes leave the machine. It runs *before* validation on purpose. A
    // credential on a page selected for publication is a specific, actionable
    // refusal with its own exit code (2), and running it second would let the
    // general "validation rejected N errors" message (exit 1) swallow it — the
    // reader would be told the corpus is invalid rather than that it was about
    // to publish a key. It is also the cheapest check, so failing here skips
    // the reasoner entirely.
    let working = if options.with_working_publish {
        publish::sibling_working(&options.vault_root)?
    } else {
        None
    };
    let mut publish_vaults: Vec<&Vault> = vec![&vault];
    publish_vaults.extend(working.as_ref());
    let staging = publish::stage(&publish_vaults, Some(vocab))?;

    // A roster that exists but will not parse stops the build: an empty one
    // would silently uncertify every page.
    let principals = match options.vault_root.parent() {
        Some(repo) => vault_core::roster::Roster::load(repo).map_err(anyhow::Error::msg)?,
        None => vault_core::roster::Roster::default(),
    };
    let report = validate::validate_with(&vault, &raw, vocab, &principals);
    anyhow::ensure!(
        report.errors().is_empty(),
        "validation rejected {} error(s); no bundle written. First: {}",
        report.errors().len(),
        report.errors()[0]
    );

    let excluded = projection::excluded_identities(&pages_dir)?;
    let corpus = projection::project(&raw, &excluded)?;

    let backlinks = indexes::backlink_index(&corpus);
    let roster = options
        .vault_root
        .parent()
        .map(attribution::Roster::discover)
        .unwrap_or_default();
    let graph = turtle::build_graph_attributed(&corpus, vocab, true, &roster);
    // ADR-2124: a definition over a transitive hierarchy is refused here,
    // before the reasoner runs, with the named `WHELK_RELEVANT_CAP` error —
    // never a hang. The error is returned unwrapped so the CLI can downcast it.
    let reasoning = whelk::reason(&graph)?;
    // ADR-2124 decision 4: the mode is decided by the graph, so say which.
    eprintln!(
        "vault build: whelk restrictions mode {} ({} kept, {} skipped, {} defined class(es))",
        reasoning.mode.as_str(),
        reasoning.restrictions_kept,
        reasoning.restrictions_skipped,
        reasoning.defined_classes
    );
    // ADR-2125 item 4: the zero-unsatisfiable gate. An unsatisfiable class is
    // a broken corpus, never a warning; nothing is written and the root causes
    // (not every class that inherits `owl:Nothing` from them) are named.
    anyhow::ensure!(
        reasoning.is_consistent(),
        "{}",
        unsatisfiable_message(&reasoning)
    );
    let generated = now_iso();

    // Without a definition the walk is the whole taxonomy, and its order is
    // what `scaffold-index.json` has always carried.
    let structural = if reasoning.defined_classes > 0 {
        closure::compute_with(&corpus, &reasoning.inferred)
    } else {
        closure::compute(&corpus)
    };

    let class_count = corpus.public_classes().count();
    let page_count = corpus.records.len();

    let mut staged = Staged::new();
    // `publish/` either rides inside the bundle or is promoted on its own —
    // the latter only after the write-once check below passes.
    if options.publish_out.is_none() {
        for file in &staging.files {
            staged.add_for(file.path.clone(), file.content.clone(), file.path.clone());
        }
    }
    staged.add("data/ontology.ttl", turtle::serialise(&graph));
    staged.add(
        "data/ontology-inferred.ttl",
        whelk::inferred_turtle(&reasoning, &generated),
    );

    let mut scaffold = indexes::scaffold_index(&corpus, &structural, &backlinks, &generated);
    for record in corpus.public_classes() {
        if let Some(page) = vault.get(&record.page_id) {
            scaffold["classes"][record.class_slug()]["review_binding"] =
                serde_json::to_value(page.review_summary(&principals))?;
        }
    }
    staged.add("data/scaffold-index.json", to_compact(&scaffold)?);
    let prose = indexes::prose_index(&corpus, &generated);
    staged.add("data/prose-index.json", to_default_utf8(&prose)?);

    let search = indexes::search_index(&corpus, &aliases);
    let search_entries = search.as_array().map_or(0, Vec::len);
    staged.add("api/search-index.json", to_indented(&search)?);

    let (documents, domain_index) =
        page_api::build_attributed(&corpus, &structural, &backlinks, &roster);
    for doc in &documents {
        staged.add_for(
            format!("api/pages/{}.json", doc.slug),
            to_indented(&doc.value)?,
            doc.page_id.clone(),
        );
    }
    for doc in &documents {
        let mut value = doc.value.clone();
        if let Some(page) = vault.get(&doc.page_id) {
            value["reviewBinding"] = serde_json::to_value(page.review_summary(&principals))?;
        }
        staged.add_for(
            format!("api/v3/pages/{}.json", doc.slug),
            to_indented(&value)?,
            doc.page_id.clone(),
        );
    }
    staged.add(
        "api/v3/pages/_domain-index.json",
        to_indented(&domain_index)?,
    );
    staged.add("api/pages/_domain-index.json", to_indented(&domain_index)?);
    staged.add("api/census.json", to_indented(&census)?);
    staged.add(
        "api/validation-report.json",
        to_indented(
            &report.published_summary(
                &vault
                    .public(Some(vocab))
                    .map(|page| page.id.as_str())
                    .collect(),
            ),
        )?,
    );
    // The vault's own context, at the two paths this build has always owned:
    // `/context/v1.jsonld` and `/api/schema/context.jsonld` (the old site's
    // pinned URL, required by the publish workflow), byte-identical. The
    // property IRIs inside cite narrativegoldmine.com/ns/v1#.
    //
    // The versioned contexts at `ns/v2.jsonld`, `context/v3.jsonld` and
    // `ns/v3.jsonld` are NOT written here: ontomark is their single producer
    // (`ontomark build`; the v3 bytes and sha256 are pinned in ontomark
    // `conformance/contexts/`). This build wrote different bytes under those
    // URLs (v1 bytes at ns/v2, and v3 derived from v1), so two sites could
    // serve two documents for one versioned URL (found 2026-12-20).
    let context = okf::context(vocab);
    let context_json = to_indented(&context)?;
    staged.add("context/v1.jsonld", context_json.clone());
    staged.add("api/schema/context.jsonld", context_json);

    // WebVOWL graph — the explorer's build input.
    staged.add(
        "data/ontology.json",
        to_default_ascii(&webvowl::build(&corpus))?,
    );

    // NGG1 graph tiers — the explorer physics worker reads these from the
    // published site, so the `.bin` layout is byte-frozen.
    let tiers = graph_tiers::emit(&corpus, &today());
    for file in &tiers.files {
        staged.add(format!("data/graph/{}", file.name), file.bytes.clone());
    }

    if options.with_markdown_mirror {
        // A page's own name (its page id, in both `/` encodings) always wins.
        // Its title is written too, because the explorer requests
        // `/api/markdown/<title>.md` with the search-index title, which can
        // differ from the page id (`ai agents` vs `AI Agents`). But a title is
        // only an alias: where it is another page's own name, or two pages
        // share it, the file would answer for the wrong page, so no page gets
        // it as an alias. Those pages keep their id-named file.
        let encodings = |key: &str| {
            let mut v = vec![key.replace('/', "___"), key.replace('/', "%2F")];
            v.dedup();
            v
        };
        let mut owned = std::collections::HashSet::new();
        let mut alias_claims: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for record in corpus.public() {
            owned.extend(encodings(&record.page_id));
            if !record.title.is_empty() && record.title != record.page_id {
                for name in encodings(&record.title) {
                    *alias_claims.entry(name).or_default() += 1;
                }
            }
        }
        for record in corpus.public() {
            // Generated from the projected record, never copied from source: a
            // public page can reference a private one.
            let mut text = String::new();
            // Since the frontmatter migration the definition IS the body's
            // leading paragraph (definition_placement: leading-paragraph), so
            // prepend it only for a page whose body does not already open
            // with it; otherwise every mirrored page states it twice.
            let definition = record.definition.trim();
            if !definition.is_empty() && !record.body.trim_start().starts_with(definition) {
                text.push_str(definition);
                text.push_str("\n\n");
            }
            text.push_str(&record.body);
            text.push('\n');
            let mut names = encodings(&record.page_id);
            if !record.title.is_empty() && record.title != record.page_id {
                names.extend(
                    encodings(&record.title)
                        .into_iter()
                        .filter(|name| !owned.contains(name) && alias_claims.get(name) == Some(&1)),
                );
            }
            for name in names {
                staged.add_for(
                    format!("api/markdown/{name}.md"),
                    text.clone(),
                    record.page_id.clone(),
                );
            }
        }
    }

    let commit = generation::git_sha(&options.repo_root);
    // The paths a build reads: the vault, the vocabulary beside it, and
    // `working/` when its public pages are staged too.
    let vocabulary_dir = options.repo_root.join("ontology");
    let working_root = options.vault_root.parent().map(|repo| repo.join("working"));
    let mut read_paths: Vec<&Path> = vec![options.vault_root.as_path(), vocabulary_dir.as_path()];
    if options.with_working_publish {
        read_paths.extend(working_root.as_deref());
    }
    let dirty = generation::git_dirty(&options.repo_root, &read_paths);
    let generation_id = generation::generation_id(&commit, dirty);
    for file in okf::bundle(&corpus, vocab, &generation_id) {
        staged.add(format!("okf/{}", file.path), file.content);
    }

    if options.with_rvdb {
        let mut records = rvdb::concept_records(&scaffold, &prose, &generation_id);
        let embedder = rvdb::Xinference::new(options.embed_endpoint.clone());
        rvdb::embed_all(&mut records, &embedder, 96)
            .context("embedding the corpus for --with-rvdb")?;
        // The portable form only. Loom's `promote_vault_build` turns these
        // records into its serving `ontology-corpus.rvdb` (a ruvector-core
        // database) and writes that artefact's sidecar; naming this file `.rvdb`
        // claimed a format it does not have.
        staged.add(rvdb::RECORDS_PATH, rvdb::to_jsonl(&records)?);
    }

    // Write-once: refuse before anything is stamped or promoted.
    staged.ensure_single_claims()?;

    let sources: Vec<(String, Vec<u8>)> = vault
        .pages
        .iter()
        .map(|p| {
            let bytes = std::fs::read(&p.path).unwrap_or_default();
            (p.rel_path.to_string_lossy().into_owned(), bytes)
        })
        .collect();
    let content_digest = generation::content_digest(sources);
    // Pages alone do not fix the Turtle (the vocabulary and the emitter do
    // too), so the ontology carries its own digest — the tail of its
    // `owl:versionIRI` — recorded here beside the page digest (ADR-2128).
    let ontology_digest = turtle::ontology_digest(&graph);

    let gen = generation::generation(
        commit,
        dirty,
        content_digest,
        ontology_digest,
        generated,
        class_count,
        page_count,
        vocab.version,
        options.stale_after.clone(),
        staged.artifacts(),
    );
    // Loom serves `data/` and reads its marker from there, verifying each
    // artefact relative to that directory; the root marker keeps the whole
    // bundle's view. Both carry the same identity.
    staged.add("data/.generation.json", to_indented(&gen.scoped("data"))?);
    staged.add(".generation.json", to_indented(&gen)?);
    staged.ensure_single_claims()?;
    staged.promote(&options.out)?;
    if let Some(dir) = &options.publish_out {
        publish::write_to(&staging, dir)?;
    }

    Ok(Report {
        generation: gen,
        class_count,
        page_count,
        triples: graph.len(),
        inferred_triples: reasoning.inferred.len(),
        search_entries,
        graph_nodes: tiers.nodes,
        graph_edges: tiers.edges,
        reasoner_mode: reasoning.mode.as_str(),
        restrictions_kept: reasoning.restrictions_kept,
        defined_classes: reasoning.defined_classes,
        unsatisfiable: reasoning.unsatisfiable,
        published: staging.per_vault,
        // Both destinations count: with `--publish-out` the markdown is
        // promoted separately, and it is still something that was written.
        written: staged.files.len()
            + if options.publish_out.is_some() {
                staging.files.len()
            } else {
                0
            },
        out: options.out.clone(),
    })
}

/// The refusal `vault build` gives for an unsatisfiable corpus: the count,
/// then up to twenty root causes. A corpus whose unsatisfiable classes all sit
/// under one another (a cycle) has no root by that definition, so every
/// unsatisfiable class is named instead.
fn unsatisfiable_message(reasoning: &whelk::Reasoning) -> String {
    const SHOWN: usize = 20;
    let roots = if reasoning.root_causes.is_empty() {
        &reasoning.unsatisfiable
    } else {
        &reasoning.root_causes
    };
    let mut named = roots
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if roots.len() > SHOWN {
        named = format!("{named} (+{} more)", roots.len() - SHOWN);
    }
    format!(
        "UNSATISFIABLE_CLASSES: {} unsatisfiable class(es); no bundle written. \
         {} root cause(s): {named}",
        reasoning.unsatisfiable.len(),
        roots.len()
    )
}

/// Read a JSON artefact back out of a bundle, for `--verify` and the tests.
///
/// # Errors
/// I/O or JSON decoding failure.
pub fn read_artifact(out: &Path, name: &str) -> anyhow::Result<Value> {
    let path = out.join(name);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    Ok(serde_json::from_str(&text)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_vault(dir: &Path) {
        let pages = dir.join("knowledge");
        std::fs::create_dir_all(&pages).unwrap();
        std::fs::write(
            pages.join("Root Concept.md"),
            "---\ntype: Class\npublic: true\nresource: urn:ngm:class:root-concept\nstatus: stable\ndomain: infrastructure\ndefinition: The root.\nmaturity: established\nquality: 0.4\n---\n",
        )
        .unwrap();
        std::fs::write(
            pages.join("Knowledge Graph.md"),
            "---\ntype: Class\npublic: true\nresource: urn:ngm:class:knowledge-graph\nstatus: stable\ndomain: infrastructure\ndefinition: A graph.\nmaturity: established\nquality: 0.35\nis-a: [\"[[Root Concept]]\"]\nlinks: [\"[[Root Concept]]\"]\n---\n- ### Current Landscape (2026)\n  - Widely adopted.\n",
        )
        .unwrap();
        std::fs::write(
            pages.join("Secret.md"),
            "---\ntype: Class\npublic: false\nresource: urn:ngm:class:secret\nstatus: draft\n---\n",
        )
        .unwrap();
    }

    fn vocab() -> Vocabulary {
        Vocabulary::from_yaml_str(
            r#"
version: 3
namespace: "urn:ngm:class:"
types:
  Class: { owl: "owl:Class", required: [resource] }
relations:
  is-a:     { owl: "rdfs:subClassOf", characteristics: [transitive] }
  requires: { owl: "vc:requires" }
scalars:
  domain:     { type: text, enum: [infrastructure] }
  maturity:   { type: text }
  quality:    { type: number, min: 0, max: 1 }
  definition: { type: text }
"#,
        )
        .unwrap()
    }

    fn build_fixture() -> (tempfile::TempDir, Report) {
        let dir = tempfile::tempdir().unwrap();
        fixture_vault(dir.path());
        let report = build_in(dir.path());
        (dir, report)
    }

    fn build_in(repo: &Path) -> Report {
        let options = Options {
            vault_root: repo.join("knowledge"),
            out: repo.join("www"),
            repo_root: repo.to_path_buf(),
            with_rvdb: false,
            with_markdown_mirror: false,
            with_working_publish: false,
            publish_out: None,
            embed_endpoint: rvdb::DEFAULT_ENDPOINT.to_owned(),
            stale_after: None,
        };
        run(&options, &vocab()).unwrap()
    }

    #[test]
    fn emits_every_contract_c3_artefact() {
        let (dir, _) = build_fixture();
        let out = dir.path().join("www");
        for name in [
            "data/ontology.ttl",
            "data/ontology-inferred.ttl",
            "data/scaffold-index.json",
            "data/prose-index.json",
            "api/search-index.json",
            "api/census.json",
            "api/validation-report.json",
            "api/pages/_domain-index.json",
            "context/v1.jsonld",
            "okf/index.md",
            ".generation.json",
        ] {
            assert!(out.join(name).is_file(), "missing {name}");
        }
    }

    /// The published review counts follow the roster: a review by a principal of
    /// kind human counts, an organisation's does not.
    #[test]
    fn a_published_page_counts_the_reviews_of_the_rosters_people() {
        const REVIEWER: &str =
            "did:nostr:b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";
        for (kind, reviews) in [("human", 1), ("organisation", 0)] {
            let dir = tempfile::tempdir().unwrap();
            fixture_vault(dir.path());
            std::fs::create_dir_all(dir.path().join("ontology")).unwrap();
            std::fs::write(
                dir.path().join("ontology/attribution.yaml"),
                format!(
                    "principals:\n  - did: {REVIEWER}\n    label: reviewer\n    kind: {kind}\n"
                ),
            )
            .unwrap();
            let page = dir.path().join("knowledge/Root Concept.md");
            let text = std::fs::read_to_string(&page).unwrap();
            let verified = format!(
                "status: stable\nverified: [{{ by: '{REVIEWER}', at: '2026-11-02T00:00:00Z' }}]\n"
            );
            std::fs::write(&page, text.replace("status: stable\n", &verified)).unwrap();

            build_in(dir.path());
            let out = dir.path().join("www");
            let v3: Value = read_artifact(&out, "api/v3/pages/root-concept.json").unwrap();
            // The stamp names no content digest, so the review is unbound.
            assert_eq!(v3["reviewBinding"]["unbound"], reviews, "{kind}: {v3}");
            let index: Value = read_artifact(&out, "data/scaffold-index.json").unwrap();
            let entry = &index["classes"]["root-concept"]["review_binding"];
            assert_eq!(entry["unbound"], reviews, "{kind}: {entry}");
        }
    }

    #[test]
    fn private_pages_reach_no_artefact() {
        let (dir, report) = build_fixture();
        let out = dir.path().join("www");
        assert_eq!(report.class_count, 2);
        assert!(!out.join("api/pages/secret.json").exists());
        let ttl = std::fs::read_to_string(out.join("data/ontology.ttl")).unwrap();
        assert!(!ttl.contains("ngm:secret"));
    }

    #[test]
    fn the_scaffold_index_is_compact_and_ascii_only() {
        let (dir, _) = build_fixture();
        let raw = std::fs::read_to_string(dir.path().join("www/data/scaffold-index.json")).unwrap();
        assert!(raw.is_ascii());
        assert!(!raw.contains(": "), "compact separators expected");
        assert!(raw.starts_with(r#"{"version":1,"generated":"#));
    }

    #[test]
    fn the_generation_stamps_every_artefact() {
        let (dir, report) = build_fixture();
        let gen: Value = read_artifact(&dir.path().join("www"), ".generation.json").unwrap();
        assert!(gen["id"].as_str().unwrap().starts_with("visionGraph@"));
        assert_eq!(gen["class_count"], 2);
        assert_eq!(gen["vocabulary_version"], 3);
        assert_eq!(gen["content_digest"], report.generation.content_digest);
        let names: Vec<&str> = gen["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"data/scaffold-index.json"));
    }

    #[test]
    fn the_generation_records_the_ontology_version_iri_digest() {
        let (dir, report) = build_fixture();
        let out = dir.path().join("www");
        let digest = report.generation.ontology_digest.clone();
        assert!(digest.starts_with("sha256-12-"), "{digest}");
        assert_ne!(digest, report.generation.content_digest);
        for marker in [".generation.json", "data/.generation.json"] {
            let gen: Value = read_artifact(&out, marker).unwrap();
            assert_eq!(gen["ontology_digest"], digest.as_str(), "{marker}");
        }
        let ttl = std::fs::read_to_string(out.join("data/ontology.ttl")).unwrap();
        assert!(
            ttl.contains(&format!(
                "owl:versionIRI <{}/{digest}>",
                turtle::ONTOLOGY_IRI
            )),
            "the Turtle names the digest .generation.json records"
        );
        let (_again, rebuilt) = build_fixture();
        assert_eq!(
            rebuilt.generation.ontology_digest, digest,
            "identical rebuild"
        );
    }

    #[test]
    fn the_data_marker_verifies_every_data_artefact_relative_to_data() {
        let (dir, report) = build_fixture();
        let data = dir.path().join("www/data");
        let marker: Value = read_artifact(&data, ".generation.json").unwrap();
        assert_eq!(marker["id"], report.generation.id.as_str());
        assert_eq!(marker["commit"], report.generation.commit.as_str());
        assert_eq!(
            marker["content_digest"],
            report.generation.content_digest.as_str()
        );
        assert_eq!(marker["class_count"], 2);

        let listed = marker["artifacts"].as_array().unwrap();
        let mut names: Vec<String> = Vec::new();
        for artifact in listed {
            let name = artifact["name"].as_str().unwrap();
            assert!(
                !name.starts_with("data/"),
                "{name} must be relative to data/"
            );
            let bytes = std::fs::read(data.join(name)).unwrap();
            let sha = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&bytes));
            assert_eq!(artifact["sha256"], sha.as_str(), "{name} hash");
            assert_eq!(artifact["bytes"], bytes.len() as u64, "{name} size");
            names.push(name.to_owned());
        }
        assert!(names.contains(&"scaffold-index.json".to_owned()));
        assert!(
            names.iter().any(|n| n.starts_with("graph/")),
            "graph tiers listed"
        );

        // Every file under data/ (bar the marker itself) is accounted for.
        let mut on_disk: Vec<String> = walkdir::WalkDir::new(&data)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .map(|e| {
                e.path()
                    .strip_prefix(&data)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .filter(|n| n != ".generation.json")
            .collect();
        on_disk.sort();
        names.sort();
        assert_eq!(names, on_disk);
    }

    #[test]
    fn a_second_claim_on_a_path_is_recorded_not_applied() {
        let mut staged = Staged::new();
        staged.add_for("api/pages/x.json", "first", "Page One");
        staged.add_for("api/pages/x.json", "second", "Page Two");
        assert_eq!(staged.files.len(), 1);
        assert_eq!(staged.files[0].1, b"first");
        let clash = staged.ensure_single_claims().unwrap_err();
        assert_eq!(
            clash.clashes,
            vec![(
                "api/pages/x.json".to_owned(),
                "Page One".to_owned(),
                "Page Two".to_owned()
            )]
        );
        assert!(clash.to_string().contains("Page One"));
    }

    fn build_pages(pages: &[(&str, &str)]) -> (tempfile::TempDir, anyhow::Result<Report>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("knowledge");
        std::fs::create_dir_all(&root).unwrap();
        for (id, text) in pages {
            std::fs::write(root.join(format!("{id}.md")), text).unwrap();
        }
        let options = Options {
            vault_root: dir.path().join("knowledge"),
            out: dir.path().join("www"),
            repo_root: dir.path().to_path_buf(),
            with_rvdb: false,
            with_markdown_mirror: true,
            with_working_publish: false,
            publish_out: None,
            embed_endpoint: rvdb::DEFAULT_ENDPOINT.to_owned(),
            stale_after: None,
        };
        let result = run(&options, &vocab());
        (dir, result)
    }

    fn class_page(extra: &str) -> String {
        format!(
            "---\ntype: Class\npublic: true\nstatus: stable\ndomain: infrastructure\n{extra}---\nA page.\n"
        )
    }

    #[test]
    fn the_markdown_mirror_is_written_under_the_title_the_explorer_requests() {
        // The explorer fetches /api/markdown/<search-index title>.md; the title
        // can differ from the file name.
        let (dir, result) = build_pages(&[
            ("AI Agents", &class_page("title: ai agents\n")),
            ("A-B Testing", &class_page("title: A/B Testing\n")),
        ]);
        result.expect("builds");
        let md = dir.path().join("www/api/markdown");
        for name in [
            "AI Agents.md",
            "ai agents.md",
            "A-B Testing.md",
            "A___B Testing.md",
            "A%2FB Testing.md",
        ] {
            assert!(md.join(name).is_file(), "missing {name}");
        }
    }

    #[test]
    fn a_title_that_is_another_pages_name_is_not_an_alias() {
        // `bc-cryptographic-primitive` is titled like the page named
        // `Cryptographic Primitive`: the name stays that page's alone.
        let (dir, result) = build_pages(&[
            ("Cryptographic Primitive", &class_page("")),
            (
                "bc-cryptographic-primitive",
                &class_page(
                    "title: Cryptographic Primitive\nresource: urn:ngm:class:bc-cryptographic-primitive\n",
                ),
            ),
        ]);
        result.expect("builds instead of refusing on the shared title");
        let md = dir.path().join("www/api/markdown");
        assert!(md.join("bc-cryptographic-primitive.md").is_file());
        let owner = std::fs::read_to_string(md.join("Cryptographic Primitive.md")).unwrap();
        let other = std::fs::read_to_string(md.join("bc-cryptographic-primitive.md")).unwrap();
        assert_eq!(
            owner, other,
            "fixture bodies are identical; the claim is what is tested"
        );
    }

    #[test]
    fn the_markdown_mirror_states_a_leading_paragraph_definition_once() {
        let (dir, result) = build_pages(&[(
            "Once",
            &format!(
                "---\ntype: Class\npublic: true\nstatus: stable\ndomain: infrastructure\n---\n{}\n\nMore text.\n",
                "A page."
            ),
        )]);
        result.expect("builds");
        let text = std::fs::read_to_string(dir.path().join("www/api/markdown/Once.md")).unwrap();
        assert_eq!(text.matches("A page.").count(), 1, "{text}");
        assert!(text.contains("More text."));
    }

    #[test]
    fn a_title_slug_colliding_with_a_declared_slug_gets_its_own_file() {
        // The real pair: `ML Experiment Tracking` declares the slug that
        // `Experiment Tracking` derives from its title.
        let (dir, result) = build_pages(&[
            (
                "ML Experiment Tracking",
                &class_page(
                    "slug: experiment-tracking\nresource: urn:ngm:class:experiment-tracking\n",
                ),
            ),
            (
                "Experiment Tracking",
                &class_page("resource: urn:ngm:class:empirical-experimental-design-tracking\n"),
            ),
        ]);
        result.expect("the pair is disambiguated, not refused");
        let out = dir.path().join("www");
        let kept: Value = read_artifact(&out, "api/pages/experiment-tracking.json").unwrap();
        assert_eq!(kept["title"], "ML Experiment Tracking");
        let moved: Value = read_artifact(
            &out,
            "api/pages/empirical-experimental-design-tracking.json",
        )
        .unwrap();
        assert_eq!(moved["title"], "Experiment Tracking");

        // Every artefact the root marker records verifies against its file.
        let marker: Value = read_artifact(&out, ".generation.json").unwrap();
        for artifact in marker["artifacts"].as_array().unwrap() {
            let name = artifact["name"].as_str().unwrap();
            let bytes = std::fs::read(out.join(name)).unwrap();
            let sha = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&bytes));
            assert_eq!(artifact["sha256"], sha.as_str(), "{name}");
        }
    }

    #[test]
    fn an_unresolvable_collision_refuses_the_build_and_names_both_pages() {
        // `Foo` loses `foo` to the page declaring it and falls back to its
        // resource tail `bar` — which `Bar` already derives from its title.
        let (dir, result) = build_pages(&[
            (
                "Declared",
                &class_page("slug: foo\nresource: urn:ngm:class:declared\n"),
            ),
            ("Foo", &class_page("resource: urn:ngm:class:bar\n")),
            ("Bar", &class_page("resource: urn:ngm:class:bar-page\n")),
        ]);
        let error = result.expect_err("two pages claim api/pages/bar.json");
        let clash = error
            .downcast_ref::<OutputCollision>()
            .expect("a typed collision, for exit code 2");
        let text = clash.to_string();
        assert!(text.contains("api/pages/bar.json"), "{text}");
        assert!(text.contains("`Foo`") && text.contains("`Bar`"), "{text}");
        assert!(
            !dir.path().join("www").exists(),
            "nothing is promoted when the build refuses"
        );
    }

    // ── ADR-2125 item 4: the zero-unsatisfiable build gate ──────────────────

    fn build_with_disjointness(
        pages: &[(&str, String)],
    ) -> (tempfile::TempDir, anyhow::Result<Report>) {
        let vocab = Vocabulary::from_yaml_str(
            r#"
version: 3
namespace: "urn:ngm:class:"
types:
  Class: { owl: "owl:Class", required: [resource] }
relations:
  is-a:          { owl: "rdfs:subClassOf", characteristics: [transitive] }
  disjoint-with: { owl: "owl:disjointWith", status: provisional }
scalars:
  domain:     { type: text, enum: [infrastructure] }
"#,
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("knowledge");
        std::fs::create_dir_all(&root).unwrap();
        for (id, text) in pages {
            std::fs::write(root.join(format!("{id}.md")), text).unwrap();
        }
        let options = Options {
            vault_root: dir.path().join("knowledge"),
            out: dir.path().join("www"),
            repo_root: dir.path().to_path_buf(),
            with_rvdb: false,
            with_markdown_mirror: false,
            with_working_publish: false,
            publish_out: None,
            embed_endpoint: rvdb::DEFAULT_ENDPOINT.to_owned(),
            stale_after: None,
        };
        let result = run(&options, &vocab);
        (dir, result)
    }

    /// `Parent ⊐ A, B`, `A disjoint-with B`, and `P ⊑ A` (plus `P ⊑ B` when
    /// `clash`), with `Q ⊑ P` hanging below.
    fn disjoint_corpus(clash: bool) -> Vec<(&'static str, String)> {
        let p_parents = if clash {
            "[\"[[A]]\", \"[[B]]\"]"
        } else {
            "[\"[[A]]\"]"
        };
        vec![
            ("Parent", class_page("resource: urn:ngm:class:parent\n")),
            (
                "A",
                class_page(
                    "resource: urn:ngm:class:a\nis-a: [\"[[Parent]]\"]\ndisjoint-with: [\"[[B]]\"]\n",
                ),
            ),
            ("B", class_page("resource: urn:ngm:class:b\nis-a: [\"[[Parent]]\"]\n")),
            ("P", class_page(&format!("resource: urn:ngm:class:p\nis-a: {p_parents}\n"))),
            ("Q", class_page("resource: urn:ngm:class:q\nis-a: [\"[[P]]\"]\n")),
        ]
    }

    #[test]
    fn an_unsatisfiable_class_fails_the_build_naming_only_the_root_cause() {
        let (dir, result) = build_with_disjointness(&disjoint_corpus(true));
        let error = result.expect_err("P ⊑ A ⊓ B with A disjoint B must refuse the build");
        let text = error.to_string();
        assert!(text.contains("UNSATISFIABLE_CLASSES"), "{text}");
        assert!(text.contains("2 unsatisfiable"), "{text}");
        assert!(text.contains("/class/p"), "the root cause is named: {text}");
        let roots = text.split("root cause").nth(1).unwrap_or_default();
        assert!(
            !roots.contains("/class/q"),
            "Q is derived from P, not a root: {text}"
        );
        assert!(
            !dir.path().join("www").exists(),
            "nothing is promoted when the build refuses"
        );
    }

    #[test]
    fn a_satisfiable_disjointness_builds_and_emits_the_axiom() {
        let (dir, result) = build_with_disjointness(&disjoint_corpus(false));
        let report = result.expect("siblings A, B disjoint with no common subclass is fine");
        assert_eq!(report.unsatisfiable, [] as [String; 0]);
        let ttl = std::fs::read_to_string(dir.path().join("www/data/ontology.ttl")).unwrap();
        assert!(ttl.contains("owl:disjointWith ngm:b"), "{ttl}");
    }

    /// ADR-2124 end to end: one `defines-as` page, a real `vault build`. The
    /// derived membership lands in `ontology-inferred.ttl` only (decision 5),
    /// and the report carries the restriction mode and kept count.
    #[test]
    fn a_defined_class_is_classified_into_by_the_build() {
        let vocab = Vocabulary::from_yaml_str(
            r#"
version: 3
namespace: "urn:ngm:class:"
types:
  Class: { owl: "owl:Class", required: [resource] }
relations:
  is-a:       { owl: "rdfs:subClassOf", characteristics: [transitive] }
  has-part:   { owl: "vc:hasPart", restriction: true }
  defines-as: { owl: "owl:equivalentClass", status: provisional }
scalars:
  domain:     { type: text, enum: [infrastructure] }
"#,
        )
        .unwrap();
        let pages = [
            ("Robot", class_page("resource: urn:ngm:class:robot\n")),
            ("Gripper", class_page("resource: urn:ngm:class:gripper\n")),
            (
                "Arm",
                class_page(
                    "resource: urn:ngm:class:arm\nis-a: [\"[[Robot]]\"]\nhas-part: [\"[[Gripper]]\"]\n",
                ),
            ),
            (
                "Gripping Robot",
                class_page(
                    "resource: urn:ngm:class:gripping-robot\ndefines-as:\n  - \"[[Robot]]\"\n  - has-part: \"[[Gripper]]\"\n",
                ),
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("knowledge");
        std::fs::create_dir_all(&root).unwrap();
        for (id, text) in &pages {
            std::fs::write(root.join(format!("{id}.md")), text).unwrap();
        }
        let options = Options {
            vault_root: dir.path().join("knowledge"),
            out: dir.path().join("www"),
            repo_root: dir.path().to_path_buf(),
            with_rvdb: false,
            with_markdown_mirror: false,
            with_working_publish: false,
            publish_out: None,
            embed_endpoint: rvdb::DEFAULT_ENDPOINT.to_owned(),
            stale_after: None,
        };
        let report = run(&options, &vocab).expect("a defined class builds");
        assert_eq!(report.reasoner_mode, "relevant");
        assert_eq!(report.restrictions_kept, 1);
        assert_eq!(report.defined_classes, 1);
        let www = dir.path().join("www/data");
        let inferred = std::fs::read_to_string(www.join("ontology-inferred.ttl")).unwrap();
        assert!(
            inferred.contains("ngm:arm rdfs:subClassOf ngm:gripping-robot"),
            "{inferred}"
        );
        let asserted = std::fs::read_to_string(www.join("ontology.ttl")).unwrap();
        assert!(asserted.contains("owl:equivalentClass"), "{asserted}");
        assert!(!asserted.contains("ngm:gripping-robot ;\n    rdfs:subClassOf"));
        // The membership is an inferred link of the bundle too, not only a
        // triple of the reasoner's file.
        let scaffold: Value =
            read_artifact(&dir.path().join("www"), "data/scaffold-index.json").unwrap();
        let isup = &scaffold["classes"]["arm"]["isup"];
        assert_eq!(isup, &serde_json::json!(["gripping-robot"]), "{isup}");
        assert_eq!(
            scaffold["classes"]["arm"]["sup"],
            serde_json::json!(["robot"])
        );
    }

    #[test]
    fn a_corpus_without_definitions_reasons_with_skip() {
        let (_dir, report) = build_fixture();
        assert_eq!(report.reasoner_mode, "skip");
        assert_eq!(report.restrictions_kept, 0);
        assert_eq!(report.defined_classes, 0);
    }

    #[test]
    fn the_closure_and_the_reasoner_agree_on_the_taxonomy() {
        let (dir, report) = build_fixture();
        let scaffold: Value =
            read_artifact(&dir.path().join("www"), "data/scaffold-index.json").unwrap();
        assert_eq!(
            scaffold["classes"]["knowledge-graph"]["sup"][0],
            "root-concept"
        );
        assert_eq!(report.unsatisfiable, [] as [String; 0]);
    }

    #[test]
    fn the_prose_index_captures_the_current_landscape() {
        let (dir, _) = build_fixture();
        let prose: Value = read_artifact(&dir.path().join("www"), "data/prose-index.json").unwrap();
        assert_eq!(prose["pages"]["knowledge-graph"]["cl"], "Widely adopted.");
    }

    #[test]
    fn promotion_replaces_the_previous_bundle_wholesale() {
        let (dir, _) = build_fixture();
        let out = dir.path().join("www");
        std::fs::write(out.join("api/pages/stale.json"), "{}").unwrap();
        let options = Options {
            vault_root: dir.path().join("knowledge"),
            out: out.clone(),
            repo_root: dir.path().to_path_buf(),
            with_rvdb: false,
            with_markdown_mirror: false,
            with_working_publish: false,
            publish_out: None,
            embed_endpoint: rvdb::DEFAULT_ENDPOINT.to_owned(),
            stale_after: None,
        };
        run(&options, &vocab()).unwrap();
        assert!(!out.join("api/pages/stale.json").exists());
    }

    /// What is wrong with a private page is not told by the published report.
    #[test]
    fn the_published_report_counts_no_finding_on_a_private_page() {
        let findings = |noisy: bool| {
            let dir = tempfile::tempdir().unwrap();
            fixture_vault(dir.path());
            if noisy {
                std::fs::write(
                    dir.path().join("knowledge/Noisy.md"),
                    "---\ntype: Class\npublic: false\nresource: urn:ngm:class:noisy\nstatus: draft\n---\n- TODO water the fern\n",
                )
                .unwrap();
            }
            let vault = load_vault(&dir.path().join("knowledge")).unwrap();
            let raw = Corpus::build(&vault, &vocab());
            let local = validate::validate(&vault, &raw, &vocab());
            build_in(dir.path());
            let text = std::fs::read_to_string(dir.path().join("www/api/validation-report.json"));
            let published: serde_json::Value = serde_json::from_str(&text.unwrap()).unwrap();
            let counts =
                ["total_issues", "warnings", "info", "by_code"].map(|key| published[key].clone());
            (local.warnings().len(), counts)
        };
        let (quiet, noisy) = (findings(false), findings(true));
        assert!(
            noisy.0 > quiet.0,
            "the local report has the page's warnings"
        );
        assert_eq!(noisy.1, quiet.1);
    }

    #[test]
    fn a_validation_error_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        fixture_vault(dir.path());
        std::fs::write(
            dir.path().join("knowledge/Duplicate.md"),
            "---\ntype: Class\npublic: true\nresource: urn:ngm:class:root-concept\nstatus: draft\n---\n",
        )
        .unwrap();
        let out = dir.path().join("www");
        let options = Options {
            vault_root: dir.path().join("knowledge"),
            out: out.clone(),
            repo_root: dir.path().to_path_buf(),
            with_rvdb: false,
            with_markdown_mirror: false,
            with_working_publish: false,
            publish_out: None,
            embed_endpoint: rvdb::DEFAULT_ENDPOINT.to_owned(),
            stale_after: None,
        };
        assert!(run(&options, &vocab()).is_err());
        assert!(!out.exists());
    }

    #[test]
    fn the_timestamp_has_python_isoformat_shape() {
        let s = now_iso();
        assert!(s.ends_with("+00:00"), "{s}");
        assert_eq!(s.len(), "2026-09-22T00:00:00.000000+00:00".len(), "{s}");
    }
}
