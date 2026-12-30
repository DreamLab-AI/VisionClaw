//! The `vault` binary: contract C2's command surface.
//!
//! Every subcommand accepts `--json`, because the primary caller is an agent
//! in a Bash tool, not a person at a terminal. Exit codes are contractual:
//! `0` success, `1` a failed check or execution error, `2` a refused operation
//! or invalid argument.

#![deny(unsafe_code)]
#![warn(clippy::pedantic)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::OnceLock;

use anyhow::Context as _;
use clap::{Args, Parser, Subcommand};
use serde_json::json;
use vault::address::{Addresses, RELAY};
use vault::{
    build, certificate, conflicts, gate, model::Corpus, nostr, projection, propose, repair,
    validate, whelk,
};
use vault_core::page::{load_vault, Vault, VaultKind};
use vault_core::proposal::Level;
use vault_core::vocabulary::Vocabulary;

/// The one-line pointer `vault --help` prints for the verbs that moved to the
/// `ontomark` CLI (ADR-OM-005; ontomark `docs/DEPRECATION.md` §2.1, rows
/// VC-29/VC-30).
const MOVED_VERBS_HELP: &str =
    "Moved: `find`, `retrieve`, `tree`, `edit`, `create` and the ungoverned `apply <proposal.json>` now live in the `ontomark` CLI. `vault apply <case>` here applies only a forum case decided by a human (VisionClaw ADR-2234).";

/// The single door onto the sovereign corpus.
#[derive(Debug, Parser)]
#[command(name = "vault", version, about, long_about = None, after_help = MOVED_VERBS_HELP)]
struct Cli {
    /// The repository root holding `ontology/vocabulary.yaml`, `knowledge/`
    /// and `working/`. Defaults to the nearest ancestor that has one.
    #[arg(long, global = true)]
    repo: Option<PathBuf>,

    /// Emit machine-readable JSON instead of prose.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// OKF conformance, vocabulary agreement, link integrity and the public gate.
    Validate(ValidateArgs),
    /// Build a `PatchProposal` and post it as a forum 31402.
    Propose(ProposeArgs),
    /// Order `PatchProposal` JSON files by evidence sufficiency with the opt-in
    /// Jev option (`VISIONCLAW_JEV_PATCH_RANK=1`). Advisory: no write, no post,
    /// no approval. Without Jev the input order is kept.
    #[cfg(feature = "jev")]
    Rank(RankArgs),
    /// The forum governance panel the proposals are filed against.
    #[command(subcommand)]
    Panel(PanelCommand),
    /// The autonomous continuation gate.
    Gate(GateArgs),
    /// Semantic conflict detection.
    Conflicts(ConflictsArgs),
    /// Pages to one generation.
    Build(BuildArgs),
    /// Write an RDFS derivation certificate of the published graph (ADR-2147).
    ///
    /// The certificate is two tab-separated files, `asserted.tsv` and
    /// `derivations.tsv`, plus `asserted.sha256` and `scope.tsv`, in the
    /// `oo-cert/1` format. An independent checker (`oo-cert`, Lean 4,
    /// soundness theorem `OOCert.certificate_sound`) re-derives every line
    /// from its premises with no engine and no network. The report also
    /// states whether the certified named closure equals Whelk's.
    Certify(CertifyArgs),
    /// Apply a decided vault case (`vault-<digest>`): verify and admit the
    /// forum's decision, confirm it with the forum, write the page with a
    /// stamp citing the decision and the proposal, and post the forum's
    /// `applied` receipt (VisionClaw ADR-2234). Run it with the key that
    /// proposed the case. Unless the signed diff shows the whole page, the page
    /// must first pass `vault verify`'s whole check, or never have been
    /// reviewed. Exits 0 applied; 2 refused; 3 held, nothing written; 4 applied,
    /// but a person must look at something; 5 written, only the forum's receipt
    /// outstanding (run it again). Needs the `apply` build feature.
    Apply(ApplyArgs),
    /// Check every page stamped as reviewed (or the pages named): the stamp
    /// is well-formed, the page is the page it attests, and its decider is a
    /// human; with `--forum-api` or `--events` (the `apply` build), the cited
    /// decision exists, verifies, is by a human roster key, is in force and is
    /// bound to the cited proposal, the page is what the signed change gives, and
    /// so is each earlier version it was made from; and no reviewed change git
    /// history holds is missing from the page. Exits 0 only when every page
    /// checked is VERIFIED and at least one was; 3 when the forum could not be
    /// asked; 10 INVALID, 11 SUPERSEDED, 12 CONTENT UNPROVEN, 13 the same in a
    /// shallow clone, 14 UNVERIFIABLE OFFLINE, 15 a stable page with no review
    /// stamp, 16 nothing to check, 17 SIGNER UNKNOWN (not on a roster, or no
    /// roster), 18 EVENTS MISSING, 19 a page named that is NOT REVIEWED. Private pages are named only with
    /// `--show-private` (VisionClaw ADR-2234).
    Verify(VerifyArgs),
    /// Where the corpus is thin: linked pages with no source, pages nothing
    /// links to, and pages past their review date. Reads only. Private pages
    /// are counted, and named only with `--show-private`.
    Gaps(GapsArgs),
    /// Fix corpus defects in place.
    #[command(subcommand)]
    Repair(RepairCommand),
}

/// `vault rank` arguments.
#[cfg(feature = "jev")]
#[derive(Debug, clap::Args)]
struct RankArgs {
    /// `PatchProposal` JSON files (the `--json` output of `vault propose`).
    #[arg(required = true)]
    proposals: Vec<PathBuf>,
}

#[derive(Debug, Subcommand)]
enum PanelCommand {
    /// Publish the `ontology-governance` panel definition (kind 31400).
    ///
    /// The forum resolves a proposal's panel at
    /// `31400:<proposal author>:ontology-governance`, so this must be signed
    /// with the same key as `vault propose` — the same `--secret` /
    /// `VAULT_NOSTR_SECRET`, posted to the same relay with NIP-42 AUTH.
    /// Needs no repository.
    Publish(PanelPublishArgs),
}

#[derive(Debug, Args)]
struct PanelPublishArgs {
    /// Print the signed event instead of publishing it.
    #[arg(long)]
    dry_run: bool,
    /// The relay to publish to.
    #[arg(long, default_value = DEFAULT_RELAY, env = "VAULT_RELAY_URL", hide_env_values = true)]
    relay: String,
    /// The 32-byte hex secret key to sign with.
    #[arg(long, env = "VAULT_NOSTR_SECRET", hide_env_values = true)]
    secret: Option<String>,
}

#[derive(Debug, Subcommand)]
enum RepairCommand {
    /// Close or remove unmatched code-fence openers.
    Fences(RepairArgs),
    /// Rewrite Logseq outliner bodies (heading bullets, `{:height}` image
    /// sizing, repeated inlined lines) as Obsidian markdown.
    Bodies(BodiesArgs),
}

#[derive(Debug, Args)]
struct BodiesArgs {
    /// Which vault to convert: `knowledge`, `working` or `all`.
    #[arg(long, default_value = "all", value_parser = VAULT_VALUES)]
    vault: String,
    /// Compute everything, write nothing.
    #[arg(long)]
    dry_run: bool,
    /// Write nothing and exit 1 when any page still needs converting — the
    /// residue gate.
    #[arg(long)]
    check: bool,
    /// Write the converted page list here.
    #[arg(long)]
    report: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct RepairArgs {
    /// Which vault to repair: `knowledge`, `working` or `all`.
    #[arg(long, default_value = "all", value_parser = VAULT_VALUES)]
    vault: String,
    /// Compute everything, write nothing.
    #[arg(long)]
    dry_run: bool,
    /// Write the full change list here.
    #[arg(long)]
    report: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct VaultSelector {
    /// Which vault to read: `knowledge`, `working` or `all`.
    #[arg(long, default_value = "knowledge", value_parser = VAULT_VALUES)]
    vault: String,
}

impl VaultSelector {
    fn kinds(&self) -> Vec<VaultKind> {
        vault_kinds(&self.vault)
    }
}

/// The three legal `--vault` values. Used as clap's `value_parser` on every
/// subcommand, so an unknown value is rejected by the parser (exit 2) rather
/// than silently falling through to `knowledge`.
pub(crate) const VAULT_VALUES: [&str; 3] = ["knowledge", "working", "all"];

/// The vaults a `--vault` value names.
///
/// `all` means BOTH, everywhere — earlier commands accepted the
/// word and quietly run `knowledge/` only, which is the worst of the three
/// possible behaviours: it looks like it did what you asked.
///
/// The `_` arm is `knowledge` because the parser has already rejected anything
/// that is not one of [`VAULT_VALUES`]; it is not a silent default.
fn vault_kinds(value: &str) -> Vec<VaultKind> {
    match value.trim().to_ascii_lowercase().as_str() {
        "working" => vec![VaultKind::Working],
        "all" => vec![VaultKind::Knowledge, VaultKind::Working],
        _ => vec![VaultKind::Knowledge],
    }
}

#[derive(Debug, Args)]
struct ValidateArgs {
    #[command(flatten)]
    selector: VaultSelector,
    /// Treat warnings as failures.
    #[arg(long)]
    strict: bool,
}

#[derive(Debug, Args)]
struct CertifyArgs {
    /// The directory to write the certificate into (created if absent).
    #[arg(long)]
    out: PathBuf,
}

/// The relay `propose` and `panel publish` post to when neither `--relay` nor
/// `VAULT_RELAY_URL` names one.
const DEFAULT_RELAY: &str = "ws://localhost:7777";

#[derive(Debug, Args)]
struct ProposeArgs {
    /// The subject: a page id, title or `resource` IRI.
    iri: String,
    /// How far-reaching the change is.
    #[arg(long, default_value = "content")]
    level: String,
    /// Why the proposer believes the change is right.
    #[arg(long, default_value = "")]
    hypothesis: String,
    /// The proposed page in full, or a DIRECTORY of them.
    ///
    /// A file whose frontmatter declares a `title` no page has, with a subject
    /// that names no existing page by id or title, is a **creation**
    /// (`kind: "create"`, diffed against `/dev/null`); apply it with
    /// `ontomark create`.
    ///
    /// A directory is a manifest: one `*.md` per page, named by page id
    /// (`<root>/<id>.md`, mirroring the vault root), and the result is ONE grouped
    /// proposal whose `diff` is a multi-file unified diff. That is how a
    /// decision spanning 513 pages goes through the gate once instead of 513
    /// times. A manifest entry identical to the corpus is dropped; one naming a
    /// page the vault does not hold refuses the proposal, unless it declares
    /// `title: <that id>`, which makes it a creation.
    #[arg(long)]
    diff: Option<PathBuf>,
    /// Show the whole page in the diff its reviewer signs, not only the lines
    /// around the change. For a page `vault verify` cannot verify (it was edited
    /// by hand, a stamp is gone, its history or events are lost): `vault apply`
    /// changes such a page only when its signer was shown all of it. The proposal
    /// then says what `vault verify` says of the page, which signed changes are
    /// not on it, and which lines no signed change made; that takes --forum-api
    /// or --events.
    #[arg(long)]
    whole_page: bool,
    /// With --whole-page: check the page's signed events against the forum's API
    /// and relay (`--relay`). Needs the `apply` build.
    #[arg(long, env = "FORUM_API_URL", hide_env_values = true)]
    forum_api: Option<String>,
    /// With --whole-page: check them against a directory of signed events. Needs
    /// the `apply` build.
    #[arg(long, conflicts_with = "forum_api")]
    events: Option<PathBuf>,
    /// A grouped proposal's title. Its subject IRI is
    /// `urn:ngm:proposal:<slug of title>`; without it, the positional subject
    /// is slugged instead. Ignored for a single-page proposal.
    #[arg(long)]
    title: Option<String>,
    /// The proposing actor.
    #[arg(long, default_value = "process:vault/1.0")]
    proposer: String,
    /// Print the signed event instead of publishing it.
    #[arg(long)]
    dry_run: bool,
    /// Write the two derivation certificates the proposal was assessed from
    /// (`base/`, `proposed/`) and `consequences.json` into this directory, for
    /// the reviewer to re-check with `oo-cert` (ADR-2147).
    #[arg(long)]
    certificate_dir: Option<PathBuf>,
    /// The relay to publish to.
    #[arg(long, default_value = DEFAULT_RELAY, env = "VAULT_RELAY_URL", hide_env_values = true)]
    relay: String,
    /// The 32-byte hex secret key to sign with.
    #[arg(long, env = "VAULT_NOSTR_SECRET", hide_env_values = true)]
    secret: Option<String>,
}

/// `vault apply` arguments.
#[derive(Debug, Args)]
struct ApplyArgs {
    /// The case id, `vault-<64 hex>` (what `vault propose` printed).
    case: String,
    /// The applier's own data directory: its case store, request journal and
    /// lock. Not the server's.
    #[arg(long, env = "VAULT_APPLY_DATA_DIR")]
    data_dir: PathBuf,
    /// The forum's API origin (https://, or http:// on a loopback host).
    #[arg(long, env = "FORUM_API_URL", hide_env_values = true)]
    forum_api: Option<String>,
    /// The forum relay.
    #[arg(long, default_value = DEFAULT_RELAY, env = "VAULT_RELAY_URL", hide_env_values = true)]
    relay: String,
    /// The 32-byte hex secret of the key that proposed the case.
    #[arg(long, env = "VAULT_NOSTR_SECRET", hide_env_values = true)]
    secret: Option<String>,
    /// Apply a decision signed by a custodial (agent-held) roster key, with no
    /// human signer. Development vaults only: refused when a production
    /// profile is declared, and never enabled by an environment variable.
    /// The page's stamp and the case's record say "no human signer".
    #[arg(long)]
    allow_no_human_signer: bool,
}

/// `vault verify` arguments.
#[derive(Debug, Args)]
struct VerifyArgs {
    /// Page ids to check; every page stamped as reviewed when none.
    pages: Vec<String>,
    /// Check the cited events against the forum's API (https://, or http://
    /// on a loopback host) and relay (`--relay`). Needs the `apply` build.
    #[arg(long, env = "FORUM_API_URL", hide_env_values = true)]
    forum_api: Option<String>,
    /// The forum relay, with `--forum-api`.
    #[arg(long, default_value = DEFAULT_RELAY, env = "VAULT_RELAY_URL", hide_env_values = true)]
    relay: String,
    /// Check the cited events against a directory of signed events (`*.json`,
    /// one event or an array each). Needs the `apply` build.
    #[arg(long, conflicts_with = "forum_api")]
    events: Option<PathBuf>,
    /// A key to sign the forum API's NIP-98 tokens with (a fresh one if not
    /// given).
    #[arg(long, env = "VAULT_NOSTR_SECRET", hide_env_values = true)]
    secret: Option<String>,
    /// Name private pages in the output (by default they are shown as
    /// `private:<hash of the id>`).
    #[arg(long)]
    show_private: bool,
}

/// `vault gaps` arguments.
#[derive(Debug, Args)]
struct GapsArgs {
    #[command(flatten)]
    selector: VaultSelector,
    /// Name at most this many pages per list. The counts are always complete.
    #[arg(long, default_value_t = 20)]
    limit: usize,
    /// Name private pages too (by default they are only counted).
    #[arg(long)]
    show_private: bool,
}

#[derive(Debug, Args)]
struct GateArgs {
    #[command(flatten)]
    selector: VaultSelector,
    /// `quick` (validate only) or `full` (+ conflicts + Whelk).
    #[arg(long, default_value = "quick")]
    tier: String,
}

#[derive(Debug, Args)]
struct ConflictsArgs {
    #[command(flatten)]
    selector: VaultSelector,
    /// The severity at or above which a conflict fails the run.
    #[arg(long, default_value = "high")]
    severity: String,
}

#[derive(Debug, Args)]
struct BuildArgs {
    /// The bundle destination.
    #[arg(long)]
    out: PathBuf,
    /// Which vault to build: `knowledge`, `working` or `all`.
    ///
    /// `all` keeps the ontology projections on `knowledge/` — OWL membership is
    /// not a per-page decision — and widens the `publish/` staging to
    /// `working/`'s `public: true` pages.
    #[arg(long, default_value = "knowledge", value_parser = VAULT_VALUES)]
    vault: String,
    /// Print the counts after the build.
    #[arg(long)]
    stats: bool,
    /// Write the `publish/` staging to this directory instead of `<out>/publish`.
    ///
    /// For a publication step that promotes the markdown separately from the
    /// C3 bundle; the credential gate applies either way.
    #[arg(long)]
    publish_out: Option<PathBuf>,
    /// Embed the corpus and emit the portable `ontology-corpus.records.jsonl`. Requires the
    /// embedder; the rest of the build works without it.
    #[arg(long)]
    with_rvdb: bool,
    /// Also emit `api/markdown/` — the title-form markdown mirror. Off by
    /// default: no consumer, 124 MB, and the Pages budget is 1 GB.
    #[arg(long)]
    with_markdown_mirror: bool,
    /// The Xinference endpoint used by `--with-rvdb`.
    #[arg(
        long,
        default_value = build::rvdb::DEFAULT_ENDPOINT,
        env = "VAULT_EMBED_ENDPOINT",
        hide_env_values = true
    )]
    embed_endpoint: String,
    /// An expiry to stamp into `.generation.json`.
    #[arg(long)]
    stale_after: Option<String>,
}

/// The addresses of this run, once its command line is read.
static ADDRESSES: OnceLock<Addresses> = OnceLock::new();

/// `text` without the addresses of the relay and the forum.
fn hide(text: &str) -> String {
    match ADDRESSES.get() {
        Some(addresses) => addresses.hide(text),
        None => text.to_owned(),
    }
}

/// The relay and the forum that `command` was given.
fn addresses(command: &Command) -> (Option<&str>, Option<&str>) {
    match command {
        Command::Panel(PanelCommand::Publish(args)) => (Some(&args.relay), None),
        Command::Propose(args) => (Some(&args.relay), args.forum_api.as_deref()),
        Command::Apply(args) => (Some(&args.relay), args.forum_api.as_deref()),
        Command::Verify(args) => (Some(&args.relay), args.forum_api.as_deref()),
        _ => (None, None),
    }
}

/// The error stream for the log. The libraries behind `vault apply` name the relay
/// and the forum in their lines; each line comes in one piece.
#[cfg(feature = "apply")]
struct LogWithoutAddresses;

#[cfg(feature = "apply")]
impl std::io::Write for LogWithoutAddresses {
    fn write(&mut self, line: &[u8]) -> std::io::Result<usize> {
        std::io::stderr().write_all(hide(&String::from_utf8_lossy(line)).as_bytes())?;
        Ok(line.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        std::io::stderr().flush()
    }
}

fn main() -> ExitCode {
    // The server library logs through `log`; without a logger its warnings
    // and errors were lost. Warnings and above
    // by default, `RUST_LOG` to change it; always to stderr.
    #[cfg(feature = "apply")]
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .target(env_logger::Target::Pipe(Box::new(LogWithoutAddresses)))
        .init();
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("vault: {}", hide(&format!("{e:#}")));
            #[cfg(feature = "shared-layout")]
            if e.downcast_ref::<ontomark_compile::profile::LayoutError>()
                .is_some()
            {
                return ExitCode::from(2);
            }
            ExitCode::from(1)
        }
    }
}

/// Find the repository root: the nearest ancestor with `ontology/vocabulary.yaml`.
fn resolve_repo(explicit: Option<&Path>) -> anyhow::Result<(PathBuf, Vocabulary)> {
    let start = match explicit {
        Some(p) => p.to_path_buf(),
        None => std::env::current_dir()?,
    };
    #[cfg(not(feature = "shared-layout"))]
    let (path, vocab) = Vocabulary::discover(&start).with_context(|| {
        format!(
            "looking for ontology/vocabulary.yaml from {}",
            start.display()
        )
    })?;
    #[cfg(feature = "shared-layout")]
    let (path, vocab) = {
        let path = ontomark_compile::input::vocabulary::Vocabulary::discover_path(&start)
            .with_context(|| {
                format!(
                    "looking for ontology/vocabulary.yaml from {}",
                    start.display()
                )
            })?;
        let vocab = Vocabulary::load(&path)?;
        (path, vocab)
    };
    let root = path
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or(start);
    #[cfg(feature = "shared-layout")]
    ontomark_compile::profile::Layout::default().validate(&root)?;
    Ok((root, vocab))
}

fn load(root: &Path, kinds: &[VaultKind]) -> anyhow::Result<Vec<Vault>> {
    kinds
        .iter()
        .map(|kind| {
            let dir = root.join(kind.dir_name());
            load_vault(&dir).with_context(|| format!("loading {}", dir.display()))
        })
        .collect()
}

/// `vault apply`: the one implementation lives in the VisionClaw server
/// library (`services::vault_apply`); this is its command line.
#[cfg(feature = "apply")]
fn apply_case(root: &Path, args: &ApplyArgs, json_out: bool) -> anyhow::Result<ExitCode> {
    use visionclaw_server::services::vault_apply::{
        apply_vault_case, VaultApplyConfig, VaultApplyOutcome,
    };
    let secret = args
        .secret
        .clone()
        .context("a signing key is required: --secret or VAULT_NOSTR_SECRET (the key that proposed the case)")?;
    let cfg = VaultApplyConfig {
        data_dir: args.data_dir.clone(),
        repo_root: root.to_path_buf(),
        vault_dir: root.join(VaultKind::Knowledge.dir_name()),
        forum_api: args.forum_api.clone(),
        relay_url: args.relay.clone(),
        secret_hex: secret,
        allow_no_human_signer: args.allow_no_human_signer,
    };
    if args.allow_no_human_signer {
        eprintln!(
            "{}",
            visionclaw_server::services::vault_apply::NO_HUMAN_SIGNER_WARNING
        );
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let report = runtime
        .block_on(apply_vault_case(&cfg, &args.case))
        .map_err(anyhow::Error::msg)?;
    let mut value = serde_json::to_value(&report)?;
    if let Some(addresses) = ADDRESSES.get() {
        addresses.hide_in(&mut value);
    }
    emit(json_out, &value, || {
        match &report.outcome {
            VaultApplyOutcome::Applied {
                case_id,
                page,
                decision_event_id,
                proposal_event_id,
                state,
                note,
            } => {
                println!("applied {case_id}: page {page} is {state}, citing decision {decision_event_id} and proposal {proposal_event_id}; the forum accepted the applied receipt from this key");
                if let Some(n) = note {
                    println!("  note: {}", hide(n));
                }
            }
            VaultApplyOutcome::AlreadyApplied { case_id } => {
                println!("{case_id} was already applied; nothing written or posted")
            }
            VaultApplyOutcome::Refused {
                case_id,
                code,
                reason,
            } => println!("REFUSED {case_id} [{code}]: {}", hide(reason)),
            VaultApplyOutcome::Held {
                case_id,
                class,
                reason,
                written,
            } => println!(
                "HELD {case_id} [{class}] ({}): {}",
                if *written {
                    "the page is written; only the receipt is outstanding"
                } else {
                    "nothing was written"
                },
                hide(reason)
            ),
        }
        for n in &report.needs_person {
            println!("NEEDS A PERSON {}: {}", n.case_id, hide(&n.reason));
        }
        for f in &report.kept_files {
            println!("NEEDS A PERSON: a run that stopped left somebody else's save of a page in {f}; put it where it belongs");
        }
        for f in &report.removed_temporary_files {
            println!("removed {f}, a temporary file left by a run that stopped");
        }
    })?;
    Ok(ExitCode::from(report.exit_code()))
}

/// The decision of a change git history holds for `page` that is not on it.
fn review_taken_away(page: &vault_core::page::Page) -> Result<Option<String>, String> {
    let own = vault_core::apply::decision_stamps(&page.source).unwrap_or_default();
    Ok(vault::history::reviews_of(&page.path)?
        .into_iter()
        .find(|r| !own.iter().any(|s| s.case == r.case))
        .map(|r| r.decision))
}

/// What the signer of a change that shows the whole of `page` is told of it.
fn page_check(
    page: &vault_core::page::Page,
    roster: &vault_core::roster::Roster,
    args: &ProposeArgs,
) -> anyhow::Result<vault_core::proposal::PageCheck> {
    let check = if args.forum_api.is_none() && args.events.is_none() {
        propose::page_check(page, roster, None)
    } else {
        with_events(
            &Events {
                forum_api: args.forum_api.as_ref(),
                relay: &args.relay,
                directory: args.events.as_ref(),
                secret: args.secret.as_ref(),
            },
            |events| propose::page_check(page, roster, Some(events)),
        )?
    };
    check.map_err(|why| {
        anyhow::anyhow!(
            "nothing can be said of `{}` to whoever signs a change to all of it: {why}",
            page.id
        )
    })
}

/// `vault verify`: the offline checks here, the events through the server
/// library when asked (the `apply` build).
fn verify_cmd(
    root: &Path,
    vocab: &Vocabulary,
    args: &VerifyArgs,
    json_out: bool,
) -> anyhow::Result<ExitCode> {
    use vault::verify::Verdict;
    let dir = root.join(VaultKind::Knowledge.dir_name());
    let (pages, unreadable) = vault::verify::load_pages(&dir).map_err(anyhow::Error::msg)?;
    let roster = vault_core::roster::Roster::load(root).map_err(anyhow::Error::msg)?;
    let rules = vault_core::visibility::Rules::for_page(VaultKind::Knowledge, Some(vocab));
    let is_public = |p: &vault_core::page::Page| p.is_public(rules);
    let mut history = vault::history::GitHistory::new(&dir, args.pages.is_empty());
    let reports = match (&args.forum_api, &args.events) {
        (None, None) => vault::verify::verify_pages(
            &pages,
            &unreadable,
            &args.pages,
            &roster,
            is_public,
            &mut history,
            None,
        ),
        (forum_api, events) => with_events(
            &Events {
                forum_api: forum_api.as_ref(),
                relay: &args.relay,
                directory: events.as_ref(),
                secret: args.secret.as_ref(),
            },
            |check| {
                vault::verify::verify_pages(
                    &pages,
                    &unreadable,
                    &args.pages,
                    &roster,
                    is_public,
                    &mut history,
                    Some(check),
                )
            },
        )?,
    };
    let reports = match reports {
        Ok(reports) => reports,
        // A page named that is not there: the command is refused.
        Err(why) => {
            eprintln!("vault: {why}");
            return Ok(ExitCode::from(2));
        }
    };
    let unreviewed = if args.pages.is_empty() {
        vault::verify::stable_without_review(&pages, &roster, &mut history)
    } else {
        0
    };
    let count = |label: &str| {
        reports
            .iter()
            .filter(|r| r.verdict.label() == label)
            .count()
    };
    let (
        verified,
        superseded,
        unproven,
        unchecked,
        missing,
        unknown,
        offline,
        unreviewed_named,
        invalid,
        unread,
    ) = (
        count("VERIFIED"),
        count("SUPERSEDED"),
        count("CONTENT UNPROVEN"),
        count("NOT CHECKED"),
        count("EVENTS MISSING"),
        count("SIGNER UNKNOWN"),
        count("UNVERIFIABLE OFFLINE"),
        count("NOT REVIEWED"),
        count("INVALID"),
        count("HISTORY NOT READ"),
    );
    let reason = |r: &vault::verify::PageReport| {
        r.verdict
            .reason()
            .map(|why| hide(&why.shown(r.public, args.show_private)))
    };
    let rows: Vec<serde_json::Value> = reports
        .iter()
        .map(|r| {
            json!({
                "page": vault::verify::display_name(r, args.show_private),
                "verdict": r.verdict.label(),
                "reason": reason(r),
                "events": match &r.verdict {
                    Verdict::Verified { source } | Verdict::ContentUnproven { source, .. } => Some(hide(source)),
                    _ => None,
                },
                "superseded_by": match &r.verdict {
                    Verdict::Superseded { by } => Some(by),
                    Verdict::UnverifiableOffline { missing } => missing.as_ref(),
                    _ => None,
                },
                "shallow_clone": matches!(r.verdict, Verdict::ContentUnproven { shallow: true, .. }),
            })
        })
        .collect();
    if let Some(why) = history.unread() {
        eprintln!(
            "WARNING: the vault's git history could not be read ({why}): a page that was put back to an earlier version, \
             or lost its stamps, is not seen"
        );
    }
    let exit = vault::verify::exit_code(&reports, unreviewed);
    let value = json!({
        "pages": rows,
        "verified": verified,
        "superseded": superseded,
        "content_unproven": unproven,
        "not_checked": unchecked,
        "events_missing": missing,
        "signer_unknown": unknown,
        "unverifiable_offline": offline,
        "not_reviewed": unreviewed_named,
        "invalid": invalid,
        "history_not_read": unread,
        "stable_without_review": unreviewed,
        "exit_code": exit,
    });
    emit(json_out, &value, || {
        for r in &reports {
            let name = vault::verify::display_name(r, args.show_private);
            match &r.verdict {
                Verdict::Verified { source } => println!(
                    "VERIFIED {name} (the page is what the signed change gives; events: {})", hide(source)
                ),
                Verdict::Superseded { by } => println!(
                    "SUPERSEDED {name}: a change to it was signed and still stands (decision {by}), and is not on the \
                     page; the page was put back to an earlier version, or a stamp was taken away"
                ),
                Verdict::ContentUnproven { source, shallow: true } => println!(
                    "CONTENT UNPROVEN {name}: this is a shallow clone, and the page the signed change was made to is \
                     not in the part of the history it has (events: {}); run `git fetch --unshallow` and verify \
                     again",
                    hide(source)
                ),
                Verdict::ContentUnproven { source, shallow: false } => println!(
                    "CONTENT UNPROVEN {name}: a human signed a change to this page (events: {}), but the page it \
                     was made to is not in the git history here, so the content was compared with nothing and may have \
                     been edited by hand",
                    hide(source)
                ),
                Verdict::UnverifiableOffline { missing: Some(by) } => println!(
                    "UNVERIFIABLE OFFLINE {name}: git history holds a reviewed change to it (decision {by}) that is not \
                     on the page now; whether it still stands was not asked, so check it against the forum"
                ),
                Verdict::UnverifiableOffline { missing: None } => println!(
                    "UNVERIFIABLE OFFLINE {name}: the stamp is consistent with the page; its decision was not fetched \
                     or verified, so it is still only a claim"
                ),
                Verdict::NotReviewed => println!(
                    "NOT REVIEWED {name}: no stamp of it, and none in its git history that stands, says anybody \
                     reviewed it"
                ),
                Verdict::NotChecked(_)
                | Verdict::HistoryUnread(_)
                | Verdict::EventsMissing(_)
                | Verdict::SignerUnknown { .. }
                | Verdict::Invalid(_) => {
                    println!("{} {name}: {}", r.verdict.label(), reason(r).unwrap_or_default())
                }
            }
        }
        println!(
            "{verified} verified, {superseded} superseded, {unproven} content unproven, {unchecked} not checked, {missing} \
             events missing, {unknown} signer unknown, {offline} unverifiable offline, {unreviewed_named} not reviewed, \
             {invalid} invalid, {unread} with no history read"
        );
        if reports.is_empty() {
            println!("nothing was checked: no page has a review stamp");
        }
        match unreviewed {
            0 => {}
            1 => println!("1 page says `status: stable` with no review stamp; nothing here says who made it so"),
            n => println!("{n} pages say `status: stable` with no review stamp; nothing here says who made them so"),
        }
    })?;
    Ok(ExitCode::from(exit))
}

/// `vault gaps`: three ranked lists per vault. Always exits 0: a gap is a
/// question for a person, not a failure.
fn gaps_cmd(
    root: &Path,
    vocab: &Vocabulary,
    args: &GapsArgs,
    json_out: bool,
) -> anyhow::Result<ExitCode> {
    use vault::gaps::{Gap, Listed};
    let named = |list: &Listed| -> Vec<Gap> {
        let private: &[Gap] = if args.show_private {
            &list.private
        } else {
            &[]
        };
        list.public
            .iter()
            .take(args.limit)
            .chain(private.iter().take(args.limit))
            .cloned()
            .collect()
    };
    let now = time::OffsetDateTime::now_utc();
    let vaults = load(root, &args.selector.kinds())?;
    let found: Vec<_> = vaults
        .iter()
        .map(|v| (v.kind.dir_name(), vault::gaps::find(v, vocab, now)))
        .collect();
    let lists = |g: &vault::gaps::Gaps| {
        [
            (
                "unsourced",
                "linked to, but naming no source",
                g.unsourced.clone(),
            ),
            ("orphaned", "linked to by no other page", g.orphaned.clone()),
            ("overdue", "past their review date", g.overdue.clone()),
            (
                "unreadable_date",
                "with a review date that is not a date",
                g.unreadable_date.clone(),
            ),
        ]
    };
    let value: serde_json::Map<String, serde_json::Value> = found
        .iter()
        .map(|(name, gaps)| {
            let mut out = serde_json::Map::new();
            out.insert("pages".into(), json!(gaps.pages));
            for (key, _, list) in lists(gaps) {
                let pages: Vec<_> = named(&list)
                    .iter()
                    .map(|g| json!({ "path": g.path, "links": g.links, "stale_after": g.stale_after }))
                    .collect();
                out.insert(
                    key.into(),
                    json!({ "public": list.public.len(), "private": list.private.len(), "listed": pages }),
                );
            }
            ((*name).to_owned(), out.into())
        })
        .collect();
    emit(json_out, &value.into(), || {
        for (name, gaps) in &found {
            println!("{name}: {} pages", gaps.pages);
            for (key, meaning, list) in lists(gaps) {
                println!(
                    "  {key}: {} public, {} private ({meaning})",
                    list.public.len(),
                    list.private.len()
                );
                for g in named(&list) {
                    match (key, &g.stale_after) {
                        ("unsourced", _) => println!("    {} ({} links)", g.path, g.links),
                        ("overdue" | "unreadable_date", Some(date)) => {
                            println!("    {} ({date})", g.path);
                        }
                        _ => println!("    {}", g.path),
                    }
                }
            }
        }
    })?;
    Ok(ExitCode::SUCCESS)
}

/// Where the signed events behind a stamp are read.
struct Events<'a> {
    forum_api: Option<&'a String>,
    relay: &'a str,
    directory: Option<&'a PathBuf>,
    secret: Option<&'a String>,
}

/// `ask`, with the events behind each stamp through the server library's
/// verifier.
#[cfg(feature = "apply")]
fn with_events<T>(
    from: &Events<'_>,
    ask: impl FnOnce(&mut dyn vault::verify::EventCheck) -> T,
) -> anyhow::Result<T> {
    use visionclaw_server::services::vault_verify::{EventSource, VaultVerifier};
    struct Check<'a> {
        runtime: &'a tokio::runtime::Runtime,
        verifier: &'a VaultVerifier,
    }
    impl vault::verify::EventCheck for Check<'_> {
        fn check(
            &mut self,
            page_id: &str,
            stamp: &vault_core::apply::DecisionStamp,
        ) -> Result<vault::verify::Backing, vault::verify::NotBacked> {
            self.runtime.block_on(self.verifier.check(page_id, stamp))
        }
    }
    let source = match from.directory {
        Some(dir) => EventSource::Directory(dir.clone()),
        None => EventSource::Forum {
            api: from.forum_api.cloned(),
            relay_url: from.relay.to_owned(),
            secret_hex: from.secret.cloned(),
        },
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let verifier = runtime
        .block_on(VaultVerifier::connect(source))
        .map_err(anyhow::Error::msg)?;
    let answer = ask(&mut Check {
        runtime: &runtime,
        verifier: &verifier,
    });
    runtime.block_on(verifier.close());
    Ok(answer)
}

/// Without the `apply` build the events cannot be checked: the offline
/// checks are this build's; the decision chain's verification and "in
/// force" are the server library's.
#[cfg(not(feature = "apply"))]
fn with_events<T>(
    from: &Events<'_>,
    _ask: impl FnOnce(&mut dyn vault::verify::EventCheck) -> T,
) -> anyhow::Result<T> {
    let Events {
        forum_api,
        relay,
        directory,
        secret,
    } = from;
    let _ = (forum_api, relay, directory, secret);
    anyhow::bail!(
        "--forum-api and --events need a vault built with `--features apply` (the decision chain is verified and \
         judged in force by the VisionClaw server library); without them this build checks the stamps offline"
    )
}

/// `vault apply` in a build without the `apply` feature.
#[cfg(not(feature = "apply"))]
fn apply_case(_root: &Path, args: &ApplyArgs, _json_out: bool) -> anyhow::Result<ExitCode> {
    anyhow::bail!(
        "vault apply {} needs a vault built with `--features apply` (it links the VisionClaw server library); this \
         build does not include it",
        args.case
    )
}

fn emit(json: bool, value: &serde_json::Value, prose: impl FnOnce()) -> anyhow::Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(value)?);
    } else {
        prose();
    }
    Ok(())
}

// One arm per subcommand. Splitting it would scatter the CLI's dispatch table
// across several functions and make the surface harder to read, not easier.
#[allow(clippy::too_many_lines)]
fn run() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse();
    let (relay, forum) = addresses(&cli.command);
    let _ = ADDRESSES.set(Addresses::new(relay, forum));
    // The one subcommand that touches no corpus: it must work from anywhere.
    if let Command::Panel(PanelCommand::Publish(args)) = &cli.command {
        return panel_publish(args, cli.json);
    }
    // Like `panel publish`, ranking reads only the files it is given.
    #[cfg(feature = "jev")]
    if let Command::Rank(args) = &cli.command {
        return vault::jev_rank::run(&args.proposals, cli.json);
    }
    let (root, vocab) = resolve_repo(cli.repo.as_deref())?;

    match &cli.command {
        #[cfg(feature = "jev")]
        Command::Rank(_) => unreachable!("handled before the repository is resolved"),
        Command::Validate(args) => {
            let mut failed = false;
            let mut reports = serde_json::Map::new();
            let roster = vault_core::roster::Roster::load(&root).map_err(anyhow::Error::msg)?;
            for vault in load(&root, &args.selector.kinds())? {
                let corpus = Corpus::build(&vault, &vocab);
                let report = validate::validate_with(&vault, &corpus, &vocab, &roster);
                failed |=
                    !report.errors().is_empty() || (args.strict && !report.warnings().is_empty());
                if !cli.json {
                    println!(
                        "[{}] {} pages, {} with ontology, {} public — {} errors, {} warnings",
                        vault.kind.dir_name(),
                        report.total_pages,
                        report.pages_with_ontology,
                        report.public_pages,
                        report.errors().len(),
                        report.warnings().len()
                    );
                    for issue in report.errors().iter().take(30) {
                        println!("  {issue}");
                    }
                }
                reports.insert(
                    vault.kind.dir_name().to_owned(),
                    serde_json::to_value(report.detailed())?,
                );
            }
            emit(cli.json, &serde_json::Value::Object(reports), || {})?;
            Ok(ExitCode::from(u8::from(failed)))
        }

        Command::Propose(args) => {
            const KEY_REQUIRED: &str = "a signing key is required: --secret or VAULT_NOSTR_SECRET";
            let level: Level = args.level.parse().map_err(anyhow::Error::msg)?;
            // The signing key FIRST, before the vault is even loaded.
            //
            // The signed event IS the artefact, so a postable proposal without a
            // key cannot be produced at any level. Resolving it last meant a
            // whole batch paid for the corpus load, the conflict detector and
            // Whelk and *then* failed on a missing environment variable. The
            // cheapest check that can refuse the command belongs at the front.
            //
            // The one exception is a `--dry-run`: a grouped proposal is never
            // signed (`nostr::action_request` refuses it until the consumer
            // applies multi-page proposals atomically), and its dry run is how
            // the unsigned group is inspected, so it must not demand a key.
            // Whether the proposal is grouped is only known once it is built,
            // so a keyless single-page dry run is refused after the build.
            let key = match &args.secret {
                Some(secret) => {
                    Some(nostr::signing_key_from_hex(secret).map_err(anyhow::Error::msg)?)
                }
                None if args.dry_run => None,
                None => anyhow::bail!(KEY_REQUIRED),
            };
            let vault = load(&root, &[VaultKind::Knowledge])?
                .into_iter()
                .next()
                .context("no knowledge vault")?;
            let corpus = Corpus::build(&vault, &vocab);
            // The base generation the proposal applies to — `+dirty` when the
            // corpus it read has uncommitted changes, exactly as `vault build`
            // marks its bundle.
            let dirty = build::generation::git_dirty(
                &root,
                &[&root.join("knowledge"), &root.join("ontology")],
            );
            let generation =
                build::generation::generation_id(&build::generation::git_sha(&root), dirty);
            let roster = vault_core::roster::Roster::load(&root).map_err(anyhow::Error::msg)?;
            let options = propose::Options {
                subject: args.iri.clone(),
                title: args.title.clone(),
                level,
                hypothesis: args.hypothesis.clone(),
                diff_source: args.diff.clone(),
                proposer: args.proposer.clone(),
                now: time::OffsetDateTime::now_utc(),
                whole_page: args.whole_page,
                roster,
            };
            let built =
                propose::build_with_certificates(&vault, &corpus, &vocab, &generation, &options)?;
            let mut built = built;
            if args.whole_page {
                if let Some(page) = vault.get(&built.proposal.page) {
                    let mut check = page_check(page, &options.roster, args)?;
                    // Signed and published: the reason names the settings, not the addresses.
                    if let Some(addresses) = ADDRESSES.get() {
                        check.reason = addresses.hide_whole(&check.reason);
                    }
                    if check.verdict == "UNVERIFIABLE OFFLINE" {
                        eprintln!(
                            "WARNING: the signed events were not asked for, so whoever signs is told only that `{}` is \
                             {}; if it is not in order, `vault apply` will refuse the change. Give --forum-api or \
                             --events",
                            page.id, check.verdict
                        );
                    }
                    built.proposal = built.proposal.with_page_check(check);
                }
            } else {
                for page in built.proposal.pages.iter().filter_map(|id| vault.get(id)) {
                    match review_taken_away(page) {
                        Ok(None) => {}
                        Err(why) => eprintln!(
                            "WARNING: the git history of `{}` could not be read ({why}); `vault apply` will refuse this \
                             change until it can be",
                            page.id
                        ),
                        Ok(Some(decision)) => eprintln!(
                            "WARNING: git history holds a reviewed change to `{}` (decision {decision}) that is not on \
                             the page now: it was put back to an earlier version, or a stamp was taken away. Unless that \
                             decision was overturned, `vault apply` will refuse this change; run `vault verify`, or \
                             propose it with --whole-page",
                            page.id
                        ),
                    }
                }
            }
            if let Some(dir) = &args.certificate_dir {
                let (base, proposed) = built
                    .write_certificates(dir)
                    .with_context(|| format!("writing certificates to {}", dir.display()))?;
                eprintln!(
                    "certificates: base {} derivations, proposed {} derivations, in {}",
                    base.derivations,
                    proposed.derivations,
                    dir.display()
                );
            }
            let proposal = built.proposal;

            // A progress note, not output: stderr, so `--json` stdout stays
            // exactly one JSON document.
            if proposal.is_grouped() {
                eprintln!(
                    "grouped proposal: {} pages, subject `{}`",
                    proposal.pages.len(),
                    proposal.iri
                );
            }
            if !proposal.is_postable() {
                let value = serde_json::to_value(&proposal)?;
                emit(cli.json, &value, || {
                    println!("BLOCKED — not posted:");
                    for blocker in &proposal.blockers {
                        println!("  {blocker}");
                    }
                })?;
                return Ok(ExitCode::from(1));
            }

            // A grouped dry run emits the unsigned group: the inspection the
            // grouped-signing refusal points at. `signed: false` and no `event`
            // say plainly that nothing here could be posted.
            if args.dry_run && proposal.is_grouped() {
                let value = json!({ "proposal": proposal, "case_id": vault_core::apply::case_id_for(&proposal), "signed": false });
                emit(cli.json, &value, || {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&proposal).unwrap_or_default()
                    );
                    println!("UNSIGNED — grouped proposals are not signed or posted");
                })?;
                return Ok(ExitCode::SUCCESS);
            }

            let key = key.context(KEY_REQUIRED)?;
            let pubkey = nostr::public_key_hex(&key);
            let created_at =
                u64::try_from(time::OffsetDateTime::now_utc().unix_timestamp()).unwrap_or_default();
            let unsigned = nostr::action_request(&proposal, &pubkey, created_at)
                .map_err(anyhow::Error::msg)?;
            let signed = nostr::sign(unsigned, &key).map_err(anyhow::Error::msg)?;
            let case_id = vault_core::apply::case_id_for(&proposal);

            if args.dry_run {
                let value = json!({ "proposal": proposal, "case_id": case_id, "event": signed });
                emit(cli.json, &value, || {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&signed).unwrap_or_default()
                    );
                })?;
                return Ok(ExitCode::SUCCESS);
            }

            let id = nostr::publish(&signed, &args.relay, Some(&key))?;
            let value = json!({ "proposal": proposal, "case_id": case_id, "event_id": id });
            emit(cli.json, &value, || {
                println!("posted 31402 {id} to {RELAY}");
                println!("case {case_id}");
            })?;
            Ok(ExitCode::SUCCESS)
        }

        Command::Certify(args) => {
            // The same graph `vault build` publishes as `data/ontology.ttl`:
            // the knowledge vault, projected, attributed, public pages only.
            let vault = load(&root, &[VaultKind::Knowledge])?
                .into_iter()
                .next()
                .context("no knowledge vault")?;
            let raw = Corpus::build(&vault, &vocab);
            let pages_dir = root.join(VaultKind::Knowledge.dir_name());
            let excluded = projection::excluded_identities(&pages_dir)?;
            let corpus = projection::project(&raw, &excluded)?;
            let roster = build::attribution::Roster::discover(&root);
            let graph = build::turtle::build_graph_attributed(&corpus, &vocab, true, &roster);
            let dirty = build::generation::git_dirty(
                &root,
                &[&root.join("knowledge"), &root.join("ontology")],
            );
            let generation =
                build::generation::generation_id(&build::generation::git_sha(&root), dirty);

            let started = std::time::Instant::now();
            let cert = certificate::certify(&graph);
            let certify_ms = started.elapsed().as_millis();
            let summary = cert
                .write(&args.out, &generation)
                .with_context(|| format!("writing certificate to {}", args.out.display()))?;

            // The parity the decision rests on: the certified named closure
            // is Whelk's, on this corpus, today.
            let reasoning = whelk::reason(&graph)?;
            let whelk_closure: std::collections::BTreeSet<(String, String)> =
                reasoning.inferred.iter().cloned().collect();
            let certified = cert.named_subclass_closure();
            let parity = certified == whelk_closure;
            let value = json!({
                "generation": generation,
                "dir": args.out,
                "certificate": summary,
                "certify_ms": certify_ms,
                "whelk_inferred": whelk_closure.len(),
                "certified_named_subsumptions": certified.len(),
                "whelk_parity": parity,
                "check_with": format!(
                    "oo-cert {}/asserted.tsv {}/derivations.tsv",
                    args.out.display(),
                    args.out.display()
                ),
            });
            emit(cli.json, &value, || {
                println!(
                    "certificate {}: {} asserted, {} derivations ({}), in {} ms",
                    args.out.display(),
                    summary.asserted,
                    summary.derivations,
                    summary
                        .by_rule
                        .iter()
                        .map(|(r, n)| format!("{r} {n}"))
                        .collect::<Vec<_>>()
                        .join(", "),
                    certify_ms
                );
                println!(
                    "named closure: {} certified, {} from Whelk — {}",
                    certified.len(),
                    whelk_closure.len(),
                    if parity { "identical" } else { "DIFFERENT" }
                );
            })?;
            Ok(if parity {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }

        Command::Panel(_) => unreachable!("handled before the repository is resolved"),
        Command::Apply(args) => apply_case(&root, args, cli.json),
        Command::Verify(args) => verify_cmd(&root, &vocab, args, cli.json),
        Command::Gaps(args) => gaps_cmd(&root, &vocab, args, cli.json),

        Command::Gate(args) => {
            let tier = gate::Tier::parse(&args.tier);
            let vault = load(&root, &args.selector.kinds())?
                .into_iter()
                .next()
                .context("no vault selected")?;
            let corpus = Corpus::build(&vault, &vocab);
            let roster = vault_core::roster::Roster::load(&root).map_err(anyhow::Error::msg)?;
            let report = validate::validate_with(&vault, &corpus, &vocab, &roster);
            let graph = (tier == gate::Tier::Full && report.errors().is_empty())
                .then(|| build::turtle::build_graph(&corpus, &vocab, false));
            let verdict = gate::run(&report, &corpus, graph.as_ref(), tier);
            let value = serde_json::to_value(&verdict)?;
            emit(cli.json, &value, || {
                println!(
                    "[gate:{}] {} — {}",
                    verdict.tier,
                    verdict.gate.to_uppercase(),
                    verdict.caveat
                );
                for check in &verdict.checks {
                    println!("  [{}] {}: {}", check.status, check.name, check.detail);
                }
            })?;
            Ok(ExitCode::from(
                u8::try_from(verdict.exit_code()).unwrap_or(1),
            ))
        }

        Command::Conflicts(args) => {
            let vault = load(&root, &args.selector.kinds())?
                .into_iter()
                .next()
                .context("no vault selected")?;
            let corpus = Corpus::build(&vault, &vocab);
            let report = conflicts::analyse(&corpus, &args.severity);
            let value = serde_json::to_value(&report)?;
            emit(cli.json, &value, || {
                println!("Conflicts: {} total", report.summary.total);
                for conflict in report.conflicts.iter().take(40) {
                    println!(
                        "  [{:?}] {}: {}",
                        conflict.severity, conflict.kind, conflict.detail
                    );
                }
            })?;
            Ok(ExitCode::from(
                u8::try_from(report.exit_code()).unwrap_or(1),
            ))
        }

        Command::Build(args) => {
            // The ontology projections are always built from ONE vault: OWL,
            // the indexes and the graph tiers are `knowledge/`'s by definition.
            // `--vault all` widens the `publish/` staging to `working/`'s
            // `public: true` pages, which is the only thing "both vaults" can
            // mean for a build.
            let kinds = vault_kinds(&args.vault);
            let kind = if kinds == [VaultKind::Working] {
                VaultKind::Working
            } else {
                VaultKind::Knowledge
            };
            let options = build::Options {
                with_working_publish: kinds.contains(&VaultKind::Working)
                    && kind == VaultKind::Knowledge,
                publish_out: args.publish_out.clone(),
                vault_root: root.join(kind.dir_name()),
                out: args.out.clone(),
                repo_root: root.clone(),
                with_rvdb: args.with_rvdb,
                with_markdown_mirror: args.with_markdown_mirror,
                embed_endpoint: args.embed_endpoint.clone(),
                stale_after: args.stale_after.clone(),
            };
            let report = match build::run(&options, &vocab) {
                Ok(report) => report,
                Err(e) => {
                    // A credential on a page selected for publication is not a
                    // generic failure: it is the corpus refusing to publish
                    // something it must not. Exit 2 denotes this refusal.
                    if let Some(secrets) = e.downcast_ref::<build::publish::SecretsFound>() {
                        eprintln!("vault: {secrets}");
                        return Ok(ExitCode::from(2));
                    }
                    // Two artefacts claiming one output path: the same refusal
                    // class — the corpus does not permit this build as it stands.
                    if let Some(clash) = e.downcast_ref::<build::OutputCollision>() {
                        eprintln!("vault: {clash}");
                        return Ok(ExitCode::from(2));
                    }
                    // A definition the reasoner would not finish on (ADR-2124):
                    // refused before reasoning, same refusal class.
                    if let Some(cap) = e.downcast_ref::<vault::whelk::ReasoningError>() {
                        eprintln!("vault: {cap}; no bundle written");
                        return Ok(ExitCode::from(2));
                    }
                    return Err(e);
                }
            };
            let value = serde_json::to_value(&report)?;
            emit(cli.json || args.stats, &value, || {
                println!(
                    "{} -> {} ({} artefact(s) written)",
                    report.generation.id,
                    report.out.display(),
                    report.written
                );
                for (vault, counts) in &report.published {
                    println!(
                        "  published {vault}: {} of {} page(s)",
                        counts.published, counts.considered
                    );
                }
            })?;
            // "Nothing built" is a failure, not a success. A build that writes
            // no artefact and exits 0 is indistinguishable from one that worked.
            anyhow::ensure!(
                report.written > 0,
                "the build wrote no artefacts to {}; refusing to report success",
                report.out.display()
            );
            Ok(ExitCode::SUCCESS)
        }

        Command::Repair(RepairCommand::Bodies(args)) => {
            let vaults: Vec<&str> = vault_kinds(&args.vault)
                .into_iter()
                .map(VaultKind::dir_name)
                .collect();
            let report = vault::bodies::run(&vault::bodies::Options {
                scopes: repair::scopes_for(&root, &vaults),
                dry_run: args.dry_run || args.check,
            })?;
            if let Some(path) = &args.report {
                let mut text = serde_json::to_string_pretty(&report)?;
                text.push('\n');
                std::fs::write(path, text)
                    .with_context(|| format!("writing {}", path.display()))?;
            }
            let value = serde_json::to_value(&report)?;
            emit(cli.json, &value, || {
                let verb = if args.check {
                    "need converting"
                } else if args.dry_run {
                    "would be converted"
                } else {
                    "converted"
                };
                println!(
                    "{} page(s) examined, {} {verb}",
                    report.pages_examined, report.pages_converted
                );
                for change in report.changes.iter().take(10) {
                    println!("  {}/{}", change.vault, change.id);
                }
                if report.changes.len() > 10 {
                    println!(
                        "  … {} more; pass --report for the full list",
                        report.changes.len() - 10
                    );
                }
            })?;
            if args.check && report.pages_converted > 0 {
                return Ok(ExitCode::FAILURE);
            }
            Ok(ExitCode::SUCCESS)
        }

        Command::Repair(RepairCommand::Fences(args)) => {
            let vaults: Vec<&str> = vault_kinds(&args.vault)
                .into_iter()
                .map(VaultKind::dir_name)
                .collect();
            let report = repair::run(&repair::Options {
                scopes: repair::scopes_for(&root, &vaults),
                dry_run: args.dry_run,
            })?;
            if let Some(path) = &args.report {
                let mut text = serde_json::to_string_pretty(&report)?;
                text.push('\n');
                std::fs::write(path, text)
                    .with_context(|| format!("writing {}", path.display()))?;
            }
            let value = serde_json::to_value(&report)?;
            emit(cli.json, &value, || {
                println!(
                    "{} page(s) examined, {} repaired: {} spurious opener(s) removed, \
                     {} closing fence(s) inserted{}",
                    report.pages_examined,
                    report.pages_repaired,
                    report.openers_removed,
                    report.closers_inserted,
                    if args.dry_run { " (dry run)" } else { "" }
                );
                for change in report.changes.iter().take(10) {
                    println!("  {}/{}: {:?}", change.vault, change.id, change.action);
                }
                if report.changes.len() > 10 {
                    println!(
                        "  … {} more; pass --report for the full list",
                        report.changes.len() - 10
                    );
                }
                if !report.ambiguous.is_empty() {
                    println!(
                        "  {} page(s) NOT repaired — the unmatched marker closes the code \
                         above it, so the missing one is earlier in the file and a human \
                         has to place it. These still fail UNTERMINATED_FENCE, by design.",
                        report.ambiguous.len()
                    );
                    for a in report.ambiguous.iter().take(5) {
                        println!("    {}/{}:{}", a.vault, a.id, a.line);
                    }
                }
            })?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// `vault panel publish`: sign the `ontology-governance` 31400 with the
/// proposing key and post it (or, with `--dry-run`, print it).
fn panel_publish(args: &PanelPublishArgs, json_out: bool) -> anyhow::Result<ExitCode> {
    let secret = args
        .secret
        .clone()
        .context("a signing key is required: --secret or VAULT_NOSTR_SECRET")?;
    let key = nostr::signing_key_from_hex(&secret).map_err(anyhow::Error::msg)?;
    let pubkey = nostr::public_key_hex(&key);
    let created_at =
        u64::try_from(time::OffsetDateTime::now_utc().unix_timestamp()).unwrap_or_default();
    let unsigned = nostr::panel_definition(&pubkey, created_at).map_err(anyhow::Error::msg)?;
    let signed = nostr::sign(unsigned, &key).map_err(anyhow::Error::msg)?;
    let address = nostr::panel_address(&pubkey);

    if args.dry_run {
        let value = json!({ "address": address, "event": signed });
        emit(json_out, &value, || {
            println!(
                "{}",
                serde_json::to_string_pretty(&signed).unwrap_or_default()
            );
        })?;
        return Ok(ExitCode::SUCCESS);
    }

    let id = nostr::publish(&signed, &args.relay, Some(&key))?;
    let value = json!({ "address": address, "event_id": id });
    emit(json_out, &value, || {
        println!("posted 31400 {id} ({address}) to {RELAY}");
    })?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parse a CLI line the way the binary does, so a rejected value is
    /// observable in a unit test.
    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("vault").chain(args.iter().copied()))
    }

    #[test]
    fn an_unknown_vault_value_is_rejected_on_every_subcommand() {
        // It used to fall through to `knowledge` and do real work under a name
        // the operator did not ask for. Three silent-success defects in this
        // crate were all of that shape: a value the tool did not understand,
        // treated as a default, reported as a success.
        for args in [
            vec!["validate", "--vault", "bogus"],
            vec!["build", "--out", "/tmp/x", "--vault", "bogus"],
            vec!["repair", "fences", "--vault", "bogus"],
            vec!["gate", "--vault", "bogus"],
        ] {
            let error = parse(&args).expect_err(&format!("{args:?} must be rejected"));
            assert_eq!(
                error.kind(),
                clap::error::ErrorKind::InvalidValue,
                "{args:?} -> {error}"
            );
            // clap renders an InvalidValue as exit 2, which is the contract.
            assert_eq!(error.exit_code(), 2, "{args:?}");
        }
        // The ungoverned `apply <proposal.json> --expect …` moved too. The
        // name now belongs to the governed `vault apply <case>` (ADR-2234),
        // which takes no `--expect`: the old invocation is still refused
        // (exit 2) before anything is read or written.
        let error = parse(&["apply", "proposal.json", "--expect", "docs=1"])
            .expect_err("the old apply must be rejected");
        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::UnknownArgument,
            "{error}"
        );
        assert_eq!(error.exit_code(), 2);
    }

    #[test]
    fn the_three_legal_vault_values_are_accepted_everywhere() {
        for vault in VAULT_VALUES {
            for args in [
                vec!["validate", "--vault", vault],
                vec!["build", "--out", "/tmp/x", "--vault", vault],
                vec!["repair", "fences", "--vault", vault],
            ] {
                assert!(parse(&args).is_ok(), "{args:?} must be accepted");
            }
        }
    }

    #[test]
    fn retired_migration_command_is_rejected() {
        let error = parse(&["migrate", "--fences-to-properties"]).unwrap_err();
        assert_eq!(error.kind(), clap::error::ErrorKind::InvalidSubcommand);
    }

    /// The six verbs ported to `ontomark` are gone from this binary: each is
    /// an unknown subcommand (exit 2), not a silently different behaviour.
    #[test]
    fn the_verbs_moved_to_ontomark_are_rejected() {
        for args in [
            vec!["find", "--query", "x"],
            vec!["retrieve", "Knowledge Graph"],
            vec!["tree", "Spatial Computing"],
            vec!["edit", "Knowledge Graph", "--set", "status=stable"],
            vec!["create", "staged.md", "--expect", "docs=1"],
        ] {
            let error = parse(&args).expect_err(&format!("{args:?} must be rejected"));
            assert_eq!(
                error.kind(),
                clap::error::ErrorKind::InvalidSubcommand,
                "{args:?} -> {error}"
            );
            assert_eq!(error.exit_code(), 2, "{args:?}");
        }
    }

    #[test]
    fn help_points_at_ontomark_for_the_moved_verbs() {
        use clap::CommandFactory;
        let help = Cli::command().render_long_help().to_string();
        assert!(help.contains(MOVED_VERBS_HELP), "{help}");
        for verb in ["find", "retrieve", "tree", "edit", "create", "apply"] {
            assert!(help.contains(verb), "the pointer must name `{verb}`");
        }
    }

    #[test]
    fn the_vault_selector_maps_to_kinds() {
        let all = VaultSelector {
            vault: "all".into(),
        };
        assert_eq!(all.kinds().len(), 2);
        let working = VaultSelector {
            vault: "working".into(),
        };
        assert_eq!(working.kinds(), vec![VaultKind::Working]);
        let default = VaultSelector {
            vault: "knowledge".into(),
        };
        assert_eq!(default.kinds(), vec![VaultKind::Knowledge]);
    }

    #[test]
    fn the_cli_parses_every_subcommand() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    /// `--help` prints what the environment holds for an argument unless told not to.
    #[test]
    fn help_does_not_print_a_secret_of_the_environment() {
        fn secrets(command: &clap::Command) -> usize {
            let named = command.get_arguments().filter(|arg| {
                let name = arg.get_env().map(|n| n.to_string_lossy().into_owned());
                name.is_some_and(|n| ["SECRET", "KEY", "TOKEN"].iter().any(|w| n.contains(w)))
            });
            let here = named.map(|arg| {
                let of = command.get_name();
                assert!(arg.is_hide_env_values_set(), "{of}: {}", arg.get_id());
            });
            here.count() + command.get_subcommands().map(secrets).sum::<usize>()
        }
        use clap::CommandFactory;
        assert_eq!(secrets(&Cli::command()), 4);
    }

    /// Each variable that an argument reads is a secret or an address, which can carry
    /// a password or a key, and `--help` prints the value of none. One that may be
    /// printed is named here.
    #[test]
    fn help_prints_the_value_of_no_variable_but_the_data_directory() {
        fn printed(command: &clap::Command, names: &mut Vec<String>) {
            for arg in command.get_arguments() {
                if let Some(name) = arg.get_env().filter(|_| !arg.is_hide_env_values_set()) {
                    names.push(name.to_string_lossy().into_owned());
                }
            }
            for command in command.get_subcommands() {
                printed(command, names);
            }
        }
        use clap::CommandFactory;
        let mut names = Vec::new();
        printed(&Cli::command(), &mut names);
        assert_eq!(names, ["VAULT_APPLY_DATA_DIR"]);
    }
}
