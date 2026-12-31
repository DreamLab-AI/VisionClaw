//! `vault apply`: the governed application of a vault case (VisionClaw
//! ADR-2234, proposed 2026-12-21).
//!
//! A vault case is one `PatchProposal` that `vault propose` signed as a
//! kind-31402 under the case id `vault-<digest>` and that a human decided
//! on the forum with a kind-31403. Applying it changes one shared fact: the
//! page in the corpus checkout, written with a `verified` stamp that cites the
//! decision and the proposal ([`vault_core::apply::apply_promotion`]). This
//! module is the one implementation that decides whether that may happen and
//! records that it did; the `vault` command line (`vault apply <case>`, cargo
//! feature `apply`) calls [`apply_vault_case`], and nothing else applies a
//! vault case.
//!
//! It uses the server's own parts, never a second copy of them: the request
//! journal and the case lifecycle store (its single writer), the claim and
//! re-admission the elevation actors use
//! ([`case_application::claim_for_application`], whose admission is
//! [`crate::handlers::enrichment_proposals_handler::admit_signed_decision`]),
//! and the confirmation with the forum at the point of use
//! ([`case_application::confirm_at_point_of_use`]).
//!
//! ## In order
//!
//! 1. The case id must be `vault-<64 hex>`; the request is read from the
//!    applier's journal, or fetched from the relay (kind 31402, `d` = the case,
//!    signed by the applier's own key, which raised the case and is the only
//!    agent the forum lets post its receipt), verified, and bound to the case
//!    ([`vault_core::apply::bind_request`]); the case is opened `pending`.
//! 2. The forum's first-order decision is verified, admitted and recorded
//!    (`pending → approved`, or `rejected`/`reviewed`).
//! 3. The claim (`approved → applying`) and the re-admission.
//! 4. The page is read and the change computed against it (binding the
//!    request to the bytes about to be written).
//!    Unless its diff shows the whole page, the page must also pass `vault
//!    verify`'s whole check: be what signed changes made it, or never reviewed.
//! 5. The confirmation with the forum, immediately before the write.
//! 6. The page is written atomically ([`crate::services::vault_files`]): the
//!    page that was there is compared as it is replaced, and put back when it
//!    is not the one the change was computed against. Only the run holding the
//!    vault's lock writes.
//! 7. `applying → elevating` ("written"), with the page and the SHA-256 of
//!    the bytes written.
//! 8. The forum's receipt stages `consumer-received` then `applied`, each
//!    noted on the case.
//! 9. `elevating → elevated` ("receipted").
//!
//! A run that stops anywhere is recovered by running again: an `applying`
//! case left by a run that died (only one run holds the data directory's
//! lock) is failed as interrupted and retried, and the page itself says
//! whether it was written (it cites the decision or not), so nothing is
//! applied twice; an `elevating` case is confirmed with the forum again and
//! then posts what the forum has not accepted; an `elevated` case is answered
//! "already applied" and nothing is posted. A page that keeps a change whose
//! decision was overturned is reported on every run until a person takes the
//! change out.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use log::{info, warn};
use nostr_bbs_core::event::NostrEvent;
use vault_core::apply::{
    apply_promotion, bind_request, carries_change, change_is_left, cites_decision, decision_stamps,
    digest_of_case_id, page_digest, shows_whole_page, Citation, DecisionStamp,
};
use vault_core::history;
use vault_core::page::Page;
use vault_core::proposal::PatchProposal;
use vault_core::verify::{
    changed_since, check_before_writing, dropped_by_whole_page, last_proven_version, verify_page,
    Backing, EventCheck, NotBacked, PageHistory, Reason, Verdict, KEEPS_OVERTURNED,
    NO_HUMAN_SIGNER, UNGOVERNED_REVIEW, VERIFIED,
};

use crate::actors::case_application::{self, Claimed, PointOfUse};
use crate::adapters::sqlite_enrichment_repository::lifecycle::{
    recorded_request_id, CaseState, DecisionProvenance, ProcessMarker,
};
use crate::adapters::sqlite_enrichment_repository::{
    ApprovalRule, EnrichmentProposal, SqliteEnrichmentRepository,
};
use crate::handlers::enrichment_proposals_handler::{admit_signed_decision, DecisionAuthority};
use crate::services::acsp::forum_confirmation::{
    self, FailureClass, ForumFailure, ForumHealth, LiveForum, ReceiptAnswer,
};
use crate::services::signed_decision::{
    AgentOnlyPolicy, ApproverLabel, ApproverRoster, VerifiedDecision, DECIDED_AFTER_EXPIRY,
    EXPIRED_CODE,
};
use crate::services::vault_files::{
    fault_point, sweep_temporary_files, write_page, Swept, VaultLock,
};
use crate::services::vault_verify::check_stamp;
use crate::utils::log_filter::{forum_addresses, origin, origins_only, stored_reason};
use crate::utils::sole_process::HeldLock;

/// The category a vault case is stored under.
pub const VAULT_CASE_CATEGORY: &str = "vault_promotion";

/// The class of a page written whose receipt the forum refuses as a repeat.
const RECEIPT_UNKNOWN: &str = "receipt-unknown";

/// The case-body key holding the receipt stages the forum has accepted.
pub const RECEIPT_STAGES_KEY: &str = "forum_receipt_stages";

/// The case-body key holding what this applier was about to write
/// ([`WriteIntent`]), recorded before the write
/// (`SqliteEnrichmentRepository::note_write_intent`).
pub const WRITE_INTENT_KEY: &str = "vault_write_intent";

/// This applier's own record of the page it wrote for a case.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WriteIntent {
    /// The digest the page's own stamp attests
    /// ([`vault_core::apply::Applied::page_digest`]).
    pub attested: String,
    /// The digest of the page's bytes as written: the `base` a later change
    /// to exactly that page commits to.
    pub written: String,
    /// The decision the page cites.
    pub decision: String,
    /// The stamp written, for as long as the page must carry it (absent from a
    /// record made before it was kept).
    #[serde(default)]
    pub stamp: Option<DecisionStamp>,
}

impl WriteIntent {
    fn of(applied: &vault_core::apply::Applied, citation: &Citation) -> Self {
        Self {
            attested: applied.page_digest.clone(),
            written: page_digest(Some(&applied.text)),
            decision: citation.decision_event_id.clone(),
            stamp: decision_stamps(&applied.text)
                .ok()
                .and_then(|mut s| s.pop()),
        }
    }

    fn recorded(case: &EnrichmentProposal) -> Option<Self> {
        serde_json::from_value(case.proposal_json.get(WRITE_INTENT_KEY)?.clone()).ok()
    }
}

/// What one `vault apply` needs.
#[derive(Debug, Clone)]
pub struct VaultApplyConfig {
    /// The applier's own data directory: its lifecycle store
    /// (`enrichment.sqlite3`), its request journal (`acsp-requests/`) and the
    /// lock that lets one run at a time use them. Not the server's data
    /// directory: a second process on one store is unsupported.
    pub data_dir: PathBuf,
    /// The corpus checkout's root (it holds `ontology/attribution.yaml`).
    pub repo_root: PathBuf,
    /// The knowledge vault's page directory (`<id>.md` pages).
    pub vault_dir: PathBuf,
    /// The forum's API origin (`FORUM_API_URL`), validated as the server
    /// validates it.
    pub forum_api: Option<String>,
    /// The forum relay's websocket URL.
    pub relay_url: String,
    /// The 64-hex secret of the key that proposed the case (`vault propose`'s
    /// `VAULT_NOSTR_SECRET`).
    pub secret_hex: String,
    /// The command line's `--allow-no-human-signer`: apply a decision whose
    /// signer in force is a custodial (agent) roster key. Off by default, and
    /// set only by that flag (no environment variable enables it); refused
    /// when a production profile is declared ([`no_human_signer_policy`]).
    pub allow_no_human_signer: bool,
}

/// The custodial policy of one `vault apply` run.
/// By default it is [`AgentOnlyPolicy::refused`], whatever the build and
/// environment: a tool that writes shared facts applies only a human's
/// decision. With the command line's `--allow-no-human-signer` a custodial
/// approval is admitted, unless `production` (the process's
/// [`crate::config::security_profile::production_determination`]) says a
/// production profile is declared, in which case the run is refused.
pub fn no_human_signer_policy(
    allow: bool,
    production: &crate::config::security_profile::ProductionDetermination,
) -> Result<AgentOnlyPolicy, String> {
    if !allow {
        return Ok(AgentOnlyPolicy::refused());
    }
    if production.production {
        return Err(format!(
            "--allow-no-human-signer is refused: a production profile is declared ({}); in production only a human's \
             decision is applied",
            production.from
        ));
    }
    Ok(AgentOnlyPolicy {
        allowed: true,
        production: false,
        overridden: true,
    })
}

/// The warning `vault apply --allow-no-human-signer` gives before it runs.
pub const NO_HUMAN_SIGNER_WARNING: &str = "WARNING: --allow-no-human-signer is set: a decision signed by a custodial \
     (agent-held) roster key will be applied with NO HUMAN SIGNER. The page's stamp and the case's record say \
     'no human signer'. This breaks the estate's rule that a shared fact changes only on a human-signed decision; use \
     it only on a development vault.";

/// What `vault apply` came to, for the command line.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum VaultApplyOutcome {
    /// The page was written (or found written) and the forum holds the
    /// `applied` receipt.
    Applied {
        case_id: String,
        page: String,
        decision_event_id: String,
        proposal_event_id: String,
        /// The page's promotion state now.
        state: String,
        /// "confirmed by API only", when the relay could not be consulted.
        note: Option<String>,
    },
    /// Applied by an earlier run; nothing was written or posted.
    AlreadyApplied { case_id: String },
    /// Not applied, for a reason a run again will not change by itself.
    Refused {
        case_id: String,
        code: String,
        reason: String,
    },
    /// Not applied (or written but not yet receipted) for a reason that can
    /// clear: the forum unreachable, misconfigured, or disagreeing for now.
    /// `written` says which.
    Held {
        case_id: String,
        class: String,
        reason: String,
        written: bool,
    },
}

/// One `vault apply` run: the case's outcome, and what the run found about
/// the rest of this data directory and the vault.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VaultApplyReport {
    /// What became of the case asked for.
    #[serde(flatten)]
    pub outcome: VaultApplyOutcome,
    /// Cases this applier recorded as written but not yet receipted whose
    /// decision the forum no longer holds in force: each page keeps a change
    /// that now cites an overturned decision, and a person must look.
    pub needs_person: Vec<NeedsPerson>,
    /// Temporary files a run that stopped left in the vault, removed now.
    pub removed_temporary_files: Vec<String>,
    /// Files left by a run that stopped that hold another writer's save: a
    /// person must put it where it belongs.
    pub kept_files: Vec<String>,
}

/// A written case a person must look at.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NeedsPerson {
    pub case_id: String,
    pub reason: String,
}

impl VaultApplyReport {
    /// The command line's exit status: the outcome's, or 4 when the case was
    /// applied but a person must look at something else the run found.
    pub fn exit_code(&self) -> u8 {
        match self.outcome.exit_code() {
            0 if !self.needs_person.is_empty() || !self.kept_files.is_empty() => 4,
            code => code,
        }
    }
}

impl VaultApplyOutcome {
    /// The command line's exit status: 0 applied, 2 refused, 3 held with
    /// nothing written (the forum could not be asked, or has not settled: run
    /// again later), 4 applied, but the forum's receipt is in a state running
    /// again does not change, 5 the page is written and only the forum's
    /// receipt is outstanding (run again later).
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Applied { .. } | Self::AlreadyApplied { .. } => 0,
            Self::Refused { .. } => 2,
            Self::Held { class, .. } if class == RECEIPT_UNKNOWN => 4,
            Self::Held { written: true, .. } => 5,
            Self::Held { .. } => 3,
        }
    }
}

fn refused(case_id: &str, code: &str, reason: impl Into<String>) -> VaultApplyOutcome {
    VaultApplyOutcome::Refused {
        case_id: case_id.to_string(),
        code: code.to_string(),
        reason: reason.into(),
    }
}

fn held(case_id: &str, f: &ForumFailure) -> VaultApplyOutcome {
    held_at(case_id, f, false)
}

/// Held for `f`, the page `written` already or not.
fn held_at(case_id: &str, f: &ForumFailure, written: bool) -> VaultApplyOutcome {
    VaultApplyOutcome::Held {
        case_id: case_id.to_string(),
        class: f.class.as_str().to_string(),
        reason: f.why.clone(),
        written,
    }
}

/// An event's `created_at` as the stamp writes it.
pub(crate) fn rfc3339(seconds: u64) -> String {
    chrono::DateTime::from_timestamp(seconds.min(i64::MAX as u64) as i64, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Apply vault case `case_id` (the module documentation's steps). `Err` only
/// when the applier's own store, journal, lock or key cannot be used.
pub async fn apply_vault_case(
    cfg: &VaultApplyConfig,
    case_id: &str,
) -> Result<VaultApplyReport, String> {
    let policy = match no_human_signer_policy(
        cfg.allow_no_human_signer,
        &crate::config::security_profile::production_determination(),
    ) {
        Ok(p) => p,
        Err(why) => {
            return Ok(VaultApplyReport {
                outcome: refused(case_id, "NO_HUMAN_SIGNER_REFUSED", why),
                needs_person: Vec::new(),
                removed_temporary_files: Vec::new(),
                kept_files: Vec::new(),
            })
        }
    };
    if cfg.allow_no_human_signer {
        warn!("[vault apply] {NO_HUMAN_SIGNER_WARNING}");
    }
    std::fs::create_dir_all(&cfg.data_dir)
        .map_err(|e| format!("data directory {}: {e}", cfg.data_dir.display()))?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(cfg.data_dir.join("vault-apply.lock"))
        .map_err(|e| format!("lock file: {e}"))?;
    let _lock = HeldLock::try_take(lock).map_err(|_| {
        format!(
            "another vault apply holds {}; one run at a time",
            cfg.data_dir.join("vault-apply.lock").display()
        )
    })?;
    // Two runs with different data directories may still write one vault.
    let _vault_lock = VaultLock::take(&cfg.vault_dir)?;
    let journal_dir = cfg.data_dir.join("acsp-requests");
    std::fs::create_dir_all(&journal_dir).map_err(|e| format!("request journal: {e}"))?;
    let repo = SqliteEnrichmentRepository::open(&cfg.data_dir.join("enrichment.sqlite3"))
        .await
        .map_err(|e| format!("lifecycle store: {e}"))?;
    let keys =
        nostr_sdk::Keys::parse(cfg.secret_hex.trim()).map_err(|e| format!("signing key: {e}"))?;
    let relay = nostr_sdk::Client::new(keys.clone());
    relay.add_relay(cfg.relay_url.as_str()).await.map_err(|e| {
        format!(
            "relay {}: {}",
            origin(&cfg.relay_url),
            origins_only(&e.to_string())
        )
    })?;
    relay.connect().await;
    relay
        .wait_for_connection(forum_confirmation::FORUM_REQUEST_TIMEOUT)
        .await;
    let health = ForumHealth::default();
    if let Err(why) = forum_confirmation::forum_api_url(cfg.forum_api.as_deref()) {
        health.set_permanent_fault(&why);
    }
    let http = forum_confirmation::forum_http_client()?;
    let forum = LiveForum::new(
        cfg.forum_api.as_deref(),
        http,
        keys.secret_key().to_secret_bytes(),
        relay.clone(),
        health,
    );
    let corpus_roster = vault_core::roster::Roster::load(&cfg.repo_root)?;
    let applier = VaultApplier {
        repo: &repo,
        forum: &forum,
        journal_dir: &journal_dir,
        vault_dir: &cfg.vault_dir,
        own_pubkey: keys.public_key().to_hex(),
        authority: DecisionAuthority {
            roster: ApproverRoster::from_env(),
            agent_keys: [keys.public_key().to_hex()].into_iter().collect(),
            policy,
            now_s: crate::handlers::enrichment_proposals_handler::now_s(),
        },
        corpus_roster,
        allow_no_human_signer: cfg.allow_no_human_signer,
    };
    let report = applier.run(case_id).await;
    relay.disconnect().await;
    report
}

/// The parts one application uses; [`apply_vault_case`] builds it from the
/// environment, tests from fakes.
pub(crate) struct VaultApplier<'a> {
    pub repo: &'a SqliteEnrichmentRepository,
    pub forum: &'a LiveForum,
    pub journal_dir: &'a Path,
    pub vault_dir: &'a Path,
    /// The key that raised the case (lowercase hex).
    pub own_pubkey: String,
    pub authority: DecisionAuthority,
    /// The corpus's principal roster (`ontology/attribution.yaml`): who is
    /// human for the promotion state machine.
    pub corpus_roster: vault_core::roster::Roster,
    /// `--allow-no-human-signer` ([`VaultApplyConfig::allow_no_human_signer`]).
    pub allow_no_human_signer: bool,
}

/// The draft a vault case holds, for the shared claim's draft check: the
/// proposal's diff (a `PatchProposal` request commits to no draft digest
/// field, so that check is the request id's; the binding that matters is
/// [`bind_request`] against the bytes written).
fn vault_draft(p: &EnrichmentProposal) -> Option<String> {
    p.proposal_json
        .get("proposal")
        .and_then(|v| v.get("diff"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

impl VaultApplier<'_> {
    /// One run: temporary files a stopped run left are removed, every case
    /// recorded as written but not receipted is re-confirmed with the forum,
    /// then case `case_id` is applied ([`Self::apply`]).
    pub(crate) async fn run(&self, case_id: &str) -> Result<VaultApplyReport, String> {
        let Swept {
            removed: removed_temporary_files,
            kept: kept_files,
        } = sweep_temporary_files(self.vault_dir);
        let mut needs_person = self.recheck_written().await;
        let outcome = self.apply(case_id).await?;
        if let VaultApplyOutcome::AlreadyApplied { .. } = &outcome {
            needs_person.extend(self.recheck_applied(case_id).await);
        }
        Ok(VaultApplyReport {
            outcome,
            needs_person,
            removed_temporary_files,
            kept_files,
        })
    }

    /// Every vault case whose page this applier wrote and whose decision is
    /// no longer in force while the page keeps the change, for a person:
    /// each `elevating` case (written, not yet
    /// receipted) and each a run stopped on after noting what it was about to
    /// write, asked of the forum again, read only; and each case a run
    /// closed as superseded after finding its page written. Reported on every
    /// run until the change is out of the page. A forum
    /// that cannot be read now is logged, not reported.
    async fn recheck_written(&self) -> Vec<NeedsPerson> {
        let mut out = Vec::new();
        for case in self.maybe_written().await {
            // A receipted case is asked about when it is run again.
            if matches!(
                CaseState::parse(&case.status),
                Some(CaseState::Elevated | CaseState::Superseded)
            ) {
                continue;
            }
            match self.recheck(&case).await {
                Recheck::InForce | Recheck::TakenOut => {}
                Recheck::Overturned(reason) => out.push(NeedsPerson {
                    case_id: case.case_id,
                    reason,
                }),
                Recheck::Unknown(f) => {
                    warn!("[vault apply] case {} (written, not receipted) could not be re-confirmed now: {f}", case.case_id)
                }
            }
        }
        for case in case_application::cases_in(
            self.repo,
            vault_core::apply::VAULT_CASE_PREFIX,
            CaseState::Superseded,
        )
        .await
        {
            if let Some(reason) = self.written_and_superseded(&case).await {
                out.push(NeedsPerson {
                    case_id: case.case_id,
                    reason,
                });
            }
        }
        out
    }

    /// A receipted case asked for again: whether its decision still stands on
    /// the forum. Nothing is posted; the case's record is not changed.
    async fn recheck_applied(&self, case_id: &str) -> Option<NeedsPerson> {
        let case = self.repo.get(case_id).await.ok().flatten()?;
        match self.recheck(&case).await {
            Recheck::Overturned(reason) => Some(NeedsPerson {
                case_id: case_id.to_string(),
                reason,
            }),
            Recheck::InForce | Recheck::TakenOut => None,
            Recheck::Unknown(f) => {
                warn!("[vault apply] case {case_id} (applied) could not be re-confirmed now: {f}");
                None
            }
        }
    }

    /// Every vault case this applier wrote a page for, or may have: each
    /// recorded as written, and each that noted what it was about to write
    /// (a run may stop between the write and its record), whatever became of
    /// it since.
    async fn maybe_written(&self) -> Vec<EnrichmentProposal> {
        let mut out = Vec::new();
        for state in CaseState::ALL {
            let cases =
                case_application::cases_in(self.repo, vault_core::apply::VAULT_CASE_PREFIX, state)
                    .await;
            let recorded = matches!(state, CaseState::Elevated | CaseState::Elevating);
            out.extend(
                cases
                    .into_iter()
                    .filter(|c| recorded || WriteIntent::recorded(c).is_some()),
            );
        }
        out
    }

    /// Whether the page still carries `case`'s change
    /// ([`carries_change`]). A page or proposal that cannot be read counts as
    /// carrying it.
    fn page_carries(&self, case: &EnrichmentProposal) -> bool {
        let Some(proposal) = proposal_of(case) else {
            return true;
        };
        let Ok(path) = self.page_path(&proposal.page) else {
            return true;
        };
        match std::fs::read_to_string(path) {
            Ok(text) => carries_change(Some(&text), &case.case_id, &proposal),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => true,
        }
    }

    /// Why a person must look at a `superseded` case: a run wrote its page and
    /// stopped before recording it, and the page still carries the change.
    async fn written_and_superseded(&self, case: &EnrichmentProposal) -> Option<String> {
        WriteIntent::recorded(case)?;
        let page = case.proposal_json.get("page").and_then(|v| v.as_str())?;
        if !self.page_carries(case) {
            return None;
        }
        Some(written_not_in_force(
            page,
            &self.last_reason(&case.case_id).await,
        ))
    }

    /// Whether `text`, about to be written to `page` for `case_id`, would keep
    /// a change this applier made for another case whose decision has been
    /// overturned since: the new human stamp would cover it. `Some` when it
    /// would, or when the forum cannot say.
    async fn overturned_beneath(
        &self,
        case_id: &str,
        page: &str,
        text: &str,
    ) -> Option<VaultApplyOutcome> {
        for other in self.maybe_written().await {
            let same_page = other.proposal_json.get("page").and_then(|v| v.as_str()) == Some(page);
            let kept = || proposal_of(&other).is_none_or(|p| change_is_left(text, &p));
            if other.case_id == case_id || !same_page || !kept() {
                continue;
            }
            let why = if CaseState::parse(&other.status) == Some(CaseState::Superseded) {
                self.written_and_superseded(&other).await
            } else {
                match self.recheck(&other).await {
                    Recheck::InForce | Recheck::TakenOut => None,
                    Recheck::Overturned(why) => Some(why),
                    Recheck::Unknown(f) => {
                        let f = ForumFailure::new(
                            f.class,
                            format!(
                                "this page also carries the change of case {}, and whether that still stands could not \
                                 be asked: {}; nothing was written",
                                other.case_id, f.why
                            ),
                        );
                        case_application::fail(self.repo, case_id, &f.why).await;
                        return Some(held(case_id, &f));
                    }
                }
            };
            if let Some(why) = why {
                let why = format!(
                    "the page as this case would leave it keeps the change of case {}, which was overturned: {why}; \
                     nothing was written; take that change out first",
                    other.case_id
                );
                case_application::fail(self.repo, case_id, &why).await;
                return Some(refused(case_id, "OVERTURNED_BENEATH", why));
            }
        }
        None
    }

    /// Ask the forum for every signed event `answers` wants.
    async fn ask(&self, page: &str, answers: &mut Answers) {
        for stamp in std::mem::take(&mut answers.wanted) {
            let answer = check_stamp(
                self.forum,
                &self.authority.roster,
                "the forum",
                page,
                &stamp,
            )
            .await;
            answers.known.push((stamp, answer));
        }
    }

    /// The whole of `vault verify`'s check of `page` (`text`, at `path`)
    /// before case `case_id` turns it into `after`: the new stamp covers the
    /// whole page. `Some` when
    ///
    /// * git cannot say what the page has been, or holds no commit of it as it
    ///   is: written over, this version could never be found again, and the
    ///   page never verified;
    /// * the page is neither what signed changes made it nor a page nobody has
    ///   reviewed, and `proposal` did not tell its signer so. A page that has
    ///   lost a stamp this applier's own record, or the git history, holds is
    ///   not unreviewed;
    /// * the change would keep one whose decision was overturned;
    /// * the forum cannot say.
    async fn unproven_beneath(
        &self,
        case_id: &str,
        page: &str,
        path: &Path,
        text: &str,
        after: &str,
        proposal: &PatchProposal,
    ) -> Option<VaultApplyOutcome> {
        let refuse = |code: &'static str, why: String| async move {
            case_application::fail(self.repo, case_id, &why).await;
            Some(refused(case_id, code, why))
        };
        let current = match Page::parse(path, format!("{page}.md"), page, text) {
            Ok(p) => p,
            Err(e) => {
                return refuse("BAD_PAGE", format!("the page {page} does not parse: {e}")).await
            }
        };
        let reviews = match history::reviews_of(path) {
            Ok(reviews) => reviews,
            Err(why) => {
                return refuse(
                    "HISTORY_UNREADABLE",
                    format!(
                        "whether the page {page} was reviewed before cannot be said: its git history could not be read \
                         ({why}); nothing was written"
                    ),
                )
                .await
            }
        };
        if history::page_with_digest(path, &page_digest(Some(text))).is_none() {
            return refuse(
                "PAGE_NOT_COMMITTED",
                format!(
                    "no commit holds the page {page} as it is now, and once it is written over nothing could show what \
                     this change was made to; nothing was written; commit the page and run this case again"
                ),
            )
            .await;
        }
        let mut history = Known {
            reviews,
            priors: HashMap::new(),
        };
        for case in self.maybe_written().await {
            let recorded = matches!(
                CaseState::parse(&case.status),
                Some(CaseState::Elevated | CaseState::Elevating)
            );
            let same_page = case.proposal_json.get("page").and_then(|v| v.as_str()) == Some(page);
            if recorded && same_page {
                history
                    .reviews
                    .extend(WriteIntent::recorded(&case).and_then(|w| w.stamp));
            }
        }
        let whole = shows_whole_page(text, proposal);
        // The check is made again with each answer it asked for.
        let mut answers = Answers::default();
        let (verdict, dropped) = loop {
            let (verdict, dropped) = if whole {
                match dropped_by_whole_page(&current, after, &mut history, &mut answers) {
                    Ok(dropped) => (
                        verify_page(
                            &current,
                            &self.corpus_roster,
                            &mut history,
                            Some(&mut answers),
                        ),
                        dropped,
                    ),
                    Err(verdict) => (verdict, Vec::new()),
                }
            } else {
                let verdict = check_before_writing(
                    &current,
                    after,
                    &self.corpus_roster,
                    &mut history,
                    &mut answers,
                );
                (verdict, Vec::new())
            };
            if answers.wanted.is_empty() {
                break (verdict, dropped);
            }
            self.ask(page, &mut answers).await;
        };
        let reason = verdict
            .reason()
            .map(|r| format!(" ({})", r.shown(true, false)))
            .unwrap_or_default();
        let told = proposal.page_check.as_ref();
        // A page nobody reviewed, or signed by somebody unknown here, may be
        // written over, but not as a verified one.
        let flattered = whole && told.is_some_and(|c| c.verdict == VERIFIED);
        match &verdict {
            Verdict::Verified { .. } => None,
            Verdict::SignerUnknown {
                content_proven: true,
                ..
            }
            | Verdict::NotReviewed
                if !flattered =>
            {
                None
            }
            // Reviewed before decisions were signed: no decision says what the
            // page was, and none is claimed to.
            Verdict::Invalid(r) if r.kind == UNGOVERNED_REVIEW && !flattered => None,
            Verdict::Invalid(r)
                if r.kind == NO_HUMAN_SIGNER && self.allow_no_human_signer && !flattered =>
            {
                None
            }
            Verdict::NotChecked(_) => {
                let f = ForumFailure::unreachable(format!(
                    "whether the page {page} is what its signed changes made it could not be asked{reason}; nothing was \
                     written"
                ));
                case_application::fail(self.repo, case_id, &f.why).await;
                Some(held(case_id, &f))
            }
            Verdict::HistoryUnread(_) => {
                refuse(
                    "HISTORY_UNREADABLE",
                    format!("the page {page}{reason}; nothing was written"),
                )
                .await
            }
            // With the whole page shown, `kind` is about the page as it would
            // be left; `INVALID` for the page as it is may be taken out by it.
            Verdict::Invalid(r) if r.kind == KEEPS_OVERTURNED => {
                refuse(
                    "OVERTURNED_BENEATH",
                    format!("the page {page} as this case would leave it{reason}; nothing was written; take that change out first"),
                )
                .await
            }
            other if whole => {
                let versions = match history::stamped_versions(path) {
                    Ok(versions) => versions,
                    Err(why) => {
                        return refuse(
                            "HISTORY_UNREADABLE",
                            format!("the git history of the page {page} could not be read ({why}); nothing was written"),
                        )
                        .await
                    }
                };
                let last = loop {
                    let last = last_proven_version(
                        &current,
                        versions.clone(),
                        &self.corpus_roster,
                        &mut history,
                        Some(&mut answers),
                    );
                    if answers.wanted.is_empty() {
                        break last;
                    }
                    self.ask(page, &mut answers).await;
                };
                let (compared_with, changed) = changed_since(last.as_ref(), text, true);
                let lines_told = told
                    .is_some_and(|c| c.compared_with == compared_with && c.changed_since == changed);
                let verdict_told = told.is_some_and(|c| c.verdict == other.label());
                let untold: Vec<&String> = dropped
                    .iter()
                    .filter(|d| !told.is_some_and(|c| c.decisions_not_on_the_page.contains(d)))
                    .collect();
                if verdict_told && lines_told && untold.is_empty() {
                    return None;
                }
                let lost = match untold.as_slice() {
                    [] => String::new(),
                    some => format!(
                        ", and decisions that stand and are not on it would be left out: {}",
                        some.iter().map(|d| d.as_str()).collect::<Vec<_>>().join(", ")
                    ),
                };
                let lines = if verdict_told && !lines_told {
                    format!(
                        ", and the proposal does not list the {} lines that no signed change made, against {compared_with}",
                        changed.len()
                    )
                } else {
                    String::new()
                };
                refuse(
                    "NOT_TOLD",
                    format!(
                        "the page {page} is {}{reason}{lost}{lines}; the diff shows all of it, but the proposal says {}, so its \
                         signer was not told; nothing was written; commit the page and propose the change again with \
                         `vault propose --whole-page` and --forum-api or --events",
                        other.label(),
                        told.map_or_else(
                            || "nothing of the page".to_owned(),
                            |c| format!("the page is {}", c.verdict)
                        ),
                    ),
                )
                .await
            }
            other => {
                let by = match other {
                    Verdict::Superseded { by } => format!(" (decision {by} stands and is not on the page)"),
                    _ => reason,
                };
                refuse(
                    "PAGE_NOT_VERIFIED",
                    format!(
                        "the page {page} is {}{by}, and the signed diff does not show the whole of it, so nobody would \
                         have been shown what is wrong; nothing was written; run `vault verify`, put the page back as it \
                         was reviewed and commit it, or propose the change with `vault propose --whole-page`",
                        other.label()
                    ),
                )
                .await
            }
        }
    }

    /// A written case asked of the forum again, read only.
    async fn recheck(&self, case: &EnrichmentProposal) -> Recheck {
        let id = &case.case_id;
        let (root_id, json) = match self.repo.signed_approval_event(id).await {
            Ok(Some(found)) => found,
            Ok(None) => {
                return Recheck::Unknown(ForumFailure::unreachable(
                    "no signed approval is recorded here",
                ))
            }
            Err(e) => return Recheck::Unknown(ForumFailure::unreachable(e.to_string())),
        };
        let local = forum_confirmation::LocalRoot {
            signer: json
                .as_deref()
                .and_then(|j| serde_json::from_str::<NostrEvent>(j).ok())
                .map(|e| e.pubkey.to_ascii_lowercase()),
            event_id: root_id,
        };
        let admit_root = |ev: &NostrEvent| {
            admit_signed_decision(
                id,
                ev,
                None,
                Some(case),
                |x| self.journal(x),
                &self.authority,
            )
            .map(|v| forum_confirmation::AdmittedRoot {
                action: v.action,
                signer: v.signer,
                created_at: v.created_at,
                request_signer: v.request_signer,
            })
            .map_err(|r| {
                format!(
                    "the forum's decision {} is not admissible here: {} {}",
                    ev.id, r.code, r.error
                )
            })
        };
        let answer = forum_confirmation::ask_forum(
            self.forum,
            id,
            case,
            &admit_root,
            &self.authority,
            &local,
            None,
        )
        .await;
        match answer.verdict {
            Ok(_) => Recheck::InForce,
            Err(f) if f.class == FailureClass::Disagreement => {
                if !self.page_carries(case) {
                    return Recheck::TakenOut;
                }
                let page = case
                    .proposal_json
                    .get("page")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let reason = written_not_in_force(page, &f.why);
                log::error!("[vault apply] case {id}: {reason}");
                Recheck::Overturned(reason)
            }
            Err(f) => Recheck::Unknown(f),
        }
    }

    fn journal(&self, id: &str) -> Option<NostrEvent> {
        crate::services::acsp::client::read_journal(self.journal_dir, id)
            .filter(|r| r.pubkey.eq_ignore_ascii_case(&self.own_pubkey))
    }

    /// The page's file, resolved strictly inside the vault
    /// ([`resolve_page_path`]).
    fn page_path(&self, page: &str) -> Result<PathBuf, String> {
        resolve_page_path(self.vault_dir, page)
    }

    /// The module documentation's steps, for one case.
    pub(crate) async fn apply(&self, case_id: &str) -> Result<VaultApplyOutcome, String> {
        if let Err(r) = digest_of_case_id(case_id) {
            return Ok(refused(case_id, r.code(), r.to_string()));
        }
        // 1. The request, bound to the case; the case opened.
        let (mut request, mut proposal) = match self.request(case_id).await? {
            Ok(rp) => rp,
            Err(outcome) => return Ok(outcome),
        };
        let mut case = self
            .repo
            .get(case_id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("case vanished")?;
        // 2.-3. Where the case stands decides what is left to do.
        loop {
            match CaseState::parse(&case.status) {
                Some(CaseState::Pending) => {
                    if let Some(outcome) = self.record_forum_decision(case_id, &case).await? {
                        return Ok(outcome);
                    }
                }
                Some(CaseState::Approved) => break,
                Some(CaseState::Failed) => {
                    // Running `vault apply` again is a person's deliberate
                    // retry, under the same rules as the retry route.
                    match self
                        .repo
                        .retry_refusal(case_id)
                        .await
                        .map_err(|e| e.to_string())?
                    {
                        None => {
                            self.repo
                                .retry_application(
                                    case_id,
                                    &format!("vault-apply:{}", self.own_pubkey),
                                )
                                .await
                                .map_err(|e| e.to_string())?;
                        }
                        Some((code, why)) => {
                            return Ok(refused(case_id, &code.to_ascii_uppercase(), why))
                        }
                    }
                }
                Some(CaseState::Applying) => {
                    // This run holds the lock, so the claim is a dead run's.
                    self.repo
                        .fail_if_interrupted(
                            case_id,
                            ProcessMarker::current(),
                            "a vault apply run stopped before recording the page as written; the next run checks the \
                             page (it cites the decision or not) and applies or records it",
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                }
                // `applied` is posted only while the decision stands: it may
                // have been overturned since the page was written.
                Some(CaseState::Elevating) => match self.recheck(&case).await {
                    Recheck::InForce => return self.receipts(case_id, &proposal, None).await,
                    Recheck::Unknown(f) => return Ok(held_at(case_id, &f, true)),
                    Recheck::Overturned(why) => {
                        return Ok(refused(case_id, "WRITTEN_NOT_IN_FORCE", why))
                    }
                    Recheck::TakenOut => {
                        self.repo
                            .resolve_pull_request(case_id, false)
                            .await
                            .map_err(|e| e.to_string())?;
                        return Ok(refused(
                            case_id,
                            "TAKEN_OUT",
                            format!(
                                "the decision on {case_id} was overturned after its page was written, and the change is \
                                 no longer in the page; the case is closed and nothing is posted"
                            ),
                        ));
                    }
                },
                Some(CaseState::Elevated) => {
                    info!(
                        "[vault apply] case {case_id} was applied by an earlier run; nothing to do"
                    );
                    return Ok(VaultApplyOutcome::AlreadyApplied {
                        case_id: case_id.to_string(),
                    });
                }
                Some(CaseState::Rejected) | Some(CaseState::Reviewed) => {
                    let outcome = self
                        .repo
                        .outcome_in_force(case_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    let verb = outcome.map(|o| o.outcome).unwrap_or_default();
                    let why = ApprovalRule::of(case_id, &case.proposal_json)
                        .mismatch(&verb)
                        .map(|m| format!(": {m}"))
                        .unwrap_or_default();
                    return Ok(refused(
                        case_id,
                        "NOT_APPROVED",
                        format!("the forum's decision on {case_id} is '{verb}', not an approval of what the case proposes{why}"),
                    ));
                }
                Some(CaseState::Superseded) => {
                    if let Some(why) = self.written_and_superseded(&case).await {
                        return Ok(refused(case_id, "WRITTEN_NOT_IN_FORCE", why));
                    }
                    return Ok(refused(
                        case_id,
                        "NOT_IN_FORCE",
                        self.last_reason(case_id).await,
                    ));
                }
                _ => {
                    return Ok(refused(
                        case_id,
                        "CLOSED",
                        format!("case {case_id} is '{}' and is never applied", case.status),
                    ))
                }
            }
            case = self
                .repo
                .get(case_id)
                .await
                .map_err(|e| e.to_string())?
                .ok_or("case vanished")?;
        }
        // The request may have been rebound while pending (a re-post).
        if let Some(id) =
            recorded_request_id(&case).filter(|id| !id.eq_ignore_ascii_case(&request.id))
        {
            if let Some(r) = self.journal(&id) {
                proposal = bind_request(case_id, &r.content).map_err(|e| e.to_string())?;
                request = r;
            }
        }
        // 3. The claim and the re-admission, as the actors make them.
        let (case, decision) = match case_application::claim_for_application(
            self.repo,
            case_id,
            &self.authority,
            |id| self.journal(id),
            vault_draft,
        )
        .await
        {
            Claimed::Ready { case, decision } => (case, decision),
            Claimed::NotClaimable => {
                let why = match self
                    .repo
                    .outcome_in_force(case_id)
                    .await
                    .map_err(|e| e.to_string())?
                {
                    Some(f) => f.conflict_reason().unwrap_or_else(|| {
                        format!(
                            "the outcome in force is '{}' ({}); nothing is applied",
                            f.outcome, f.event_id
                        )
                    }),
                    None => "no signed approval is recorded".to_string(),
                };
                return Ok(refused(case_id, "NOT_IN_FORCE", why));
            }
            Claimed::Failed => {
                return Ok(refused(
                    case_id,
                    "NOT_ADMISSIBLE",
                    self.last_reason(case_id).await,
                ))
            }
        };
        // 4. The change, computed against the page as it is now.
        let page = proposal.page.clone();
        let path = match self.page_path(&page) {
            Ok(p) => p,
            Err(why) => {
                case_application::fail(self.repo, case_id, &why).await;
                return Ok(refused(case_id, "BAD_PAGE", why));
            }
        };
        let current = match std::fs::read_to_string(&path) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                let why = format!("the page {} could not be read: {e}", path.display());
                case_application::fail(self.repo, case_id, &why).await;
                return Ok(refused(case_id, "PAGE_UNREADABLE", why));
            }
        };
        let citation = self.citation(case_id, &request, &decision).await?;
        if let Some(outcome) = self.refuse_no_human_signer(case_id, &citation).await {
            return Ok(outcome);
        }
        // A page that already cites the decision was written by this applier
        // only if its own record says so and the stamp is the page's and the
        // request's; anything else is an error for the operator, and nothing
        // is posted (a hand-written stamp once
        // made this run post `applied` without writing).
        let already = match current
            .as_deref()
            .filter(|t| cites_decision(t, &citation.decision_event_id))
        {
            Some(text) => match self
                .written_by_this_applier(case_id, text, &request, &proposal, &citation)
                .await?
            {
                Ok(digest) => Some(digest),
                Err(why) => {
                    case_application::fail(self.repo, case_id, &why).await;
                    return Ok(refused(case_id, "STAMP_MISMATCH", why));
                }
            },
            None => None,
        };
        if already.is_none() {
            let hidden = proposal.find_hidden_characters();
            if hidden != proposal.hidden_characters {
                let why = format!(
                    "the proposal holds characters a reader does not see, and does not name them ({}); nothing was \
                     written; propose the change again",
                    hidden.join("; ")
                );
                case_application::fail(self.repo, case_id, &why).await;
                return Ok(refused(case_id, "HIDDEN_CHARACTERS", why));
            }
            match apply_promotion(
                &page,
                current.as_deref(),
                &proposal,
                &citation,
                &self.corpus_roster,
            ) {
                Err(r) => {
                    case_application::fail(
                        self.repo,
                        case_id,
                        &format!("vault apply refused: {} {r}", r.code()),
                    )
                    .await;
                    return Ok(refused(case_id, r.code(), r.to_string()));
                }
                Ok(applied) => {
                    if let Some(outcome) =
                        self.overturned_beneath(case_id, &page, &applied.text).await
                    {
                        return Ok(outcome);
                    }
                    if let Some(text) = current.as_deref() {
                        if let Some(outcome) = self
                            .unproven_beneath(case_id, &page, &path, text, &applied.text, &proposal)
                            .await
                        {
                            return Ok(outcome);
                        }
                    }
                }
            }
        }
        // 5. The confirmation with the forum, immediately before the write.
        let note = match case_application::confirm_at_point_of_use(
            self.repo,
            case_id,
            &case,
            self.forum,
            &self.authority,
            |id| self.journal(id),
        )
        .await
        {
            PointOfUse::Stopped
            | PointOfUse::Held(ForumFailure {
                class: FailureClass::Disagreement,
                ..
            }) if already.is_some() => {
                let why = self.last_reason(case_id).await;
                let reason = written_not_in_force(&page, &why);
                log::error!("[vault apply] case {case_id}: {reason}");
                return Ok(refused(case_id, "WRITTEN_NOT_IN_FORCE", reason));
            }
            PointOfUse::Stopped => {
                return Ok(refused(
                    case_id,
                    "NOT_IN_FORCE",
                    self.last_reason(case_id).await,
                ))
            }
            PointOfUse::Held(f) => return Ok(held_at(case_id, &f, already.is_some())),
            PointOfUse::Failed => return Err(self.last_reason(case_id).await),
            proceed => proceed.note().map(str::to_string),
        };
        // The confirmation may have recorded links that keep the approval in
        // force (a re-approval): cite the decision in force now.
        let citation = self.citation(case_id, &request, &decision).await?;
        if let Some(outcome) = self.refuse_no_human_signer(case_id, &citation).await {
            return Ok(outcome);
        }
        let note = if citation.human {
            note
        } else {
            Some(
                ["no human signer: applied under --allow-no-human-signer on a custodial key's decision"]
                    .into_iter()
                    .map(str::to_string)
                    .chain(note)
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        };
        // 6. The write.
        let (written_digest, state) = if let Some(digest) = already {
            info!("[vault apply] case {case_id}: page {page} was written by an earlier run, citing decision {}", citation.decision_event_id);
            let text = current.as_deref().unwrap_or_default();
            let state = vault_core::page::Page::parse("", "", "", text)
                .map(|p| vault_core::promotion::PromotionState::of(&p.okf(), &self.corpus_roster))
                .map_err(|e| e.to_string())?;
            (digest, state)
        } else {
            let applied = match apply_promotion(
                &page,
                current.as_deref(),
                &proposal,
                &citation,
                &self.corpus_roster,
            ) {
                Ok(a) => a,
                Err(r) => {
                    case_application::fail(
                        self.repo,
                        case_id,
                        &format!("vault apply refused: {} {r}", r.code()),
                    )
                    .await;
                    return Ok(refused(case_id, r.code(), r.to_string()));
                }
            };
            let intent = WriteIntent::of(&applied, &citation);
            if !self
                .repo
                .note_write_intent(case_id, &intent)
                .await
                .map_err(|e| e.to_string())?
            {
                return Err(format!(
                    "case {case_id} is no longer being applied; nothing was written"
                ));
            }
            fault_point("intent-noted");
            if let Err(why) = write_page(&path, current.as_deref(), &applied.text) {
                case_application::fail(self.repo, case_id, &why).await;
                let code = if why.starts_with("STALE") {
                    "STALE"
                } else {
                    "WRITE_FAILED"
                };
                return Ok(refused(case_id, code, why));
            }
            fault_point("written");
            info!(
                "[vault apply] case {case_id}: page {page} written, citing decision {} and proposal {}",
                citation.decision_event_id, citation.proposal_event_id
            );
            (applied.page_digest, applied.state)
        };
        // 7. Recorded as written.
        let rel = path
            .strip_prefix(self.vault_dir)
            .unwrap_or(&path)
            .display()
            .to_string();
        self.repo
            .mark_elevating_noted(
                case_id,
                &format!("vault:{rel}#{written_digest}"),
                note.as_deref(),
            )
            .await
            .map_err(|e| e.to_string())?;
        fault_point("recorded");
        // 8.-9. The forum's receipt, then receipted.
        match self.receipts(case_id, &proposal, note.clone()).await? {
            VaultApplyOutcome::Applied { .. } => Ok(VaultApplyOutcome::Applied {
                case_id: case_id.to_string(),
                page,
                decision_event_id: citation.decision_event_id,
                proposal_event_id: citation.proposal_event_id,
                state: state.to_string(),
                note,
            }),
            other => Ok(other),
        }
    }

    /// A decision whose signer in force is not a human roster key is refused
    /// unless `--allow-no-human-signer` was given;
    /// the case is failed with the reason.
    async fn refuse_no_human_signer(
        &self,
        case_id: &str,
        citation: &Citation,
    ) -> Option<VaultApplyOutcome> {
        if citation.human || self.allow_no_human_signer {
            return None;
        }
        let why = format!(
            "the decision in force on {case_id} ({}) is signed by {}, which is not a human roster key; vault apply \
             applies only a human's decision (a development vault may name the exception with \
             --allow-no-human-signer)",
            citation.decision_event_id, citation.decider
        );
        case_application::fail(self.repo, case_id, &why).await;
        Some(refused(case_id, "NO_HUMAN_SIGNER", why))
    }

    /// Whether `text`, a page citing the decision, is the page this applier
    /// wrote for `case_id`: its stamp for the case is well-formed, attests
    /// the page as it is (whole-page digest and ontomark's binding), cites
    /// this request and the base the request committed to, and this
    /// applier's own record holds the digest it attests. `Ok(Ok(digest))`
    /// when it is; `Ok(Err(why))` when it is not.
    async fn written_by_this_applier(
        &self,
        case_id: &str,
        text: &str,
        request: &NostrEvent,
        proposal: &PatchProposal,
        citation: &Citation,
    ) -> Result<Result<String, String>, String> {
        let case = self
            .repo
            .get(case_id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("case vanished")?;
        let written = WriteIntent::recorded(&case);
        Ok(check_written(
            text,
            case_id,
            request,
            proposal,
            &citation.decision_event_id,
            written.as_ref(),
        ))
    }

    /// Why `case_id` is where it is, for the answer and for the reason of
    /// another case, which is stored: without the forum's addresses that one
    /// stored earlier can hold.
    async fn last_reason(&self, case_id: &str) -> String {
        self.repo
            .transitions_for(case_id)
            .await
            .ok()
            .and_then(|t| t.into_iter().rev().find_map(|t| t.reason))
            .map(|reason| stored_reason(forum_addresses(), &reason))
            .unwrap_or_else(|| format!("case {case_id} cannot be applied"))
    }

    /// The case's signed request and its proposal; opens the case when this
    /// applier has not seen it. `Ok(Err(outcome))` when it cannot be applied.
    async fn request(
        &self,
        case_id: &str,
    ) -> Result<Result<(NostrEvent, PatchProposal), VaultApplyOutcome>, String> {
        let stored = self.repo.get(case_id).await.map_err(|e| e.to_string())?;
        let request = match stored.as_ref().and_then(recorded_request_id) {
            Some(id) => match self.journal(&id) {
                Some(r) => r,
                None => {
                    return Ok(Err(refused(
                        case_id,
                        "REQUEST_MISSING",
                        format!("case {case_id} records request {id}, which is not in this applier's journal"),
                    )))
                }
            },
            None => match self.forum.case_request(case_id, &self.own_pubkey).await {
                Ok(Some(r)) => r,
                Ok(None) => {
                    return Ok(Err(refused(
                        case_id,
                        "NO_REQUEST",
                        format!(
                            "the relay holds no request (kind 31402) for {case_id} signed by this key ({}); only the \
                             key that proposed a case applies it",
                            self.own_pubkey
                        ),
                    )))
                }
                Err(why) => return Ok(Err(held(case_id, &ForumFailure::unreachable(why)))),
            },
        };
        let tag_d = nostr_bbs_core::governance::extract_d_tag(&request.tags);
        if nostr_bbs_core::event::verify_event_strict(&request).is_err()
            || request.kind != nostr_bbs_core::governance::KIND_ACTION_REQUEST
            || !request.pubkey.eq_ignore_ascii_case(&self.own_pubkey)
            || tag_d != Some(case_id)
        {
            return Ok(Err(refused(
                case_id,
                "INVALID_REQUEST",
                format!(
                    "request {} is not a verifying kind-31402 for {case_id} signed by this key",
                    request.id
                ),
            )));
        }
        let proposal = match bind_request(case_id, &request.content) {
            Ok(p) => p,
            Err(r) => return Ok(Err(refused(case_id, r.code(), r.to_string()))),
        };
        // Before anything is read or written.
        if let Err(why) = self.page_path(&proposal.page) {
            return Ok(Err(refused(
                case_id,
                "BAD_PAGE",
                format!("case {case_id}: {why}; nothing is read or written"),
            )));
        }
        if stored
            .as_ref()
            .is_some_and(|c| recorded_request_id(c).is_none())
        {
            // A case opened by a run that stopped before recording its
            // request (before the open and the binding were one write).
            self.repo
                .stamp_request(case_id, &request.id)
                .await
                .map_err(|e| e.to_string())?;
        }
        if stored
            .as_ref()
            .is_none_or(|c| recorded_request_id(c).is_none())
        {
            crate::services::acsp::client::persist_once(
                &self
                    .journal_dir
                    .join(format!("{}.json", request.id.to_ascii_lowercase())),
                serde_json::to_string(&request)
                    .map_err(|e| e.to_string())?
                    .as_bytes(),
            )
            .or_else(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    Ok(())
                } else {
                    Err(e)
                }
            })
            .map_err(|e| format!("request journal: {e}"))?;
        }
        if stored.is_none() {
            self.repo
                .open_case(&EnrichmentProposal {
                    case_id: case_id.to_string(),
                    category: Some(VAULT_CASE_CATEGORY.to_string()),
                    source_iri: Some(proposal.iri.clone()),
                    // Opened bound to its request in one write
                    // (a run that stopped between the two left
                    // a case no decision could ever bind to).
                    proposal_json: serde_json::json!({
                        "proposal": proposal,
                        "page": proposal.page,
                        "request_event_id": request.id.to_ascii_lowercase(),
                    }),
                    status: CaseState::Pending.as_str().to_string(),
                    created_at: 0,
                    updated_at: 0,
                })
                .await
                .map_err(|e| e.to_string())?;
            info!(
                "[vault apply] case {case_id} opened from request {}",
                request.id
            );
        }
        Ok(Ok((request, proposal)))
    }

    /// `pending`: the forum's first-order decision, verified, admitted
    /// through the one admission and recorded. `Some` when the case cannot
    /// move on now.
    async fn record_forum_decision(
        &self,
        case_id: &str,
        case: &EnrichmentProposal,
    ) -> Result<Option<VaultApplyOutcome>, String> {
        let view = match forum_confirmation::read_forum_view(self.forum, case_id).await {
            Ok(v) => v,
            Err(f) => return Ok(Some(held(case_id, &f))),
        };
        let rebound = match self.follow_cited_request(case_id, case, &view).await? {
            Ok(r) => r,
            Err(outcome) => return Ok(Some(outcome)),
        };
        let case = rebound.as_ref().unwrap_or(case);
        let admitted: std::cell::RefCell<Option<VerifiedDecision>> = std::cell::RefCell::new(None);
        let admit_root = |ev: &NostrEvent| {
            let v = admit_signed_decision(
                case_id,
                ev,
                None,
                Some(case),
                |id| self.journal(id),
                &self.authority,
            )
            .map_err(|r| {
                format!(
                    "the forum's decision {} is not admissible here: {} {}",
                    ev.id, r.code, r.error
                )
            })?;
            let root = forum_confirmation::AdmittedRoot {
                action: v.action.clone(),
                signer: v.signer.clone(),
                created_at: v.created_at,
                request_signer: v.request_signer.clone(),
            };
            *admitted.borrow_mut() = Some(v);
            Ok(root)
        };
        match forum_confirmation::verify_forum_view(
            case_id,
            &view,
            &admit_root,
            &self.authority,
            case,
        ) {
            Ok(_) => {}
            Err(f) if f.why.starts_with("the forum holds no decision") => {
                return Ok(Some(refused(
                    case_id,
                    "NO_DECISION",
                    format!("{}: nothing to apply yet", f.why),
                )))
            }
            Err(f) if f.class == FailureClass::Disagreement => {
                return Ok(Some(refused(case_id, "NOT_ADMISSIBLE", f.why)))
            }
            Err(f) => return Ok(Some(held(case_id, &f))),
        }
        let Some(v) = admitted.into_inner() else {
            return Ok(Some(refused(
                case_id,
                "NO_DECISION",
                "the forum's chain has no first-order decision",
            )));
        };
        let provenance = DecisionProvenance {
            activity_urn: crate::uri::execution(&format!("vault-decide:{case_id}:{}", v.event_id)),
            proposal_urn: None,
            owner_did: crate::uri::did_nostr(&v.signer).ok(),
            decided_at_ms: forum_confirmation::wall_ms(),
        };
        self.repo
            .record_signed_decision(&v, provenance)
            .await
            .map_err(|e| e.to_string())?;
        info!(
            "[vault apply] case {case_id}: decision {} ('{}') by {} recorded",
            v.event_id, v.action, v.signer
        );
        Ok(None)
    }

    /// While the case is `pending`: when the forum's first-order decision
    /// cites a request other than the one this case was opened from, and that
    /// request is this key's verifying kind-31402 for this case (so the same
    /// change: its content hashes to the case id), the case follows it
    /// (a change re-posted while undecided once
    /// left the case unappliable here for ever). Anything else is left to the
    /// admission, which refuses it with its reason. `Ok(Ok(Some(case)))` when
    /// rebound.
    async fn follow_cited_request(
        &self,
        case_id: &str,
        case: &EnrichmentProposal,
        view: &forum_confirmation::ForumView,
    ) -> Result<Result<Option<EnrichmentProposal>, VaultApplyOutcome>, String> {
        let roots: Vec<NostrEvent> = view
            .rows
            .iter()
            .filter_map(|r| r.signed_event.clone())
            .filter_map(|v| serde_json::from_value::<NostrEvent>(v).ok())
            .filter(|e| crate::services::signed_decision::supersedes_target(&e.tags).is_none())
            .collect();
        let [root] = roots.as_slice() else {
            return Ok(Ok(None));
        };
        let Some(cited) = crate::services::signed_decision::request_reference(&root.tags)
            .map(str::to_ascii_lowercase)
        else {
            return Ok(Ok(None));
        };
        if recorded_request_id(case).as_deref() == Some(cited.as_str()) {
            return Ok(Ok(None));
        }
        // From the journal; else the relay's newest request by this key for
        // the case (a re-post replaces the older one there: a 31402 is
        // addressable by its `d`); else by its id.
        let request = match self.journal(&cited) {
            Some(r) => r,
            None => match self.forum.case_request(case_id, &self.own_pubkey).await {
                Ok(Some(r)) if r.id.eq_ignore_ascii_case(&cited) => r,
                Ok(_) => match self.forum.event_by_id(&cited).await {
                    Ok(Some(r)) => r,
                    Ok(None) => return Ok(Ok(None)),
                    Err(why) => return Ok(Err(held(case_id, &ForumFailure::unreachable(why)))),
                },
                Err(why) => return Ok(Err(held(case_id, &ForumFailure::unreachable(why)))),
            },
        };
        let ours = nostr_bbs_core::event::verify_event_strict(&request).is_ok()
            && request.kind == nostr_bbs_core::governance::KIND_ACTION_REQUEST
            && request.pubkey.eq_ignore_ascii_case(&self.own_pubkey)
            && nostr_bbs_core::governance::extract_d_tag(&request.tags) == Some(case_id);
        let (true, Ok(proposal)) = (ours, bind_request(case_id, &request.content)) else {
            return Ok(Ok(None));
        };
        crate::services::acsp::client::persist_once(
            &self
                .journal_dir
                .join(format!("{}.json", request.id.to_ascii_lowercase())),
            serde_json::to_string(&request)
                .map_err(|e| e.to_string())?
                .as_bytes(),
        )
        .or_else(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                Ok(())
            } else {
                Err(e)
            }
        })
        .map_err(|e| format!("request journal: {e}"))?;
        if !self
            .repo
            .rebind_pending_request(
                case_id,
                &cited,
                serde_json::to_value(&proposal).map_err(|e| e.to_string())?,
            )
            .await
            .map_err(|e| e.to_string())?
        {
            return Ok(Ok(None));
        }
        info!(
            "[vault apply] case {case_id}: the forum's decision cites request {cited}, re-posted for the same change; \
             the case now follows it"
        );
        self.repo
            .get(case_id)
            .await
            .map_err(|e| e.to_string())
            .map(Ok)
    }

    /// What the page's stamp cites: the request, and the decision in force
    /// (the first-order approval, or the last approval-class link of its
    /// chain) with its signer and whether a human signed it.
    async fn citation(
        &self,
        case_id: &str,
        request: &NostrEvent,
        root: &VerifiedDecision,
    ) -> Result<Citation, String> {
        let in_force = self
            .repo
            .outcome_in_force(case_id)
            .await
            .map_err(|e| e.to_string())?;
        let link = match &in_force {
            Some(f) if f.depth > 0 => self
                .repo
                .supersessions(Some(case_id))
                .await
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|s| s.superseding_event_id.eq_ignore_ascii_case(&f.event_id)),
            _ => None,
        };
        let (decision_event_id, decider, signed_at, human) = match link {
            Some(s) => (
                s.superseding_event_id.clone(),
                s.signer.clone(),
                s.signed_at_s.max(0) as u64,
                s.approver_label.as_deref() == Some(ApproverLabel::Human.as_str()),
            ),
            None => (
                root.event_id.clone(),
                root.signer.clone(),
                root.created_at,
                root.approver_label == ApproverLabel::Human && !root.no_human_signer,
            ),
        };
        Ok(Citation {
            case_id: case_id.to_string(),
            proposal_event_id: request.id.to_ascii_lowercase(),
            proposal_signed_at: rfc3339(request.created_at),
            decision_event_id: decision_event_id.to_ascii_lowercase(),
            decision_signed_at: rfc3339(signed_at),
            decider: decider.to_ascii_lowercase(),
            human,
        })
    }

    /// `elevating`: post the receipt stages the forum has not accepted, note
    /// each, then `elevating → elevated`. The decision the receipt is about
    /// is the one the page cites.
    async fn receipts(
        &self,
        case_id: &str,
        proposal: &PatchProposal,
        note: Option<String>,
    ) -> Result<VaultApplyOutcome, String> {
        let path = match self.page_path(&proposal.page) {
            Ok(p) => p,
            Err(why) => return Ok(refused(case_id, "BAD_PAGE", why)),
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let case = self
            .repo
            .get(case_id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("case vanished")?;
        let decision = match written_stamp(&text, case_id, WriteIntent::recorded(&case).as_ref()) {
            Ok(d) => d,
            Err(why) => {
                return Ok(refused(
                    case_id,
                    "PAGE_CHANGED",
                    format!(
                        "case {case_id} is recorded as written, but the page {} is not the page written: {why}; nothing \
                         is posted; a person must look at the corpus history",
                        path.display()
                    ),
                ))
            }
        };
        let done: Vec<String> = case
            .proposal_json
            .get(RECEIPT_STAGES_KEY)
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        for stage in ["consumer-received", "applied"] {
            if done.iter().any(|s| s == stage) {
                continue;
            }
            let acknowledgement = format!(
                "vault apply wrote page {} for case {case_id}, citing decision {decision} and proposal request {}",
                proposal.page,
                recorded_request_id(&case).unwrap_or_default()
            );
            match self
                .forum
                .post_receipt_stage(&decision, stage, &acknowledgement)
                .await
            {
                Ok(ReceiptAnswer::Accepted) => {
                    self.repo
                        .note_receipt_stage(case_id, stage)
                        .await
                        .map_err(|e| e.to_string())?;
                    fault_point(stage);
                    if stage == "applied" {
                        // The forum takes `applied` only after
                        // `consumer-received`, so it holds that too.
                        self.repo
                            .note_receipt_stage(case_id, "consumer-received")
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                }
                // At or beyond `consumer-received`; whether it holds
                // `applied` is what the next stage's answer says.
                Ok(ReceiptAnswer::NotAdvanced(_)) if stage == "consumer-received" => {}
                Ok(ReceiptAnswer::NotAdvanced(answer)) => {
                    warn!("[vault apply] case {case_id}: the forum refused '{stage}' as a regression or repeat: {answer}");
                    return Ok(VaultApplyOutcome::Held {
                        case_id: case_id.to_string(),
                        class: RECEIPT_UNKNOWN.to_string(),
                        reason: format!(
                            "receipt state unknown; the page is written; a person must read the forum's receipt (the forum refused \
                             '{stage}' for decision {decision} as a regression or repeat: it already holds a final stage \
                             for it, which may be this key's own earlier 'applied' or another party's 'not-applied' or \
                             'applied-manually', and no forum route lets this tool read which: {answer})"
                        ),
                        written: true,
                    });
                }
                Err(f) => {
                    warn!("[vault apply] case {case_id}: receipt stage {stage} not accepted: {f}");
                    return Ok(VaultApplyOutcome::Held {
                        case_id: case_id.to_string(),
                        class: f.class.as_str().to_string(),
                        reason: format!(
                            "the page is written and recorded; the forum has not accepted the '{stage}' receipt: {}; run \
                             vault apply again to post it",
                            f.why
                        ),
                        written: true,
                    });
                }
            }
        }
        self.repo
            .resolve_pull_request(case_id, true)
            .await
            .map_err(|e| e.to_string())?;
        let state = vault_core::page::Page::parse("", "", "", &text)
            .map(|p| {
                vault_core::promotion::PromotionState::of(&p.okf(), &self.corpus_roster).to_string()
            })
            .unwrap_or_default();
        Ok(VaultApplyOutcome::Applied {
            case_id: case_id.to_string(),
            page: proposal.page.clone(),
            decision_event_id: decision,
            proposal_event_id: recorded_request_id(&case).unwrap_or_default(),
            state,
            note,
        })
    }
}

/// The signed events asked for so far; one not asked for yet is noted.
#[derive(Default)]
struct Answers {
    known: Vec<(DecisionStamp, Result<Backing, NotBacked>)>,
    wanted: Vec<DecisionStamp>,
}

impl EventCheck for Answers {
    fn check(&mut self, _: &str, stamp: &DecisionStamp) -> Result<Backing, NotBacked> {
        if let Some((_, answer)) = self.known.iter().find(|(s, _)| s == stamp) {
            return answer.clone();
        }
        self.wanted.push(stamp.clone());
        Err(NotBacked::Unanswered(Reason::new(
            "not asked yet",
            String::new(),
        )))
    }
}

/// One page's history: the stamps it has carried, and the earlier versions
/// looked up in git so far.
struct Known {
    reviews: Vec<DecisionStamp>,
    priors: HashMap<String, Option<String>>,
}

impl PageHistory for Known {
    fn prior(&mut self, page: &Page, base: &str) -> Option<String> {
        self.priors
            .entry(base.to_string())
            .or_insert_with(|| history::page_with_digest(&page.path, base))
            .clone()
    }

    fn shallow(&mut self, page: &Page) -> bool {
        history::is_shallow(&page.path)
    }

    fn reviews(&mut self, _: &Page) -> Result<Vec<DecisionStamp>, String> {
        Ok(self.reviews.clone())
    }
}

/// The proposal `case` was opened from, when it can be read.
fn proposal_of(case: &EnrichmentProposal) -> Option<PatchProposal> {
    serde_json::from_value(case.proposal_json.get("proposal")?.clone()).ok()
}

/// What the forum says now of a case whose page was written.
enum Recheck {
    /// Its decision is still in force.
    InForce,
    /// It is not, and the page keeps the change: why, for a person.
    Overturned(String),
    /// It is not, and the change is no longer in the page.
    TakenOut,
    /// The forum could not say.
    Unknown(ForumFailure),
}

/// The text for a page written on a decision that is no longer in force.
fn written_not_in_force(page: &str, why: &str) -> String {
    if why.contains(EXPIRED_CODE) {
        return format!(
            "the page {page} was written for this case, on a decision {DECIDED_AFTER_EXPIRY}: {why}; the page keeps the \
             change and no 'applied' is posted from now on; a person must take the change and its stamp out of the page, \
             then propose it afresh, which carries no expiry, and approve that"
        );
    }
    format!(
        "the page {page} was written for this case, and the forum no longer holds its decision in force: {why}; the page \
         keeps the change and no 'applied' is posted from now on; a person must look (take the change out of the page, or \
         re-propose)"
    )
}

/// The decision of the stamp for `case_id` in `text`, when the page is the
/// one this applier recorded writing (`written`), or a later governed change
/// was made to exactly that page: the next decision stamp commits to it as
/// its `base`, and the last stamp attests the page as it is.
/// Otherwise why not.
fn written_stamp(
    text: &str,
    case_id: &str,
    written: Option<&WriteIntent>,
) -> Result<String, String> {
    let stamps = decision_stamps(text)?;
    let at = stamps
        .iter()
        .rposition(|s| s.case.as_deref() == Some(case_id))
        .ok_or_else(|| "the page carries no stamp for this case".to_string())?;
    let (stamp, later) = (&stamps[at], &stamps[at + 1..]);
    stamp
        .well_formed()
        .map_err(|e| format!("its stamp is malformed: {e}"))?;
    let Some(written) = written else {
        return Err(
            "this applier has no record of writing it (another checkout, data directory or hand)"
                .into(),
        );
    };
    if stamp.page_digest.as_deref() != Some(&written.attested)
        || !stamp.decision.eq_ignore_ascii_case(&written.decision)
    {
        return Err(format!(
            "its stamp attests {} under decision {}, but this applier recorded writing {} under {}",
            stamp.page_digest.as_deref().unwrap_or_default(),
            stamp.decision,
            written.attested,
            written.decision
        ));
    }
    let Some(next) = later.first() else {
        stamp.matches_page(text)?;
        return Ok(stamp.decision.clone());
    };
    if next.base.as_deref() != Some(&written.written) {
        return Err(format!(
            "it was changed again (decision {}), and that change was not made to the page this applier wrote",
            next.decision
        ));
    }
    for s in later {
        s.well_formed()
            .map_err(|e| format!("a later stamp is malformed: {e}"))?;
    }
    later.last().unwrap_or(next).matches_page(text)?;
    Ok(stamp.decision.clone())
}

/// [`written_stamp`] for the decision `decision`, also requiring the stamp
/// to cite `request` and the base `proposal` committed to: the page's
/// whole-page digest when this applier wrote it, else why not.
fn check_written(
    text: &str,
    case_id: &str,
    request: &NostrEvent,
    proposal: &PatchProposal,
    decision: &str,
    written: Option<&WriteIntent>,
) -> Result<String, String> {
    let stamp = decision_stamps(text)?
        .into_iter()
        .rev()
        .find(|s| s.decision.eq_ignore_ascii_case(decision))
        .ok_or_else(|| "no stamp cites the decision".to_string())?;
    let why = |what: &str| {
        Err(format!(
            "the page carries a stamp naming decision {decision} that {what}; it was not written by this applier for \
             this case, so nothing is posted; a person must look (run vault verify, and the corpus history)"
        ))
    };
    if stamp.case.as_deref() != Some(case_id) {
        return why("names another case");
    }
    if !stamp
        .proposal
        .as_deref()
        .is_some_and(|p| p.eq_ignore_ascii_case(&request.id))
    {
        return why("cites another proposal");
    }
    if stamp.base != proposal.base {
        return why("cites another prior page than the request committed to");
    }
    match written_stamp(text, case_id, written) {
        Ok(_) => Ok(stamp.page_digest.unwrap_or_default()),
        Err(e) => why(&format!("does not check: {e}")),
    }
}

/// The file of page `page` inside `vault_dir`, resolved strictly:
/// the id must pass the vault's own page-path
/// rules (`vault_core::page::page_rel_path`: relative, no `..`, no hidden or
/// empty component, no furniture directory); no component on disk may be a
/// symbolic link; every directory on the way must exist and be a directory;
/// each component must be named on disk exactly as in the id (byte for byte,
/// so a case-folding or normalising file system cannot alias another page);
/// and the resolved directory must lie under the vault's resolved root.
/// The page itself may be absent (a creation).
pub(crate) fn resolve_page_path(vault_dir: &Path, page: &str) -> Result<PathBuf, String> {
    use std::path::Component;
    let rel = vault_core::page::page_rel_path(page)?;
    let root = std::fs::canonicalize(vault_dir)
        .map_err(|e| format!("the vault {}: {e}", vault_dir.display()))?;
    let parts: Vec<&std::ffi::OsStr> = rel
        .components()
        .map(|c| match c {
            Component::Normal(n) => Ok(n),
            _ => Err(format!("page id {page:?} does not resolve to a plain path")),
        })
        .collect::<Result<_, _>>()?;
    let mut at = root.clone();
    for (i, name) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        let named_exactly = std::fs::read_dir(&at)
            .map_err(|e| format!("{}: {e}", at.display()))?
            .flatten()
            .any(|entry| entry.file_name().as_os_str() == *name);
        at.push(name);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(format!("page id {page:?}: {} is a symbolic link; the vault's pages are never followed through one", at.display()))
            }
            Ok(m) if !last && !m.is_dir() => return Err(format!("page id {page:?}: {} is not a directory", at.display())),
            Ok(m) if last && !m.is_file() => return Err(format!("page id {page:?}: {} is not a file", at.display())),
            Ok(_) if !named_exactly => {
                return Err(format!(
                    "page id {page:?}: the file system finds {} under another spelling (case or Unicode form); the vault compares names exactly",
                    at.display()
                ))
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && last => {}
            Err(e) => return Err(format!("page id {page:?}: {}: {e}", at.display())),
        }
    }
    let dir = at
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root.clone());
    let resolved = std::fs::canonicalize(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !resolved.starts_with(&root) {
        return Err(format!("page id {page:?} resolves outside the vault"));
    }
    Ok(at)
}

#[cfg(test)]
mod tests {
    //! `vault apply` against the fake forum (its decisions API and receipt
    //! endpoint over real HTTP with NIP-98, `forum_confirmation::test_forum`)
    //! and the fake relay over a real websocket, through the production
    //! [`LiveForum`], a real store, journal and page directory.
    use std::sync::{Arc, Mutex};

    use nostr_sdk::prelude::*;
    use vault_core::proposal::Level;

    use super::*;
    use crate::services::acsp::client::test_support::{ws_relay_shared, ForumRelay};
    use crate::services::acsp::forum_confirmation::test_forum::{serve_api, Forum};
    use crate::services::vault_files::TEMPORARY_SUFFIX;

    const PAGE: &str = "Golden";
    const BEFORE: &str = "---\ntype: Class\nquality: 0.35\n---\nbody\n";
    const DIFF: &str =
        "--- a/Golden\n+++ b/Golden\n@@ -1,5 +1,5 @@\n ---\n type: Class\n-quality: 0.35\n+quality: 0.55\n ---\n body\n";

    fn human() -> Keys {
        Keys::parse("7f3b6c1a2d4e5f60718293a4b5c6d7e8f90112233445566778899aabbccddeef").unwrap()
    }
    fn custodian() -> Keys {
        Keys::parse("1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f809").unwrap()
    }
    fn now() -> u64 {
        Timestamp::now().as_u64()
    }
    fn development() -> crate::config::security_profile::ProductionDetermination {
        crate::config::security_profile::ProductionDetermination {
            production: false,
            from: "a test".into(),
        }
    }

    /// The pages under `vault` as a commit.
    fn commit(vault: &Path) {
        for args in [
            &["init", "-q"][..],
            &["add", "-A"],
            &["commit", "-q", "-m", "state"],
        ] {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(vault)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
        }
    }

    struct World {
        _dir: tempfile::TempDir,
        journal: PathBuf,
        vault: PathBuf,
        repo: SqliteEnrichmentRepository,
        forum: Arc<Mutex<Forum>>,
        relay: Arc<Mutex<ForumRelay>>,
        proposer: Keys,
        live: LiveForum,
        policy: AgentOnlyPolicy,
        corpus_roster: vault_core::roster::Roster,
        allow_no_human_signer: bool,
    }

    impl World {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let journal = dir.path().join("acsp-requests");
            let vault = dir.path().join("knowledge");
            std::fs::create_dir_all(&journal).unwrap();
            std::fs::create_dir_all(&vault).unwrap();
            std::fs::write(vault.join(format!("{PAGE}.md")), BEFORE).unwrap();
            commit(&vault);
            let repo = SqliteEnrichmentRepository::open(&dir.path().join("enrichment.sqlite3"))
                .await
                .unwrap();
            let forum = Arc::new(Mutex::new(Forum::default()));
            let base = serve_api(forum.clone()).await;
            let relay = Arc::new(Mutex::new(ForumRelay::default()));
            let (url, _, _) = ws_relay_shared(relay.clone(), None).await;
            let proposer = Keys::generate();
            // The vault key is a registered agent on the forum.
            forum
                .lock()
                .unwrap()
                .agents
                .insert(proposer.public_key().to_hex());
            let client = Client::new(proposer.clone());
            client.add_relay(url.as_str()).await.unwrap();
            client.connect().await;
            client
                .wait_for_connection(std::time::Duration::from_secs(5))
                .await;
            let live = LiveForum::new(
                Some(&base),
                reqwest::Client::builder().no_proxy().build().unwrap(),
                proposer.secret_key().to_secret_bytes(),
                client,
                ForumHealth::default(),
            );
            let corpus_roster = vault_core::roster::Roster::from_yaml_str(&format!(
                "principals:\n  - did: did:nostr:{}\n    label: owner\n    kind: human\n",
                human().public_key().to_hex()
            ));
            Self {
                _dir: dir,
                journal,
                vault,
                repo,
                forum,
                relay,
                proposer,
                live,
                policy: no_human_signer_policy(false, &development()).unwrap(),
                corpus_roster,
                allow_no_human_signer: false,
            }
        }

        fn applier(&self) -> VaultApplier<'_> {
            VaultApplier {
                repo: &self.repo,
                forum: &self.live,
                journal_dir: &self.journal,
                vault_dir: &self.vault,
                own_pubkey: self.proposer.public_key().to_hex(),
                authority: DecisionAuthority {
                    roster: ApproverRoster::parse(&format!(
                        "{},{}:custodial",
                        human().public_key().to_hex(),
                        custodian().public_key().to_hex()
                    ))
                    .unwrap(),
                    agent_keys: [self.proposer.public_key().to_hex()].into_iter().collect(),
                    policy: self.policy,
                    now_s: now() + 60,
                },
                corpus_roster: self.corpus_roster.clone(),
                allow_no_human_signer: self.allow_no_human_signer,
            }
        }

        async fn apply(&self, case_id: &str) -> VaultApplyOutcome {
            self.applier().apply(case_id).await.unwrap()
        }

        /// A whole run: the sweep, the re-confirmation of written cases, then
        /// the case.
        async fn run(&self, case_id: &str) -> VaultApplyReport {
            self.applier().run(case_id).await.unwrap()
        }

        /// `vault propose`: the signed 31402 the relay takes, raising the
        /// case on the forum. Returns the request and the case id.
        fn propose(&self, proposal: &PatchProposal) -> (Event, String) {
            let case_id = vault_core::apply::case_id_for(proposal);
            self.propose_as(
                &self.proposer,
                proposal,
                &case_id,
                &serde_json::to_string(proposal).unwrap(),
            )
        }

        fn propose_as(
            &self,
            keys: &Keys,
            proposal: &PatchProposal,
            case_id: &str,
            content: &str,
        ) -> (Event, String) {
            let request = EventBuilder::new(Kind::Custom(31402), content)
                .tags([
                    Tag::identifier(case_id),
                    Tag::parse(["context_url", &proposal.iri]).unwrap(),
                    Tag::parse(["level", proposal.level.as_str()]).unwrap(),
                    Tag::parse(["panel", "ontology-governance"]).unwrap(),
                ])
                .custom_created_at(Timestamp::from(now() - 100))
                .sign_with_keys(keys)
                .unwrap();
            self.relay.lock().unwrap().store(request.clone());
            self.forum.lock().unwrap().raise(&request);
            (request, case_id.to_string())
        }

        /// A decision the forum takes (its row and receipt, and the relay).
        fn decide(&self, decider: &Keys, request: &Event, action: &str) -> Event {
            let d = EventBuilder::new(
                Kind::Custom(31403),
                serde_json::json!({ "action": action, "reasoning": "Checked against the cited source." }).to_string(),
            )
            .tags([Tag::identifier(request.tags.identifier().unwrap()), Tag::event(request.id)])
            .custom_created_at(Timestamp::from(now() - 50))
            .sign_with_keys(decider)
            .unwrap();
            self.publish(&d);
            d
        }

        fn supersede(&self, decider: &Keys, case_id: &str, of: &Event, action: &str) -> Event {
            let s = EventBuilder::new(
                Kind::Custom(31403),
                serde_json::json!({ "action": action, "reasoning": "Withdrawn after a second review." }).to_string(),
            )
            .tags([Tag::identifier(case_id), Tag::parse(["e", &of.id.to_hex(), "", "supersedes"]).unwrap()])
            .custom_created_at(Timestamp::from(now() - 40))
            .sign_with_keys(decider)
            .unwrap();
            self.publish(&s);
            s
        }

        fn publish(&self, e: &Event) {
            self.forum.lock().unwrap().project(e);
            self.relay.lock().unwrap().store(e.clone());
        }

        fn page(&self) -> String {
            std::fs::read_to_string(self.vault.join(format!("{PAGE}.md"))).unwrap()
        }

        async fn status(&self, case_id: &str) -> String {
            self.repo
                .get(case_id)
                .await
                .unwrap()
                .map(|c| c.status)
                .unwrap_or_default()
        }
    }

    fn proposal() -> PatchProposal {
        PatchProposal::new(
            Level::Content,
            "urn:ngm:class:golden",
            PAGE,
            "quality is understated",
            DIFF,
            vec![],
            "process:vault/1.0",
            "visionGraph@abc1234",
        )
        .with_base(page_digest(Some(BEFORE)))
    }

    fn code(o: &VaultApplyOutcome) -> String {
        match o {
            VaultApplyOutcome::Refused { code, .. } => code.clone(),
            VaultApplyOutcome::Held { class, .. } => format!("held:{class}"),
            other => format!("{other:?}"),
        }
    }

    /// End to end: proposed, decided by a test human key on the forum,
    /// applied; the page holds the changed fact and its provenance cites
    /// both signed events; the forum holds exactly one `applied` receipt,
    /// posted by the key that raised the case after `consumer-received`.
    /// Applying again changes nothing and posts nothing (idempotence). And
    /// census item 17's first case: before the decision exists, nothing
    /// changes.
    #[tokio::test]
    async fn end_to_end_propose_decide_apply_and_inspect() {
        let w = World::new().await;
        let p = proposal();
        let (request, case_id) = w.propose(&p);
        assert!(case_id.starts_with("vault-"));
        // No decision yet: refused, nothing written.
        assert_eq!(code(&w.apply(&case_id).await), "NO_DECISION");
        assert_eq!(w.page(), BEFORE);
        let decision = w.decide(&human(), &request, "approve");
        let outcome = w.apply(&case_id).await;
        let VaultApplyOutcome::Applied {
            decision_event_id,
            proposal_event_id,
            state,
            ..
        } = &outcome
        else {
            panic!("{outcome:?}")
        };
        assert_eq!(decision_event_id, &decision.id.to_hex());
        assert_eq!(proposal_event_id, &request.id.to_hex());
        assert_eq!(state, "human-reviewed");
        // The vault: the changed fact and its provenance.
        let page = w.page();
        assert!(
            page.contains("quality: 0.55") && page.contains("status: stable"),
            "{page}"
        );
        let parsed = vault_core::page::Page::parse("", "", PAGE, &page).unwrap();
        let stamp = parsed.okf().verified.last().cloned().unwrap();
        assert_eq!(
            stamp.by.as_string(),
            format!("did:nostr:{}", human().public_key().to_hex())
        );
        assert_eq!(
            stamp.extensions["decision"].as_str(),
            Some(decision.id.to_hex().as_str())
        );
        assert_eq!(
            stamp.extensions["proposal"].as_str(),
            Some(request.id.to_hex().as_str())
        );
        assert_eq!(stamp.extensions["case"].as_str(), Some(case_id.as_str()));
        assert!(stamp.extensions["content_digest"]
            .as_str()
            .unwrap()
            .starts_with("sha256-v1:"));
        // The forum: exactly one `applied`, after `consumer-received`, by the
        // key that raised the case.
        let accepted = w.forum.lock().unwrap().accepted.clone();
        let proposer = w.proposer.public_key().to_hex();
        assert_eq!(
            accepted,
            vec![
                (
                    decision.id.to_hex(),
                    "consumer-received".to_string(),
                    proposer.clone()
                ),
                (decision.id.to_hex(), "applied".to_string(), proposer),
            ]
        );
        assert_eq!(w.status(&case_id).await, "elevated");
        let log = w.repo.transitions_for(&case_id).await.unwrap();
        assert!(log.iter().any(|t| t.to_status == "elevating"
            && t.detail
                .as_deref()
                .is_some_and(|d| d.starts_with(&format!("vault:{PAGE}.md#sha256:")))));
        // Again: nothing written, nothing posted.
        assert_eq!(
            w.apply(&case_id).await,
            VaultApplyOutcome::AlreadyApplied {
                case_id: case_id.clone()
            }
        );
        assert_eq!(w.page(), page);
        assert_eq!(w.forum.lock().unwrap().accepted.len(), 2);
    }

    /// Census item 17: the responder's authority is checked. A decision by a
    /// key off VisionClaw's roster is not admitted; a roster key the corpus
    /// roster does not call human cannot promote. Neither changes the page.
    #[tokio::test]
    async fn the_deciders_authority_is_checked_before_any_page_changes() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        w.decide(&Keys::generate(), &request, "approve");
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "NOT_ADMISSIBLE", "{o:?}");
        assert_eq!(w.page(), BEFORE);

        // On VisionClaw's roster as a human, but not a human principal in the
        // corpus's attribution roster.
        let mut w = World::new().await;
        w.corpus_roster = vault_core::roster::Roster::default();
        let (request, case_id) = w.propose(&proposal());
        w.decide(&human(), &request, "approve");
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "NOT_HUMAN", "{o:?}");
        assert_eq!(w.page(), BEFORE);
        assert_eq!(w.status(&case_id).await, "failed");
    }

    /// Census item 17: `applied` is accepted only under the endpoint's own
    /// rules. The fake follows them (case owner or admin; the ladder; the
    /// compare-and-swap): another key is refused, a skipped
    /// `consumer-received` is refused, a repeat is refused as a regression.
    #[tokio::test]
    async fn the_receipt_follows_the_endpoints_rules() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        let decision = w.decide(&human(), &request, "approve");
        let id = decision.id.to_hex();
        let other = LiveForum::new(
            Some(w.live.api.as_deref().unwrap()),
            w.live.http.clone(),
            Keys::generate().secret_key().to_secret_bytes(),
            w.live.relay.clone(),
            ForumHealth::default(),
        );
        // Not a registered agent: 403, not-configured.
        let f = other
            .post_receipt_stage(&id, "consumer-received", "x")
            .await
            .unwrap_err();
        assert_eq!(f.class, FailureClass::NotConfigured, "{f}");
        assert!(f.why.contains("only a registered agent or an admin"), "{f}");
        // Registered, but not the agent that raised the case: 403.
        let other_key = nostr_sdk::Keys::parse(&hex::encode(other.secret))
            .unwrap()
            .public_key()
            .to_hex();
        w.forum.lock().unwrap().agents.insert(other_key);
        let f = other
            .post_receipt_stage(&id, "consumer-received", "x")
            .await
            .unwrap_err();
        assert!(
            f.why.contains("only the agent that raised this case"),
            "{f}"
        );
        assert!(w.forum.lock().unwrap().accepted.is_empty());
        // A lost compare-and-swap is retried once, then taken.
        w.forum.lock().unwrap().lose_next_swap = true;
        // `applied` before `consumer-received`: refused, and not taken as done.
        assert_eq!(
            w.live
                .post_receipt_stage(&id, "applied", "x")
                .await
                .unwrap_err()
                .class,
            FailureClass::Unreachable
        );
        assert!(w.forum.lock().unwrap().accepted.is_empty());
        w.live
            .post_receipt_stage(&id, "consumer-received", "x")
            .await
            .unwrap();
        w.live
            .post_receipt_stage(&id, "applied", "x")
            .await
            .unwrap();
        // A repeat: the forum refuses it as a regression, which says it holds
        // this stage or a later one, not which: never read as accepted.
        assert!(matches!(
            w.live
                .post_receipt_stage(&id, "applied", "x")
                .await
                .unwrap(),
            ReceiptAnswer::NotAdvanced(_)
        ));
        assert_eq!(w.forum.lock().unwrap().applied_count(&id), 1);
        let _ = case_id;
    }

    /// The refusals of the request and the decision.
    #[tokio::test]
    async fn refusals_of_the_request_and_the_decision() {
        let w = World::new().await;
        let p = proposal();
        // The old id form, and a foreign id.
        assert_eq!(code(&w.apply(p.digest_hex()).await), "LEGACY_CASE_ID");
        assert_eq!(
            code(&w.apply(&format!("vc-vault-{}", p.digest_hex())).await),
            "LEGACY_CASE_ID"
        );
        assert_eq!(code(&w.apply("vc-elev-golden").await), "NOT_A_VAULT_CASE");
        // No request signed by this key.
        assert_eq!(
            code(&w.apply(&vault_core::apply::case_id_for(&p)).await),
            "NO_REQUEST"
        );
        // A request signed by another key is not this applier's to apply.
        let stranger = Keys::generate();
        let mut other = p.clone();
        other.hypothesis = "another hypothesis".into();
        let other = PatchProposal::new(
            other.level,
            other.iri,
            other.page,
            other.hypothesis,
            other.diff,
            vec![],
            other.proposer,
            other.generation,
        );
        let (_, foreign) = w.propose_as(
            &stranger,
            &other,
            &vault_core::apply::case_id_for(&other),
            &serde_json::to_string(&other).unwrap(),
        );
        assert_eq!(code(&w.apply(&foreign).await), "NO_REQUEST");
        // Content that does not hash to its digest (altered after proposing).
        let mut altered = PatchProposal::new(
            p.level,
            p.iri.clone(),
            p.page.clone(),
            "third",
            p.diff.clone(),
            vec![],
            p.proposer.clone(),
            p.generation.clone(),
        );
        let altered_case = vault_core::apply::case_id_for(&altered);
        altered.diff = altered.diff.replace("0.55", "0.99");
        w.propose_as(
            &w.proposer,
            &altered,
            &altered_case,
            &serde_json::to_string(&altered).unwrap(),
        );
        assert_eq!(code(&w.apply(&altered_case).await), "DIGEST_MISMATCH");
        // A rejection.
        let (request, case_id) = w.propose(&p);
        w.decide(&human(), &request, "reject");
        assert_eq!(code(&w.apply(&case_id).await), "NOT_APPROVED");
        assert_eq!(w.page(), BEFORE);
    }

    /// The request a case was opened with is what is applied: once its journal entry is gone or
    /// altered, nothing is, though the forum still has the case.
    #[tokio::test]
    async fn a_recorded_request_that_is_gone_or_altered_is_refused() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        assert_eq!(code(&w.apply(&case_id).await), "NO_DECISION");
        w.decide(&human(), &request, "approve");
        let entry = w.journal.join(format!("{}.json", request.id.to_hex()));
        let genuine = std::fs::read_to_string(&entry).unwrap();
        let altered = genuine.replace("understated", "overstated");
        assert_ne!(altered, genuine);
        std::fs::write(&entry, altered).unwrap();
        assert_eq!(code(&w.apply(&case_id).await), "INVALID_REQUEST");
        std::fs::remove_file(&entry).unwrap();
        assert_eq!(code(&w.apply(&case_id).await), "REQUEST_MISSING");
        assert_eq!(w.page(), BEFORE);
        // Control: the genuine entry is applied.
        std::fs::write(&entry, genuine).unwrap();
        let o = w.apply(&case_id).await;
        assert!(matches!(o, VaultApplyOutcome::Applied { .. }), "{o:?}");
    }

    #[tokio::test]
    async fn a_case_that_ran_out_is_never_applied() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        assert_eq!(code(&w.apply(&case_id).await), "NO_DECISION");
        assert!(w.repo.expire_if_pending(&case_id).await.unwrap());
        w.decide(&human(), &request, "approve");
        assert_eq!(code(&w.apply(&case_id).await), "CLOSED");
        assert_eq!(w.page(), BEFORE);
    }

    #[tokio::test]
    async fn a_page_that_cannot_be_read_is_refused_and_left_alone() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        w.decide(&human(), &request, "approve");
        let page = w.vault.join(format!("{PAGE}.md"));
        std::fs::write(&page, b"\xff\xfe").unwrap();
        assert_eq!(code(&w.apply(&case_id).await), "PAGE_UNREADABLE");
        assert_eq!(std::fs::read(&page).unwrap(), b"\xff\xfe");
        assert!(w.forum.lock().unwrap().accepted.is_empty());
    }

    /// A vault this process may not write to.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_page_that_cannot_be_written_is_refused_and_nothing_is_posted() {
        use std::os::unix::fs::PermissionsExt;
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        w.decide(&human(), &request, "approve");
        let mode = |m| std::fs::set_permissions(&w.vault, PermissionsExt::from_mode(m)).unwrap();
        mode(0o555);
        if std::fs::write(w.vault.join("probe"), "").is_ok() {
            mode(0o755);
            eprintln!("skipped: this user may write anywhere");
            return;
        }
        let refused = code(&w.apply(&case_id).await);
        mode(0o755);
        assert_eq!(refused, "WRITE_FAILED");
        assert_eq!(w.page(), BEFORE);
        assert!(w.forum.lock().unwrap().accepted.is_empty());
    }

    /// Not in force: an approval the forum's chain overturned, recorded at
    /// the point of use; and a custodial approval in production.
    #[tokio::test]
    async fn an_approval_not_in_force_or_custodial_in_production_is_not_applied() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        let approval = w.decide(&human(), &request, "approve");
        // Recorded locally first (pending → approved), then overturned.
        let a = w.applier();
        a.request(&case_id).await.unwrap().unwrap();
        assert!(a
            .record_forum_decision(&case_id, &w.repo.get(&case_id).await.unwrap().unwrap())
            .await
            .unwrap()
            .is_none());
        assert_eq!(w.status(&case_id).await, "approved");
        w.supersede(&human(), &case_id, &approval, "reject");
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "NOT_IN_FORCE", "{o:?}");
        assert_eq!(w.page(), BEFORE);

        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        w.decide(&custodian(), &request, "approve");
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "NOT_ADMISSIBLE", "{o:?}");
        assert_eq!(w.page(), BEFORE);
    }

    /// The policy of a run is strict
    /// whatever the build and environment; `--allow-no-human-signer` admits a
    /// custodial approval only where no production profile is declared.
    #[test]
    fn the_custodial_policy_is_strict_unless_the_command_line_names_the_exception() {
        let production = crate::config::security_profile::ProductionDetermination {
            production: true,
            from: "VISIONCLAW_SECURITY_PROFILE=public".into(),
        };
        assert_eq!(
            no_human_signer_policy(false, &development()).unwrap(),
            AgentOnlyPolicy::refused()
        );
        assert_eq!(
            no_human_signer_policy(false, &production).unwrap(),
            AgentOnlyPolicy::refused()
        );
        assert!(
            no_human_signer_policy(true, &development())
                .unwrap()
                .allowed
        );
        let refused = no_human_signer_policy(true, &production).unwrap_err();
        assert!(
            refused.contains("--allow-no-human-signer is refused"),
            "{refused}"
        );
    }

    /// Item 1a: in a development build with no flag, a custodial key's
    /// approval changes nothing, and a custodial re-approval of a human's
    /// approval does not carry the case either. Failed at 23a0e07b2 through
    /// the command line (`apply_cli`), where the policy came from the build.
    #[tokio::test]
    async fn a_custodial_approval_is_refused_without_the_flag() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        w.decide(&custodian(), &request, "approve");
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "NOT_ADMISSIBLE", "{o:?}");
        assert_eq!(w.page(), BEFORE);
        assert!(w.forum.lock().unwrap().accepted.is_empty());
    }

    /// With `--allow-no-human-signer` (development only): the change is
    /// applied without a human's promotion, the stamp and the case's record
    /// say "no human signer".
    #[tokio::test]
    async fn a_custodial_approval_under_the_flag_is_labelled_no_human_signer() {
        let mut w = World::new().await;
        w.policy = no_human_signer_policy(true, &development()).unwrap();
        w.allow_no_human_signer = true;
        let (request, case_id) = w.propose(&proposal());
        w.decide(&custodian(), &request, "approve");
        let o = w.apply(&case_id).await;
        let VaultApplyOutcome::Applied { state, .. } = &o else {
            panic!("{o:?}")
        };
        assert_eq!(state, "machine-confirmed");
        let page = w.page();
        assert!(
            page.contains("quality: 0.55")
                && page.contains("no human signer")
                && !page.contains("status: stable"),
            "{page}"
        );
        let log = w.repo.transitions_for(&case_id).await.unwrap();
        assert!(
            log.iter().any(|t| t.to_status == "elevating"
                && t.reason
                    .as_deref()
                    .is_some_and(|r| r.contains("no human signer"))),
            "{log:?}"
        );
    }

    /// The forum unreachable at the point of use: held, nothing written; the
    /// page changed under the proposal: `STALE`, nothing written.
    #[tokio::test]
    async fn an_unreachable_forum_or_a_stale_page_writes_nothing() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        w.decide(&human(), &request, "approve");
        w.forum.lock().unwrap().down = true;
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "held:unreachable", "{o:?}");
        assert_eq!(w.page(), BEFORE);
        w.forum.lock().unwrap().down = false;
        std::fs::write(
            w.vault.join(format!("{PAGE}.md")),
            "---\ntype: Class\nquality: 0.40\n---\nbody\n",
        )
        .unwrap();
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "STALE", "{o:?}");
        assert!(w.page().contains("quality: 0.40"));
        assert_eq!(w.status(&case_id).await, "failed");
    }

    /// Item 3: an edit made to the page after it
    /// was proposed, below the diff's context, is refused `STALE` and nothing
    /// is written or posted; the human's stamp never attests a line the human
    /// did not see. Failed at 23a0e07b2 (reproduced by the reviewer, probe 3).
    #[tokio::test]
    async fn an_edit_after_proposing_is_refused_stale() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        w.decide(&human(), &request, "approve");
        let edited = format!("{BEFORE}INJECTED AFTER PROPOSAL\n");
        std::fs::write(w.vault.join(format!("{PAGE}.md")), &edited).unwrap();
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "STALE", "{o:?}");
        assert_eq!(w.page(), edited);
        assert!(w.forum.lock().unwrap().accepted.is_empty());
    }

    /// Item 4a: a page carrying a
    /// hand-written stamp naming the decision is not taken as applied: the
    /// run is refused `STAMP_MISMATCH`, writes nothing and posts nothing.
    /// Failed at 23a0e07b2 (the run posted `applied` without writing).
    #[tokio::test]
    async fn a_hand_written_stamp_is_refused_and_nothing_is_posted() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        let decision = w.decide(&human(), &request, "approve");
        let forged = format!(
            "---\ntype: Other\nverified:\n- by: did:nostr:{}\n  at: 2026-12-21T09:30:00Z\n  decision: {}\n  case: {case_id}\n---\nunrelated\n",
            human().public_key().to_hex(),
            decision.id.to_hex()
        );
        std::fs::write(w.vault.join(format!("{PAGE}.md")), &forged).unwrap();
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "STAMP_MISMATCH", "{o:?}");
        assert_eq!(w.page(), forged);
        assert!(w.forum.lock().unwrap().accepted.is_empty());
    }

    /// Item 5: a page id that would leave the
    /// vault, a symbolic link on the way, a directory that is not one, or a
    /// name the file system finds under another spelling, is refused before
    /// anything is read or written. Failed at 23a0e07b2 (`../../outside`,
    /// absolute paths and subdirectories bound; probe 4).
    #[test]
    fn a_page_resolves_strictly_inside_the_vault() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("knowledge");
        std::fs::create_dir_all(vault.join("ETSI")).unwrap();
        std::fs::write(vault.join("Golden.md"), BEFORE).unwrap();
        std::fs::write(vault.join("ETSI/Domain.md"), BEFORE).unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, vault.join("link")).unwrap();
        std::os::unix::fs::symlink(vault.join("Golden.md"), vault.join("Alias.md")).unwrap();
        let root = std::fs::canonicalize(&vault).unwrap();
        assert_eq!(
            resolve_page_path(&vault, "Golden").unwrap(),
            root.join("Golden.md")
        );
        assert_eq!(
            resolve_page_path(&vault, "ETSI/Domain").unwrap(),
            root.join("ETSI/Domain.md")
        );
        assert_eq!(
            resolve_page_path(&vault, "New Page").unwrap(),
            root.join("New Page.md")
        );
        for bad in [
            "../outside/x",
            "/tmp/r19-absolute",
            "link/Page",
            "Alias",
            "Golden.md/x",
            "Missing/Page",
            "golden",
        ] {
            let r = resolve_page_path(&vault, bad);
            if bad == "golden" && r.is_ok() {
                // A case-sensitive file system: `golden` is simply absent (a
                // creation would make a new page, which binding refuses for an
                // amendment as NO_PAGE).
                continue;
            }
            assert!(r.is_err(), "{bad:?} resolved: {r:?}");
        }
    }

    /// Item 6a: a run before the decision opens
    /// the case from the request it finds; the proposer then re-posts the
    /// same change (a newer request, as `vault propose` run again) and the
    /// human's decision cites the newer one. The pending case follows it and
    /// is applied. Failed at 23a0e07b2: refused `NOT_ADMISSIBLE`
    /// (`decision_binding_mismatch`) on every run from that data directory.
    #[tokio::test]
    async fn a_change_re_posted_while_undecided_is_applied_from_the_newer_request() {
        let w = World::new().await;
        let p = proposal();
        let (first, case_id) = w.propose(&p);
        assert_eq!(code(&w.apply(&case_id).await), "NO_DECISION");
        let newer = EventBuilder::new(Kind::Custom(31402), serde_json::to_string(&p).unwrap())
            .tags([Tag::identifier(&case_id)])
            .custom_created_at(Timestamp::from(now() - 90))
            .sign_with_keys(&w.proposer)
            .unwrap();
        w.relay.lock().unwrap().store(newer.clone());
        w.forum.lock().unwrap().raise(&newer);
        let decision = w.decide(&human(), &newer, "approve");
        let o = w.apply(&case_id).await;
        let VaultApplyOutcome::Applied {
            proposal_event_id,
            decision_event_id,
            ..
        } = &o
        else {
            panic!("{o:?}")
        };
        assert_eq!(proposal_event_id, &newer.id.to_hex());
        assert_eq!(decision_event_id, &decision.id.to_hex());
        let body = w.repo.get(&case_id).await.unwrap().unwrap().proposal_json;
        assert_eq!(
            body["rebound_from_requests"][0].as_str(),
            Some(first.id.to_hex().as_str())
        );
    }

    /// A decision citing a request another key signed, for the same change and
    /// case, does not move the case to it: the request is found by its id and
    /// refused for its signer.
    #[tokio::test]
    async fn a_request_another_key_signed_is_not_followed() {
        let w = World::new().await;
        let p = proposal();
        let (_, case_id) = w.propose(&p);
        assert_eq!(code(&w.apply(&case_id).await), "NO_DECISION");
        let foreign = EventBuilder::new(Kind::Custom(31402), serde_json::to_string(&p).unwrap())
            .tags([Tag::identifier(&case_id)])
            .custom_created_at(Timestamp::from(now() - 90))
            .sign_with_keys(&Keys::generate())
            .unwrap();
        w.relay.lock().unwrap().store(foreign.clone());
        w.decide(&human(), &foreign, "approve");
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "NOT_ADMISSIBLE", "{o:?}");
        assert_eq!(w.page(), BEFORE);
        let body = w.repo.get(&case_id).await.unwrap().unwrap().proposal_json;
        assert_eq!(body.get("rebound_from_requests"), None, "{body}");
    }

    /// The expiry is that of the request the case is bound to now. A proposal
    /// signed with a date, then posted again without one, never expires: the
    /// forum judges by the newer request, and so does VisionClaw.
    #[tokio::test]
    async fn a_case_re_posted_without_a_date_no_longer_expires() {
        let w = World::new().await;
        let mut old = proposal();
        old.stale_after = Some(rfc3339(now() - 45));
        let (_, case_id) = w.propose(&old);
        assert_eq!(code(&w.apply(&case_id).await), "NO_DECISION");
        let newer = EventBuilder::new(
            Kind::Custom(31402),
            serde_json::to_string(&proposal()).unwrap(),
        )
        .tags([Tag::identifier(&case_id)])
        .custom_created_at(Timestamp::from(now() - 90))
        .sign_with_keys(&w.proposer)
        .unwrap();
        w.relay.lock().unwrap().store(newer.clone());
        w.forum.lock().unwrap().raise(&newer);
        let approval = w.decide(&human(), &newer, "approve");
        let o = w.apply(&case_id).await;
        assert!(matches!(o, VaultApplyOutcome::Applied { .. }), "{o:?}");
        let written = w.page();
        // Signed after the old date: the forum admits it, and so do we.
        w.supersede(&human(), &case_id, &approval, "approve");
        let r = w.run(&case_id).await;
        assert!(r.needs_person.is_empty(), "{:?}", r.needs_person);
        assert_eq!(w.page(), written);
        let body = w.repo.get(&case_id).await.unwrap().unwrap().proposal_json;
        assert_eq!(body["proposal"].get("stale_after"), None, "{body}");
    }

    /// Item 6a: a case left opened without its request (a run that stopped
    /// between the two writes, before they were one) is bound on the next run
    /// instead of refused for ever.
    #[tokio::test]
    async fn a_case_opened_without_its_request_is_bound_on_the_next_run() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        w.repo
            .open_case(&EnrichmentProposal {
                case_id: case_id.clone(),
                category: Some(VAULT_CASE_CATEGORY.to_string()),
                source_iri: None,
                proposal_json: serde_json::json!({ "proposal": proposal(), "page": PAGE }),
                status: "pending".into(),
                created_at: 0,
                updated_at: 0,
            })
            .await
            .unwrap();
        w.decide(&human(), &request, "approve");
        let o = w.apply(&case_id).await;
        assert!(matches!(o, VaultApplyOutcome::Applied { .. }), "{o:?}");
    }

    /// Item 6b (B7): the forum already holds another final stage (an admin
    /// recorded `not-applied`): the page is written, the run reports the
    /// receipt state as unknown for a person (exit 4), and the case stays
    /// recorded as written, not receipted. Failed at 23a0e07b2: reported
    /// "the forum holds the applied receipt" (`apply_cli`).
    #[tokio::test]
    async fn a_receipt_the_forum_holds_at_another_stage_is_unknown_not_applied() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        let decision = w.decide(&human(), &request, "approve");
        w.forum.lock().unwrap().receipts.insert(
            decision.id.to_hex(),
            ("not-applied".into(), case_id.clone()),
        );
        let o = w.apply(&case_id).await;
        let VaultApplyOutcome::Held { class, reason, .. } = &o else {
            panic!("{o:?}")
        };
        assert_eq!(class, "receipt-unknown");
        assert!(
            reason.starts_with("receipt state unknown; the page is written; a person must"),
            "{reason}"
        );
        assert_eq!(o.exit_code(), 4);
        assert_eq!(w.status(&case_id).await, "elevating");
        assert_eq!(
            w.forum.lock().unwrap().applied_count(&decision.id.to_hex()),
            0
        );
    }

    /// Item 6d (B10): a temporary file a stopped run left in the vault (any
    /// directory) is removed by the next run and reported.
    #[tokio::test]
    async fn a_temporary_file_left_by_a_stopped_run_is_removed() {
        let w = World::new().await;
        std::fs::create_dir_all(w.vault.join("ETSI")).unwrap();
        for f in [
            format!(".{PAGE}.md.writing{TEMPORARY_SUFFIX}"),
            format!("ETSI/.Domain.md.writing{TEMPORARY_SUFFIX}"),
        ] {
            std::fs::write(w.vault.join(f), "partial").unwrap();
        }
        let (request, case_id) = w.propose(&proposal());
        w.decide(&human(), &request, "approve");
        let r = w.run(&case_id).await;
        assert!(
            matches!(r.outcome, VaultApplyOutcome::Applied { .. }),
            "{r:?}"
        );
        assert_eq!(r.removed_temporary_files.len(), 2, "{r:?}");
        let left: Vec<_> = std::fs::read_dir(&w.vault)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert!(
            !left
                .iter()
                .any(|n| n.to_string_lossy().ends_with(TEMPORARY_SUFFIX)),
            "{left:?}"
        );
    }

    /// It goes into the reason of another case, so an address that was stored earlier must not
    /// come with it.
    #[tokio::test]
    async fn an_old_reason_is_quoted_without_the_address_in_it() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        w.decide(&human(), &request, "approve");
        w.run(&case_id).await;
        let old = "blocked: not at wss://made-up-user:made-up-pass@relay.example/made-up";
        let other = EnrichmentProposal {
            case_id: format!("{case_id}-other"),
            ..w.repo.get(&case_id).await.unwrap().unwrap()
        };
        w.repo.open_case(&other).await.unwrap();
        assert!(w
            .repo
            .mark_publish_failed(&other.case_id, old)
            .await
            .unwrap());
        assert_eq!(
            w.applier().last_reason(&other.case_id).await,
            "blocked: not at wss://relay.example"
        );
        let log = w.repo.transitions_for(&other.case_id).await.unwrap();
        assert_eq!(log.last().unwrap().reason.as_deref(), Some(old));
    }

    #[tokio::test]
    async fn a_page_written_before_a_late_approval_is_reported_as_decided_after_expiry() {
        let w = World::new().await;
        let mut p = proposal();
        // The decision (dated 50 s ago) is in time; the second approval, 40 s
        // ago, is not.
        p.stale_after = Some(rfc3339(now() - 45));
        let (request, case_id) = w.propose(&p);
        let approval = w.decide(&human(), &request, "approve");
        assert!(!code(&w.apply(&case_id).await).starts_with("held"));
        let written = w.page();
        assert_ne!(written, BEFORE);
        w.supersede(&human(), &case_id, &approval, "approve");

        let r = w.run(&case_id).await;
        assert_eq!(r.needs_person.len(), 1, "{r:?}");
        let reason = &r.needs_person[0].reason;
        assert!(reason.contains(DECIDED_AFTER_EXPIRY), "{reason}");

        // Proposed afresh, in its own words (the same words name the same,
        // spent case). Nothing is written over the late change; taken out of
        // the page, the change may be approved and applied again.
        let again = PatchProposal::new(
            Level::Content,
            "urn:ngm:class:golden",
            PAGE,
            "quality is understated, proposed again",
            DIFF,
            vec![],
            "process:vault/1.0",
            "visionGraph@abc1234",
        )
        .with_base(page_digest(Some(BEFORE)));
        let (request, fresh) = w.propose(&again);
        assert_ne!(fresh, case_id);
        w.decide(&human(), &request, "approve");
        let held = w.page();
        w.apply(&fresh).await;
        assert_eq!(w.page(), held);
        std::fs::write(w.vault.join(format!("{PAGE}.md")), BEFORE).unwrap();
        let outcome = w.apply(&fresh).await;
        assert_ne!(w.page(), BEFORE, "{outcome:?}");
        assert_eq!(w.status(&fresh).await, "elevated", "{outcome:?}");
    }

    /// Item 6d (B9): a case written and recorded but not receipted whose
    /// decision the forum then overturns is reported on every run as needing
    /// a person (exit 4 when the run's own case succeeded); and a page
    /// written by a run that stopped before recording it, whose decision is
    /// overturned before the next run, is reported as written and not in
    /// force (`WRITTEN_NOT_IN_FORCE`), not silently refused.
    #[tokio::test]
    async fn a_written_page_whose_decision_is_overturned_is_reported_for_a_person() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        let approval = w.decide(&human(), &request, "approve");
        let row = w
            .forum
            .lock()
            .unwrap()
            .receipts
            .remove(&approval.id.to_hex())
            .unwrap();
        assert_eq!(code(&w.apply(&case_id).await), "held:unreachable");
        assert_eq!(w.status(&case_id).await, "elevating");
        w.forum
            .lock()
            .unwrap()
            .receipts
            .insert(approval.id.to_hex(), row);
        w.supersede(&human(), &case_id, &approval, "reject");
        let r = w
            .run("vault-0000000000000000000000000000000000000000000000000000000000000000")
            .await;
        assert_eq!(r.needs_person.len(), 1, "{r:?}");
        assert_eq!(r.needs_person[0].case_id, case_id);
        assert!(
            r.needs_person[0].reason.contains("a person must look"),
            "{r:?}"
        );

        // Written by a run that stopped before recording it, then overturned.
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        let approval = w.decide(&human(), &request, "approve");
        let a = w.applier();
        a.request(&case_id).await.unwrap().unwrap();
        assert!(a
            .record_forum_decision(&case_id, &w.repo.get(&case_id).await.unwrap().unwrap())
            .await
            .unwrap()
            .is_none());
        assert!(w
            .repo
            .claim_application_as(&case_id, &ProcessMarker::fresh(1))
            .await
            .unwrap());
        let citation = Citation {
            case_id: case_id.clone(),
            proposal_event_id: request.id.to_hex(),
            proposal_signed_at: rfc3339(request.created_at.as_u64()),
            decision_event_id: approval.id.to_hex(),
            decision_signed_at: rfc3339(approval.created_at.as_u64()),
            decider: human().public_key().to_hex(),
            human: true,
        };
        let applied =
            apply_promotion(PAGE, Some(BEFORE), &proposal(), &citation, &w.corpus_roster).unwrap();
        assert!(w
            .repo
            .note_write_intent(&case_id, &WriteIntent::of(&applied, &citation))
            .await
            .unwrap());
        std::fs::write(w.vault.join(format!("{PAGE}.md")), &applied.text).unwrap();
        w.supersede(&human(), &case_id, &approval, "reject");
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "WRITTEN_NOT_IN_FORCE", "{o:?}");
        assert_eq!(w.page(), applied.text);
    }

    /// Crash points (2) and (3): a run claimed the case and died, before or
    /// after writing the page. The next run fails the dead claim as
    /// interrupted, retries, and writes the page once (or finds it written),
    /// then posts one `applied`.
    #[tokio::test]
    async fn a_run_that_died_after_the_claim_is_recovered_without_applying_twice() {
        for written_before_crash in [false, true] {
            let w = World::new().await;
            let (request, case_id) = w.propose(&proposal());
            let decision = w.decide(&human(), &request, "approve");
            let a = w.applier();
            let stored = w.repo.get(&case_id).await;
            assert!(stored.unwrap().is_none());
            // The dead run: request journaled, case opened, decision
            // recorded, claimed under another process.
            a.request(&case_id).await.unwrap().unwrap();
            assert!(a
                .record_forum_decision(&case_id, &w.repo.get(&case_id).await.unwrap().unwrap())
                .await
                .unwrap()
                .is_none());
            assert!(w
                .repo
                .claim_application_as(&case_id, &ProcessMarker::fresh(1))
                .await
                .unwrap());
            if written_before_crash {
                let v = w
                    .repo
                    .signed_approval_event(&case_id)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(v.0, decision.id.to_hex());
                let citation = Citation {
                    case_id: case_id.clone(),
                    proposal_event_id: request.id.to_hex(),
                    proposal_signed_at: rfc3339(request.created_at.as_u64()),
                    decision_event_id: decision.id.to_hex(),
                    decision_signed_at: rfc3339(decision.created_at.as_u64()),
                    decider: human().public_key().to_hex(),
                    human: true,
                };
                let applied =
                    apply_promotion(PAGE, Some(BEFORE), &proposal(), &citation, &w.corpus_roster)
                        .unwrap();
                // As the real run: its record of the page, then the write.
                assert!(w
                    .repo
                    .note_write_intent(&case_id, &WriteIntent::of(&applied, &citation))
                    .await
                    .unwrap());
                let text = applied.text;
                std::fs::write(w.vault.join(format!("{PAGE}.md")), &text).unwrap();
            }
            let o = w.apply(&case_id).await;
            assert!(matches!(o, VaultApplyOutcome::Applied { .. }), "{o:?}");
            let page = w.page();
            assert_eq!(page.matches(&decision.id.to_hex()).count(), 1, "{page}");
            assert_eq!(
                w.forum.lock().unwrap().applied_count(&decision.id.to_hex()),
                1
            );
            assert_eq!(w.status(&case_id).await, "elevated");
        }
    }

    /// Crash point (4): written and recorded, but the receipt was not
    /// accepted (the forum had no receipt row yet), or the forum accepted
    /// `consumer-received` and the run died before noting it. The next run
    /// posts only what is missing; one `applied`.
    #[tokio::test]
    async fn a_receipt_not_yet_accepted_is_posted_by_the_next_run_once() {
        let w = World::new().await;
        let (request, case_id) = w.propose(&proposal());
        let decision = w.decide(&human(), &request, "approve");
        let id = decision.id.to_hex();
        let row = w.forum.lock().unwrap().receipts.remove(&id).unwrap();
        let o = w.apply(&case_id).await;
        assert_eq!(code(&o), "held:unreachable", "{o:?}");
        assert_eq!(w.status(&case_id).await, "elevating");
        assert!(w.page().contains("quality: 0.55"));
        // The forum's receipt row appears; a dead run had posted
        // `consumer-received` without noting it.
        w.forum.lock().unwrap().receipts.insert(id.clone(), row);
        w.live
            .post_receipt_stage(&id, "consumer-received", "x")
            .await
            .unwrap();
        let o = w.apply(&case_id).await;
        assert!(matches!(o, VaultApplyOutcome::Applied { .. }), "{o:?}");
        assert_eq!(w.forum.lock().unwrap().applied_count(&id), 1);
        assert_eq!(
            w.forum
                .lock()
                .unwrap()
                .accepted
                .iter()
                .filter(|(_, s, _)| s == "consumer-received")
                .count(),
            1
        );
        assert_eq!(w.status(&case_id).await, "elevated");
    }
}
