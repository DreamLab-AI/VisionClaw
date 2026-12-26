---
id: ADR-2234
title: A vault case is applied by `vault apply`, which writes the page only after the decision is admitted and confirmed with the forum, and cites both signed events
date: 2026-12-21
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 4add2aef4c9961434e9402482869bdd2ac02be29
verified_paths: [crates/vault-core/src/apply.rs, crates/vault-core/src/proposal.rs, crates/vault-core/src/page.rs, crates/vault-core/src/patch.rs, crates/vault/src/verify.rs, crates/vault/tests/apply_cli.rs, crates/vault/src/propose.rs, src/services/vault_verify.rs, crates/vault/src/nostr.rs, crates/vault/src/main.rs, src/services/vault_apply.rs, src/services/vault_files.rs, crates/vault-core/src/header_edit.rs, crates/vault/src/history.rs, src/adapters/sqlite_enrichment_repository/approval_rule.rs, src/actors/case_application.rs, src/services/acsp/forum_confirmation.rs, src/adapters/sqlite_enrichment_repository/lifecycle.rs]
owner: jjohare
review_trigger: the owner accepts or rejects this record; a change to the forum's receipt endpoint (authority or stage ladder); a forum route that lists admins; grouped (multi-page) proposals becoming appliable; a demand that vault cases be applied by the server
repo: visionclaw
domain: IDENTITY-authority-chain
depends_on: [ADR-2116, ADR-2233, ADR-2016]
relates: [ADR-2006, ADR-2113]
evidence_class: source+test
acceptance_boundary: Source and library tests on branch fix/vault-apply-fitness-2026-12-21 at the verified commit (vault-core and vault crate tests; server library tests against a fake forum serving the decisions API and the receipt endpoint over real HTTP with NIP-98, and a fake relay over a real websocket). It does not establish a run against a live relay, forum, signer or corpus, a built `vault` binary with the `apply` feature in any image, or anything in production.
---

# ADR-2234 — A vault case is applied by `vault apply`, which writes the page only after the decision is admitted and confirmed with the forum, and cites both signed events

> **Current state, 2026-12-21.** **The case prefix is `vault-`, not `vc-vault-` as point 2 of the Decision says.** See "The case prefix" later in this record. A forum operator must assign `vault-` to the vault key.

> **Proposed 2026-12-21.** Written by an engineer as a recommendation, applying the owner's general instruction of 2026-12-21 ("keep pushing on, follow your own recommendations and re-engineer around the design toward best utility"). Accepting it is the owner's act; the owner did not choose this design in their own words and may reverse it. The implementation exists on the branch named in the header and runs nowhere.

## Context
- The estate's rule: a shared fact changes only when an applied change cites a human-signed decision bound to an agent-signed proposal (the "golden thread").
- ADR-2116 retired the HTTP proposal route in favour of `vault propose` (a forum kind-31402) and a human kind-31403, applied by agentbox's guarded `vault edit`. Agentbox is retired. Nothing applied a vault decision: `Transition::Approve` was constructed only in `promotion.rs` and its tests, and the forum's `applied` receipt stage had no caller.
- `vault propose` filed each case under the bare proposal digest, which no forum per-agent case prefix can cover, and put a 14-day NIP-40 `expiration` on every request.
- The ungoverned verb `apply` moved from `vault` to ontomark (ADR-OM-005, VC-29). What ontomark cannot do is the governed part: admit a signed decision, confirm it with the forum, and post the receipt.
- VisionClaw already has the parts a governed application needs: the request journal, the case lifecycle store and its single writer, the claim and re-admission the elevation actors use, and the confirmation with the forum at the point of use (ADR-2233).
- The forum lets only the agent that raised a case, or an admin, post its receipt stages (`plan_application_advance`, forum `fix/estate-audit-2026-12-20` at `d01eb549`). The agent that raises a vault case is the `vault propose` key, which the server does not hold.

## Decision

1. **What apply changes.** One shared fact: the page of a single-page `PatchProposal` in the corpus checkout. In order, by the pure function `vault_core::apply::apply_promotion`: the proposal's unified diff is applied exactly (no fuzz, no offset) to the page as it is now; then the promotion state machine (`promotion::apply_with`, under the corpus roster `ontology/attribution.yaml`) takes the transitions the decision authorises: a page still `draft` after the diff first takes `Transition::Propose` by the proposer (its stamp cites the request); a content or schema proposal takes `Transition::Approve` by the decider (`status: stable`); a demotion proposal takes `Transition::Demote` (`status: deprecated`). An amendment of a page a human already reviewed is approved from `machine-confirmed`: the change alters what the earlier stamps attested. One `verified` stamp records the decider, with `content_digest` (ontomark's whole-page binding, VisionFlow ADR-2024), `decision` (the 31403 id), `proposal` (the 31402 id) and `case`. What follows from the page and is not written by apply: its promotion state and `status`, its public projection, the published graph built from it, and ontomark's review assessment; they follow on the next build or ingest.
2. **The proposal.** The kind-31402 `vault propose` signs with its agent key. Its content is the `PatchProposal`; its `digest` commits to level, IRI, page, hypothesis, diff (and, for a creation, the kind). The case id is `vc-vault-<64-hex digest>`, inside VisionClaw's `vc-` prefix. `vault apply` recomputes the digest from the request's content and requires it to equal both the `digest` field and the case id's digest (`bind_request`), so the request is bound to the exact change written. The NIP-40 `expiration` tag is no longer put on requests: it let a relay delete the signed request an applied change cites, and the forum's own lapse for a request is the content's `stale_after` (ADR-2013), which stays. **Cases already proposed under a bare digest** are not applied (`LEGACY_CASE_ID`); `vault apply` says to re-propose, which files the same change as `vc-vault-<the same digest>`, a new case; the old case lapses on the forum at its `stale_after`.
3. **The decision.** A verified kind-31403 bound to that request, admitted through `admit_signed_decision` (VisionClaw's roster `VISIONCLAW_DECISION_APPROVERS` with its human and custodial labels; the request from the applier's own journal; the custodial guard under the profile's policy), recorded through the store's `record_signed_decision`, and confirmed immediately before the write by `case_application::confirm_at_point_of_use`, the function the elevation actors use. A custodial approval is admitted only where that guard admits it (development); it applies the diff and writes a stamp marked `signer: no human signer`, does not take `Approve`, and cannot amend a human-reviewed page or demote one.
4. **Where it runs: the command line only, through one implementation in the server library.** `vault apply <case>` (crate `vault`, cargo feature `apply`, off by default so the corpus tools stay free of the server) calls `visionclaw_server::services::vault_apply::apply_vault_case`. It runs where the proposing key and the corpus checkout are, because the forum accepts the receipt only from the key that raised the case. The server's actors do not drive `vc-vault-` cases. There is one implementation of each part: the page transformation in `vault-core`, the admission, store, claim and confirmation in the server library.
5. **State, with no new state.** The applier's own lifecycle store (`enrichment.sqlite3` in `--data-dir`), through the single writer module: `pending` (request journaled, case opened by the first run) → `approved` (the forum's first-order decision recorded) → `applying` (claim) → `elevating` (page written; the reference `vault:<page>#sha256=<bytes written>`) → `elevated` (the forum accepted the `applied` receipt). The causes are named for pull requests; for a vault case they mean "written" and "receipted", and the record says so. `vc-vault-` cases take the strict rules of elevation cases (only a signed, attributed decision moves them). A lock file in the data directory lets one run use it at a time.
6. **Order and idempotence.** Refuse early; claim; re-admit; compute the change against the current page; confirm with the forum; write atomically (a temporary file renamed over the page, after reading the page again and finding it unchanged); record `elevating`; post `consumer-received` then `applied` to the forum's receipt endpoint (NIP-98 under the proposing key), noting each accepted stage on the case; record `elevated`. Applying twice changes nothing and posts nothing twice: an `elevated` case is answered "already applied"; a page that already cites the decision is not written again; a stage noted on the case is not posted again, and a repeat the forum has already accepted is refused by its compare-and-swap as a regression, which is taken as accepted.
7. **Crash points.** Before the claim: nothing changed. Claimed and not written, or written and not recorded: the next run finds the case `applying` under a dead run, fails it as interrupted, retries it, and the page says whether it was written (it cites the decision or not), so it is written once. Written and recorded, receipt not accepted: the next run posts what is missing. A write that fails, or a page changed underneath (`STALE`): the case is `failed` with the reason, and a run again is a person's retry.
8. **Refusals** (each with a stable code): no request signed by this key (`NO_REQUEST`); a request that does not verify or bind (`INVALID_REQUEST`, `DIGEST_MISMATCH`, `CASE_MISMATCH`, `LEGACY_CASE_ID`, `GROUPED`, `BLOCKED`); no decision on the forum (`NO_DECISION`); a decision not admissible here (`NOT_ADMISSIBLE`: unsigned, off the roster, not bound, custodial in production); not an approval (`NOT_APPROVED`); not in force (`NOT_IN_FORCE`: superseded, conflicting siblings, reinstated, deeper than the bound); a decider the corpus roster does not call human where a promotion needs one (`NOT_HUMAN`), or a custodial decision that would amend a reviewed page or demote (`CUSTODIAL_OVER_REVIEW`, `CUSTODIAL_DEMOTION`); a page missing, existing, or changed (`NO_PAGE`, `PAGE_EXISTS`, `STALE`); the forum unreachable, misconfigured or not yet accepting the receipt (held, with the class of ADR-2233's note of 2026-12-21 after an independent review).

## Consequences
- The golden thread is closed for single-page vault cases: a page changes only when a run of `vault apply` writes it, and the page cites the human-signed decision and the agent-signed proposal it was bound to; the forum holds the `applied` receipt.
- Operators run `vault apply` with the proposing key, the forum's API (`FORUM_API_URL`), the relay, the roster (`VISIONCLAW_DECISION_APPROVERS`) and a data directory of its own. The binary must be built with `--features apply`, which links the server library (and so needs the server's build environment). The `vault` crate gains an optional dependency on `visionclaw-server`.
- The page written is in the operator's checkout; committing and pushing it is the operator's, as for every other `vault` write. The `applied` receipt therefore says "written in the corpus checkout", not "pushed".
- Grouped proposals stay unappliable (`GROUPED`), as `vault propose` already refused to sign them.
- The panel's `demote` action is recorded by VisionClaw as `reviewed` and applies nothing; a demotion is applied by approving a demotion-level proposal.
- A 409 regression from the receipt endpoint is taken as "already recorded". If another party recorded `not-applied` or `applied-manually` first, the forum keeps that, and VisionClaw cannot read which stage it holds (no route on the auth worker reads one receipt).
- The relay and the forum's decision rows are read as in ADR-2233 (point-of-use confirmation), and rely on the forum as that record says (open for the owner, register VC-H-0139).

## Verification
At the verified commit: `cargo test -p vault-core -p vault` (the pure transformation, the strict diff applier, the request binding, the case id, the propose tags) and the server library's `services::vault_apply` tests: the census's item-17 cases (a 31403 is verified and admitted and only then a page changes; the responder's authority is checked against the roster and, for promotion, the corpus roster; the `applied` stage is accepted by the receipt endpoint's own rules, authority and compare-and-swap), every refusal above, idempotence, each crash point, and an end-to-end test that proposes, decides with a test human key, applies, inspects the page for the changed fact and the stamp citing both event ids, and counts exactly one accepted `applied` on the fake forum. `cargo check -p vault --features apply` builds the command line.

## Note — 2026-12-21: after an independent review — what is fixed, the case prefix, what `vault verify` establishes, and what remains

**Who decided.** The independent review found `vault apply` mergeable as inert, off-by-default code on one condition (the case prefix) and not fit for use on a real vault until its findings B1 to B6 and B8 were fixed. This note records the engineering that meets those conditions. Where the review left a choice open (the prefix's spelling, the verifier's shape, the class of an empty forum answer), the choice is a recommendation, applied under the owner's general instruction of 2026-12-21 ("follow your own recommendations and re-engineer around the design toward best utility"); the owner did not choose it in their own words and may reverse it. The record stays `proposed`. Statements of the decision above that this note replaces are named here; the original text is kept as written.

### What is fixed (commits on `fix/golden-thread-2026-12-20` after `23a0e07b2`)

1. **Only a human's decision is applied, whatever the build (B1).** The custodial policy no longer comes from the command line's build and environment (an ordinary `cargo run` read as development, where a custodial approval was applied). `vault apply` refuses any decision whose signer in force is not a human roster key (`NO_HUMAN_SIGNER`; a custodial first-order decision is not admitted at all). `--allow-no-human-signer`, a flag that no environment variable can set, admits a custodial approval on a development vault: it is refused when a production profile is declared (`NO_HUMAN_SIGNER_REFUSED`, by `production_determination`), prints a prominent warning, and the page's stamp and the case's `elevating` record say "no human signer". This replaces decision 3's "admitted only where that guard admits it (development)". Every rule about reviews is decided on the page as stored, before the diff: a decision that is not a human's may not amend a reviewed page (`CUSTODIAL_OVER_REVIEW`), change `status`, or remove, alter or add a `verified` stamp (`REVIEW_STAMP_CHANGED`).
2. **The case prefix is `vault-` (B2).** See below. This replaces decision 2's `vc-vault-<digest>` and its claim that it "fits VisionClaw's `vc-` prefix, so a forum per-agent prefix can cover it", which was wrong.
3. **The proposal commits to the page it was made against (B3).** One digest function, `vault_core::apply::page_digest` (`sha256:<hex>` over the page's bytes exactly, or `absent`), is used by `vault propose`, `vault apply` and `vault verify`. The proposal's new `base` field holds the digest of the whole prior page and is folded into the proposal digest, so the case id commits to it. `vault apply` refuses `STALE` when the stored page's digest differs in any byte, and `NO_BASE` for a request without one. The decision stamp also carries `base` and `page_digest`, the digest of the whole page written (taken with the stamp's own value as a fixed placeholder, `attested_page_digest`), beside ontomark's `content_digest`.
4. **"Already applied" is judged, never assumed from a stamp (B4a).** Before writing, `vault apply` records on the case the whole-page digest it is about to write (`note_write_intent`). A page that already cites the decision counts as applied only when its stamp for the case is well-formed, attests the page as it is, cites this request and its base, and this applier's record holds that digest; otherwise `STAMP_MISMATCH`, the case fails with the reason, and nothing is posted. This replaces decisions 6 and 7's "a page that already cites the decision is not written again" and "the page says whether it was written".
5. **The verifier the rule needs (B4b): `vault verify`.** Below.
6. **The page id is resolved strictly (B5).** The id must pass the vault's own page-path rules (`vault_core::page::page_rel_path`, the rules of `walk_vault_root`: relative, no empty, `.`, `..` or hidden component, no furniture directory, ids compared byte for byte as the vault compares them, without Unicode normalisation); a creation must be one flat name; the diff must name exactly that page (`a/<page>` → `b/<page>`, `/dev/null` for a creation) (`BAD_PAGE`). Before anything is read or written the path is resolved under the vault's resolved root, with no symbolic link in any component and every component named on disk exactly as in the id. The write creates no directories.
7. **Lower findings (B6 to B10).** A pending case follows a re-posted request for the same change that the forum's decision cites, and is opened bound to its request in one write (B6). A receipt is success only when the forum's `200` names the receipt and the stage; a `409` "would regress or repeat" says neither which stage the forum holds nor who recorded it, so `applied` refused that way is held as "receipt state unknown; the page is written; re-run to retry the receipt" (exit 3), never "the forum holds the applied receipt" (B7). This replaces the Consequences line "A 409 regression … is taken as 'already recorded'". The route that would close it, for the forum's engineer: `GET /api/governance/receipts/{event_id}` returning `{stage, applied_by, case_id}` to the case's owner or an admin. The command line logs to stderr and prints "confirmed by API only" (B8). Temporary files have a fixed hidden name and each run removes any left in the vault; each run re-confirms every case written but not receipted and reports one whose decision is no longer in force as needing a person (exit 4), and a page written by a run that stopped, whose decision was overturned before the next run, is refused `WRITTEN_NOT_IN_FORCE`, saying so (B9, B10).
8. **Tests through the binary (Q9).** `crates/vault/tests/apply_cli.rs` runs the built `vault` (`propose`, `apply`, `verify`) against a fake forum and relay whose receipt endpoint copies the forum's order, status codes and messages (authority, registered agent, case owner, ladder, compare-and-swap). The library's fake forum gained the registered-agent rule and the lost compare-and-swap.

### The case prefix

Vault cases are `vault-<64-hex digest>` (`vault_core::apply::VAULT_CASE_PREFIX`). The forum (branch `fix/estate-audit-2026-12-20`, read at `d4702f65`) gives each registered agent key one prefix and refuses overlapping prefixes (`nostr_bbs_core::governance::case_prefix_refusal`); its runbook gives `vc-` to VisionClaw's panel key, and `vault propose` signs with a different key. `vault-` overlaps neither `vc-` (in either direction) nor the kanban namespace `kanban-approval:`, and no id form in the forum's contract begins with it. Cases filed as `vc-vault-<digest>` or as a bare digest are refused `LEGACY_CASE_ID` with a message naming the new form; both were local test artefacts at most, as nothing of this branch was pushed. Because the digest now includes `base`, a re-proposal files a new digest, not the old one.

**The forum operator must assign the prefix `vault-` to the vault key and `vc-` to the panel key before the forum's `GOVERNANCE_CASE_NAMESPACE` is ever switched to `enforce`.** Under `warn` (the default) the requests are admitted and listed as outside their namespace.

### What `vault verify` establishes, and what it does not

`vault verify [<page>…]` checks every page stamped as reviewed (it carries a stamp citing a decision, or the corpus roster reads it as human-reviewed), or the pages named. Each is:

- **VERIFIED**: its latest decision stamp is well-formed; the page is, byte for byte, the page the stamp attests; the decider is a human principal of the corpus roster and the stamp is not "no human signer"; and the signed events were fetched and verified: the cited proposal exists, verifies, is a kind-31402 for the case that binds to its digest and commits to the stamp's base and this page; the case's decision chain verifies link by link and is admitted under VisionClaw's roster with custodial sign-off refused (the same `read_forum_view`, `verify_forum_view` and `admit_signed_decision` that `vault apply` uses); the outcome in force is an approval with every link approval-class, its event is the stamp's decision, and its signer is a human roster key and the stamp's decider.
- **UNVERIFIABLE OFFLINE**: the stamp is consistent with the page and the roster, but no events were checked. **This is still only a claim**: anyone who can write to the corpus can write a consistent stamp, and only fetching and verifying the decision turns it into evidence.
- **INVALID**, with the reason (including a review stamp that cites no decision, a page changed after its stamp, and every failed event check).

It exits non-zero on any INVALID and names private pages only with `--show-private` (otherwise `private:<hash of the id>`). The offline checks are in the default build; the event checks (`--forum-api` with `--relay`, or `--events <dir>`) need the `apply` build, because the decision chain's verification and "in force" are the server library's. It does **not** establish: anything about the forum beyond what it serves (a forum that withholds a later rejection, from its API and its relay alike, is not detected, as in ADR-2233); from a directory of events, "in force" only among the events supplied (a later supersession not in the directory is not seen, and the output says so); that the human understood what was signed; that the checkout is the shared corpus; or anything about pages with no review stamp.

### Building and running the `apply` feature

`cargo build -p vault --features apply` links the whole server library. The server depends unconditionally on `visionclaw-gpu`, `cust` and `cudarc`, so the build needs the server's build environment: the CUDA toolkit's headers and libraries (`CUDA_PATH`; the stub `libcuda` suffices to link), `nvcc` or the prebuilt PTX, OpenSSL and libclang. A cargo feature that leaves the GPU parts out is not small (none of those dependencies is optional anywhere in the server), so none is offered. At run time no CUDA library is needed: the debug binary's dynamic dependencies (`readelf -d`, 2026-12-21) are `libstdc++`, `libssl`, `libcrypto`, `libgcc_s`, `libm`, `libc` and the loader; there is no `libcuda` or `libcudart` entry. The default build of `vault` is unaffected.

### Additions in this round

Commands and flags: `vault verify [<page>…] [--forum-api] [--relay] [--events <dir>] [--secret] [--show-private]`; `vault apply --allow-no-human-signer`. Refusal codes: `NO_HUMAN_SIGNER`, `NO_HUMAN_SIGNER_REFUSED`, `REVIEW_STAMP_CHANGED`, `NO_BASE`, `BAD_PAGE`, `STAMP_MISMATCH`, `WRITTEN_NOT_IN_FORCE`; held class `receipt-unknown`; exit code 4. In `vault-core`: the proposal field `base`, `PatchProposal::{with_base, recompute_digest, compute_digest_full}`, `apply::{page_digest, attested_page_digest, is_sha256_digest, PAGE_ABSENT, PAGE_DIGEST_PLACEHOLDER, LEGACY_VAULT_CASE_PREFIX, decision_stamps, DecisionStamp}`, `Applied` becomes a struct, `page::{page_rel_path, is_valid_page_filename}` (moved from `vault::propose`, re-exported there); stamp fields `base` and `page_digest`. In `vault`: module `verify`. In the server: module `services::vault_verify` (`VaultVerifier`, `EventSource`, a directory reader of signed events); in `vault_apply`, `no_human_signer_policy`, `NO_HUMAN_SIGNER_WARNING`, `VaultApplyReport`, `NeedsPerson`, `WRITE_INTENT_KEY`, `TEMPORARY_SUFFIX`, `resolve_page_path`; `VaultApplyConfig::allow_no_human_signer`; store writers `note_write_intent` and `rebind_pending_request` (case-body keys `vault_written_page_digest`, `rebound_from_requests`); `LiveForum::event_by_id`; `ReceiptAnswer`. Dependency: `env_logger` 0.11.8 (already in the lock) for the `apply` build of `vault`. No table, column, migration, route, state or transition.

### Behaviour changes

`vault propose` files `vault-<digest>` and adds `base` to every single-page proposal (so digests and case ids change); `vault apply` refuses custodial decisions by default, refuses requests without a base or naming a page outside the vault, posts nothing for a page it did not write, reports a receipt it cannot confirm as unknown (exit 3) where it used to claim success, logs to stderr, removes its own stale temporary files, and reports written cases whose decision was overturned.

### Not fit for use on a real vault until

Every finding of the independent review that blocked use (B1 to B6, B8) has a fix and a test in this pass, and the lower ones (B7, B9, B10's temporary file) too. What remains:

- **An independent review of this pass** before first use on a real vault: none has read it.
- **The forum operator's step**: assign `vault-` to the vault key and `vc-` to the panel key (above), and register the vault key as an agent (the receipt endpoint refuses any other key).
- **The receipt route**: until the forum serves one receipt's stage, a lost `applied` acknowledgement reads as "receipt state unknown" for ever from this tool; a person checks the forum.
- **Nothing has been run live**: no run against a live relay, forum, signer or corpus; the fakes copy the forum's code at `d4702f65`, an unmerged branch another engineer is changing.
- Not changed by this pass, and open: how the command takes and holds its key, which relay addresses it accepts, the state of older decided cases on the forum, whether `stale_after` is checked at apply, the store's cause names saying "pull request", and two processes on one store.

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `crates/vault-core/src/page.rs` adds `is_publishable_path` and makes `Page::is_public` stricter (below, ADR-2221). `vault apply` is unchanged. **The decision holds.**

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `crates/vault/src/main.rs` gains the read-only `gaps` subcommand. `apply`, `verify` and the pages they read or write are untouched. What this record states still holds; it stays proposed. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `6cca64519`: `apply_promotion`, `vault verify` and the server's applier call `promotion::apply` and `PromotionState::of`, the roster-taking functions under their plain names (they were `apply_with` and `of_with`); the roster-less versions are deleted. `page.rs` takes the vocabulary where it took its version, and its review counts follow the roster (`1b98e6c6b`). The order (decision admitted, confirmed with the forum, then the page written) and every refusal are unchanged; `apply_cli` passes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `9f92ab6b5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `crates/vault-core/src/apply.rs`: human reviewers are found through the roster, under its new function names; no step of the apply order changed.
- `crates/vault-core/src/page.rs`: the whole path rule for publication (`is_publishable_path`), and review counts that follow the roster.
- `crates/vault/src/main.rs`: the read-only `vault gaps` command, and the visibility rules take the vocabulary itself. `certify`, `propose` and `apply` are unchanged.
- `crates/vault/src/propose.rs`: test fixtures declare vocabulary 3.
- `crates/vault/src/verify.rs`: the reader takes the roster under its new, plain function names.
- `crates/vault/tests/apply_cli.rs`: fixtures declare vocabulary 3.
- `src/services/vault_apply.rs`: fixtures and roster calls follow vocabulary 3.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Note — 2026-12-22: after an independent review — what is signed is what is written, which verb applies what, and what VERIFIED means

**Who decided.** The independent review found the range mergeable and `vault apply` not fit for first use on a real vault. This note records the engineering that answers its findings 1 to 12. Where a finding left a choice, the choice is an engineer's, under the owner's general instruction of 2026-12-21; the owner did not choose it in their own words and may reverse it. The record stays `proposed`. Statements above that this note replaces are named here; the original text is kept as written.

### Correction to Consequences: how a demotion is decided

The Consequences bullet that reads "The panel's `demote` action is recorded by VisionClaw as `reviewed` and applies nothing; a demotion is applied by approving a demotion-level proposal" **is wrong for vault cases and is replaced by this.** It conflicted with the forum contract (`nostr_bbs_core::governance::DecisionOutcome`), where `promote` means "raise the named subject to `status: stable`" and `demote` means "lower the named subject to `status: deprecated`": a signed `promote` deprecated a page, and a signed `demote` was refused. For a `vault-` case the approval is decided from the proposal's level and the signed verb together (`ApprovalRule`):

| Proposal level | `approve` | `promote` | `demote` | `reject`, `amend`, `delegate`, `precedent` |
|---|---|---|---|---|
| `content`, `schema` | applied, `stable` | applied, `stable` | refused `NOT_APPROVED` | refused `NOT_APPROVED` |
| `demotion` | applied, `deprecated` | refused `NOT_APPROVED` | applied, `deprecated` | refused `NOT_APPROVED` |

`status_for_outcome` is unchanged, so `demote` still approves nothing on any other case. A vault case whose stored level cannot be read is approved by nothing. The rule holds along a whole supersession chain.

### What changed

1. **What the human signs is what is written (findings 1 and 4).** `vault propose` diffs the page's own bytes. `vault apply` writes the text that diff gives and edits two things in it as text, the `status` value and the end of the `verified` list (`vault_core::header_edit`, over ontomark's source spans); it renders nothing, and it proves before returning that every other header entry and the body are the same bytes. A header that cannot be edited so is refused `HEADER_NOT_EDITABLE`, and `vault propose` puts that blocker on the proposal so no signature is spent on it.
2. **`VERIFIED` covers the content (finding 3).** The stamp's digests use no key, so whoever can edit a page can recompute them. `vault verify` now makes the signed change again, from the prior page the proposal's `base` names (found in the checkout's git history), and requires the same bytes: a difference is `INVALID`. When the history does not hold that page the verdict is **`CONTENT UNPROVEN`** (exit 3). This replaces the definition of VERIFIED above. No keyed digest was added: the signature is already the human's, and a key held by this tool would only attest that this tool ran.
3. **Two runs cannot write one vault (finding 5).** A run locks the vault's directory itself (`flock`) as well as its data directory; temporary files have unique names; an existing page is exchanged with its replacement in one step (`renameat2`) and what came out is compared, so another writer's save is seen and put back, and a write reports success only for its own text. This replaces "Temporary files have a fixed hidden name". A page keeps its permissions.
4. **A later change does not strand an earlier receipt (finding 6).** The case records the raw digest of the page written (`vault_write_intent`, replacing `vault_written_page_digest`). A receipt is still posted when the next decision stamp commits to exactly that page as its `base`.
5. **An overturned decision is not receipted and is not forgotten (finding 7).** Before posting for a case already written, the forum is asked again; a decision no longer in force is `WRITTEN_NOT_IN_FORCE`, nothing is posted, and every run reports it until the change is out of the page, when the case closes (`TAKEN_OUT`). An applied case asked for again is checked too (exit 4).
6. **No private name without `--show-private` (finding 8).** For a private page a reason is its kind only; a page that cannot be read is one `INVALID` row and does not stop the run.
7. **The signed subject is checked (finding 10).** On a `vault-` case `promote` and `demote` must carry the proposal's `iri`, and any other verb that names one must name that one (`decision_subject_mismatch`). Other cases are not checked; whether they should be is open.
8. **A custodial decision never amends a page with a human's stamp (finding 11)**, whatever the page's status or the stamp's date, and may not add `status`, `verified` or `<<` in any letter case.
9. **An honest page stays valid (finding 12)** when a later human approval supersedes the one it was applied under. `vault verify` counts the pages that say `status: stable` with no review stamp.

ADR-2233's note of the same date records finding 9 (`not-held`).

### What remains

- **The replay is the present code's.** A later change to how `apply_promotion` writes a stamp, or to the corpus roster, can make an honest older page `INVALID`; such a change must keep replaying the old form.
- `VERIFIED` is about the latest signed change; what the page held before is what its `base` was, whoever wrote that. A page put back to an earlier applied text is `VERIFIED` as of that change.
- A stamp taken away is only counted, not attributed to anyone.
- A lost `applied` answer still reads "receipt state unknown" until the forum serves one receipt's stage.
- On a file system without `renameat2` exchange, an editor's save in the instant between the last comparison and the rename is replaced.
- The forum operator's step, and that nothing has been run live, are as stated above.

Verified at `3c649bac5`: `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `crates/vault-core/src/apply.rs`: the signed change is written byte for byte. After the merge it calls the roster and promotion functions by their new names, and a retired `human:` stamp, which no longer parses, still counts as a possible human review.
- `crates/vault-core/src/header_edit.rs`: new: header lines are edited in place.
- `crates/vault-core/src/patch.rs`: the exact application of a signed diff.
- `crates/vault/src/history.rs`: new: the page a signed change was made against is found in the vault's git history.
- `crates/vault/src/main.rs`: `vault verify` loads its own pages and reports `CONTENT UNPROVEN`; after the merge it takes the publication rule from the vocabulary itself. `vault gaps` stands beside it.
- `crates/vault/src/propose.rs`: a proposal is diffed against the page's own bytes, and one that `vault apply` could not write exactly is blocked before anyone signs it.
- `crates/vault/src/verify.rs`: the page is compared with the signed change, under the new roster names.
- `crates/vault/tests/apply_cli.rs`: both branches' tests, on vocabulary 3 fixtures.
- `src/actors/case_application.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/adapters/sqlite_enrichment_repository/approval_rule.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/adapters/sqlite_enrichment_repository/lifecycle.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/services/acsp/forum_confirmation.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/services/vault_apply.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/services/vault_files.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/services/vault_verify.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Note — 2026-12-22 (second): after the second read of the same review — hand edits, overturned changes, exit codes

**Who decided.** The second read (findings S1 to S7). Where a finding left a choice, the choice is an engineer's, under the owner's general instruction of 2026-12-21; the owner may reverse it. The record stays `proposed`.

1. **A hand edit does not pass under the next signed change (S1).** A page that fails its own latest decision stamp is refused `EDITED_AFTER_REVIEW`, by `vault propose` before anybody signs and by `vault apply` at the write. `vault verify` replays the same rule, so a page already changed over such an edit reads `INVALID`.
2. **An overturned change is not built on (S2).** Before writing, every other case this data directory wrote to the same page is asked of the forum again when the page to be written would keep its lines: overturned is `OVERTURNED_BENEATH`, unknown is held. A change counts as still in the page while any line it added is there (before: every line), and a stamp taken away does not end the reports.
3. **A page put back to an earlier applied version is `SUPERSEDED` (S3)**, not `VERIFIED`, when git history holds a later stamp made to exactly that page whose decision stands. This replaces the statement under "What remains" above. A later version never committed, or cut off by a shallow clone, is not seen.
4. **Each exit code means one thing (S4).** The table is in `crates/vault/README.md`. This replaces the exit codes above: `vault verify` no longer uses 1 for `INVALID` (10) or 3 for `CONTENT UNPROVEN` (12, or 13 in a shallow clone), and gives 0 only when every page checked is `VERIFIED` and at least one was. 3 is, in both commands, "the forum could not be asked; run it again later". "Receipt state unknown" is 4, since running again does not change it.
5. **A forum API behind its relay is `not-yet-consistent` (S5)**; see ADR-2233's note.
6. **A tab after a key's colon is read, and kept (S6).** A space after the opening `---` is still refused, with a message that says so: neither the vault's loader nor ontomark takes such a page to have a header, so a stamp written into it would be read by nobody.
7. **The signed subject is read one way (S7).** For a vault case the verb and `iri` are read as the contract types them and compared byte for byte: a duplicate key, an `iri` that is not a string, or white space around either is refused (`decision_content_ambiguous`, `decision_subject_mismatch`).
8. **The lock is on the directory that holds the vault (S7)**, so replacing `knowledge/` does not let a second run in. **An editor's save caught in a killed run is kept (S7)**: the temporary file's name says which two texts it may hold, and anything else in it is kept under `.kept` and reported (exit 4). **A `did:nostr` stamp whose key the roster does not list is taken as possibly a person's (S7)**, so a custodial decision does not amend that page.

**Tests.** A debug build stops at the step `VAULT_APPLY_FAULT` names, so the runs killed between two steps are killed there every time and not by timing. A release build does not read the variable.

### What remains

- A change receipted and then overturned is reported when its own case, or another case on the same page, is run; nothing polls for it.
- `OVERTURNED_BENEATH` knows only the cases in the data directory it is given.
- The other items under "What remains" above, except the one replaced here.

## Re-verification — 2026-12-22 (`527657593`)

Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): the changes are those of the second note of 2026-12-22 above. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features, doc tests included: 694 passed, 0 failed), `cargo test -p vault --features apply` (all passed, 32 of 32 against the built binary) and the server library tests (the failures are the 35 device tests in `utils::unified_gpu_compute` and `actors::gpu`).

## Re-verification — 2026-12-22 (`0d568ff0b`)

The vault follow-ups are merged. Governed changes in `94ec690d8..0d568ff0b`:

- `crates/vault-core/src/apply.rs`: that change, on the vocabulary 3 actor types: a key the roster does not list may be a person's, a process or agent never is, and a retired `human:` stamp, which does not parse, still may be.
- `crates/vault-core/src/header_edit.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `crates/vault-core/src/patch.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `crates/vault/src/history.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `crates/vault/src/main.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `crates/vault/src/propose.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `crates/vault/src/verify.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `crates/vault/tests/apply_cli.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `src/actors/case_application.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `src/services/acsp/forum_confirmation.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `src/services/vault_apply.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `src/services/vault_files.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `src/services/vault_verify.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `a6ef16f33` the workspace's tests gave 4481 passed and 35 failed, the library tests that fail by the same name at `57e2960d6` (no GPU here). `vault` passes with `apply` (450) and with no default features (416), and `vault` with `vault-core` by default (698).

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `0d568ff0b..fc5075037`:

- `crates/vault-core/src/apply.rs`: formatting only; comments only.
- `crates/vault-core/src/page.rs`: formatting only; comments only.
- `crates/vault-core/src/proposal.rs`: comments only.
- `crates/vault/src/main.rs`: formatting only; comments only.
- `crates/vault/src/propose.rs`: formatting only; comments only.
- `crates/vault/src/verify.rs`: formatting only; comments only.
- `crates/vault/tests/apply_cli.rs`: formatting only; comments only.
- `src/actors/case_application.rs`: formatting only; comments only.
- `src/adapters/sqlite_enrichment_repository/lifecycle.rs`: comments, and example names in one test, only; formatting only; comments only.
- `src/services/acsp/forum_confirmation.rs`: comments, and example names in one test, only; formatting only; comments only.
- `src/services/vault_apply.rs`: formatting only; comments only.
- `src/services/vault_files.rs`: comments only.
- `src/services/vault_verify.rs`: formatting only; comments only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verified 2026-12-24 (`bafa13cc0`, unreadable settings are named by their place)

The .env reader, two argument checks and the help of the vault commands changed; no setting has another meaning.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`crates/vault-core/src/apply.rs` gains `check_latest_stamp`, moved out of `vault verify` with its messages unchanged, and `approval_state`, which names its outcome for the corpus sync. Applying a page, and what `vault verify` prints, do not change.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

`crates/vault-core/src/apply.rs` and `crates/vault/src/verify.rs`: only names and wording change, from "changed since" to "does not match", because the check cannot know why. What passes and what is refused is the same.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

The offline stamp check moved from `vault verify` to `vault_core::apply::check_latest_stamp`, in the same order, so that the sync can use it. `vault apply` writes as before. The message for a stamp that does not match no longer says that the page was edited, which the check cannot know.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 24 clauses hold, 1 differ, 1 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

9 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- The reference is written as `vault:<page>#sha256:<digest>` with the attested digest, not `#sha256=<bytes written>`. (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- Forum operator assigns `vault-` to the vault key and `vc-` to the panel key; the forum accepts receipts only from the case's key or an admin

**Holds**

- Decision 1: exact diff, then the promotion state machine under the corpus roster (Propose if draft, Approve -> stable, Demote -> deprecated; human-reviewed page re-approved from machine-confirmed); … (`crates/vault-core/src/apply.rs:540`, `src/services/vault_apply.rs:359`)
- Decision 2: proposal digest commits to level, IRI, page, hypothesis, diff (and kind); request bound to digest field and case id; no NIP-40 expiration tag; old id forms refused LEGACY_CASE_ID (`crates/vault-core/src/proposal.rs:406-419`, `apply.rs:375`)
- Decision 3: decision admitted by admit_signed_decision, recorded by record_signed_decision, confirmed immediately before the write by confirm_at_point_of_use (`src/services/vault_apply.rs:1244-1303`, `src/actors/case_application.rs:833`)
- Note 1 item 1: only a human's decision is applied; --allow-no-human-signer is a flag only, refused under a production profile, warned about loudly; custodial may not amend a reviewed page, change … (`vault_apply.rs:158-177`, `crates/vault/src/main.rs:298-303`)
- Decision 4: command line only, cargo feature `apply` off by default, one implementation in the server library; server actors do not drive vault cases (`crates/vault/Cargo.toml`, `main.rs:475-490`)
- Decision 5: existing lifecycle states pending/approved/applying/elevating/elevated in the applier's own store, strict signed-decision rules, one run per data directory (`vault_apply.rs:317-335`, `enrichment.sqlite3`)
- Decision 6: order refuse, claim, re-admit, compute, confirm, atomic write, record, post consumer-received then applied; noted stages not re-posted; elevated answered `already applied` (`vault_apply.rs:664-1042`)
- Decision 7: crash points recovered by running again; STALE or a failed write leaves the case failed with its reason (`vault_apply.rs:711-722`, `crates/vault/tests/apply_cli.rs:1898`)
- Decision 8 and later codes: each refusal has a stable code (`apply.rs`, `vault_apply.rs`)
- Note 1 item 3: proposal carries `base`, the whole prior page's digest, inside the case id; any differing byte is STALE, none is NO_BASE; stamp carries base and page_digest (`crates/vault/src/propose.rs:646-653`, `apply.rs:306`)
- Note 1 item 4: `already applied` is judged from the recorded write intent and a consistent stamp, else STAMP_MISMATCH and nothing is posted (`vault_apply.rs:987-997`)
- Note 1 item 6: page id resolved strictly; no symlinks, exact spelling, diff names exactly that page, creation is a flat name (`crates/vault-core/src/page.rs:581`, `vault_apply.rs`)
- Note 1 item 7: a receipt succeeds only on a 200 naming event and stage; `would regress or repeat` for applied is held as receipt state unknown; a re-posted request is followed (`src/services/acsp/forum_confirmation.rs:1492-1505`, `vault_apply.rs:1527-1538`)
- Note 2 table: approval depends on proposal level and signed verb; unreadable level approves nothing (`src/adapters/sqlite_enrichment_repository/approval_rule.rs:28-58`, `sqlite_enrichment_repository.rs:399-406`)
- Note 2 item 1: only the status value and the end of verified are edited as text and proved; otherwise HEADER_NOT_EDITABLE, also a blocker at propose (`crates/vault-core/src/header_edit.rs`, `apply.rs:719`)
- Note 2 item 2: verify replays the signed change from the git-history base; different bytes INVALID, base not found CONTENT UNPROVEN (`crates/vault/src/verify.rs:287-370`, `crates/vault/src/history.rs`)
- Note 2 item 3 with note 3 item 8: vault lock on the parent directory, unique temporary names, renameat2 exchange with comparison, permissions kept, an editor's save kept as .kept (`src/services/vault_files.rs`, `vault_apply.rs:246-251`)
- Note 2 items 4 and 5: a later change made to exactly the written page does not strand the receipt; an overturned decision is not receipted and is reported until taken out (`vault_apply.rs`)
- Note 2 item 7 and note 3 item 7: signed subject checked, read one way, byte for byte (`src/handlers/enrichment_proposals_handler.rs:1017-1077`)
- Note 2 item 8 and note 3 item 8: custodial never amends a possibly-human-stamped page, unlisted did:nostr included; no status/verified/<< in any letter case (`crates/vault-core/src/apply.rs:1075`)
- Note 2 items 6 and 9: private pages not named without --show-private; an honest page stays valid after a later approval; unstamped stable pages counted (`verify.rs`, `src/services/vault_verify.rs`)
- Note 3 items 1 and 2: EDITED_AFTER_REVIEW at propose and apply; OVERTURNED_BENEATH, unknown is held (`apply.rs:451`, `propose.rs:573-583`)
- Note 3 items 3 and 4: SUPERSEDED verdict; each exit code has one meaning (0,1,2,3,4,10-16) (`verify.rs:355`, `vault_apply.rs:259-266`)
- Note 3 item 5: a forum API behind its relay is not-yet-consistent (`forum_confirmation.rs:172-175`, `vault_verify.rs`)

Change of 2026-12-26 (`b4ebfd738`): `page.rs` has a new method, `Page::credentials`. The strict reading of a page's id (`page_rel_path`, note 1 item 6) did not change.

Later on 2026-12-26: The method now reads the header value by value (`3efa06635`). `page_rel_path` was read again: unchanged.

## Small repairs, 2026-12-26 at `6de248a30`

`crates/vault-core/src/apply.rs` and `src/services/vault_apply.rs` gained tests only: a step outside the promotion rules, a header that cannot be edited in place, a request that is gone or altered, a case that ran out, and a page that cannot be read or written are each refused, and the page stays as it was. The clauses hold.

## Note — 2026-12-22 (third): after the third read of the same review — the whole check before writing, and what it cannot prove

**Who decided.** The third read in `r25-review-2026-12-21.md` (findings T1 to T5). Where a finding left a choice, the choice is the coordinator's or the engineer's, under the owner's general instruction of 2026-12-21; the owner may reverse it. The record stays `proposed`.

1. **`vault apply` makes the whole of `vault verify`'s check before it writes (T1).** The digests in a stamp use no key, so matching them (S1 above) shows only that nobody was careless. The check now lives in `vault-core` (`verify`, `history`) and both commands use it. A page that is neither `VERIFIED` nor never reviewed is refused `PAGE_NOT_VERIFIED`. The page as last applied must therefore be committed before the next change to it.
2. **The check goes back through every signed change, not only the latest (T1).** Each earlier version a change was made to is checked in the same way, back to the page before its first signed change, its creation, or a change whose diff showed the whole page. This replaces "`VERIFIED` is about the latest signed change" under "What remains" above. A page changed over a hidden edit before this rule reads `INVALID`.
3. **A page counts as never reviewed only when no record of a review is found (T1, T3).** Git history over every ref, and the applier's own record of the stamps it wrote, are read for decision stamps that are not on the page. One whose decision stands makes the page `SUPERSEDED`, whether the stamp was removed, its key renamed, or the page put back to an earlier version or to its draft. This replaces "a stamp taken away is only counted" above. A change on one branch is thus also missing from the page on another.
4. **A page that cannot be verified is changed by showing all of it.** `vault propose --whole-page` puts every line in the signed diff. Its signer has then seen what the stamp covers, so the check of what lies beneath is not needed, and the line of changes starts again there. Without it, a page whose history or events are lost could never be changed.
5. **A case killed while writing counts (T2).** `OVERTURNED_BENEATH` and the reports for a person consider every case that noted what it was about to write, whatever state it reached.
6. **What is missing is told from what is wrong (T4, T5).** `vault verify` adds 17 (`SIGNER UNKNOWN`: a signer who left a roster, or no roster), 18 (`EVENTS MISSING`) and 19 (`NOT REVIEWED`: a page named that nobody reviewed). `vault apply` adds 5: the page is written and only the receipt is outstanding; 3 now always means nothing was written. `status` is read in any letter case. A page that does not parse is `MALFORMED`.
7. **No diff writes a review (T5).** A signed diff may not add or alter a stamp that cites a decision or may be a person's, nor take away one that cites a decision (`REVIEW_STAMP_CHANGED`), whoever approves it. A process's attestation, and removing an old stamp that cites no decision, stay allowed.

### The trust boundary

An attacker who can write files and commit can forge everything in the checkout, but not the signed events, nor the approvers in the operator's environment. `VERIFIED` rests on those two. The tool does not prove that a page was never reviewed (history can be rewritten, or the review never committed), who wrote what an unreviewed page held before its first signed change, or that a made-up stamp will not hold a page up until a person looks. The full statement is in `crates/vault/README.md`.

### What remains

- The replay is still the present code's: a later change to how `apply_promotion` writes a page can make an honest older page `INVALID`, now for every link of its line.
- The other items under "What remains" above, except those replaced here.

(This note was written on 22 December on a branch that was not merged then. It joined the main line on 26 December with the note below, which replaces its point 4.)

## Note — 2026-12-26: after the fourth read — the signer is told, and history that cannot be read is no evidence

The fourth read of the same review found three faults in the branch of the note above, which is why it had not been merged. The record stays `proposed`, and `vault apply` stays off any real vault until the supervised trial.

1. **Showing every line is not telling what is wrong with one (replaces point 4 above).** An edit nobody signed is an unmarked line in a diff of the whole page. `vault propose --whole-page` now puts `page_check` in the signed proposal: the verdict of `vault verify` on the page, each decision git history holds that is not on it, and each line changed since the last version that signed changes made. It asks the forum, or a directory of events, for that. `vault apply` makes the whole check for such a change too, and refuses it when the proposal does not say what the check finds (`NOT_TOLD`) or when it would keep a change a person has rejected (`OVERTURNED_BENEATH`).
2. **A history that cannot be read is not one without a review.** No checkout, no git, a shallow clone, a graft, a lost object, or a version over 8 MiB: `vault verify` answers `HISTORY NOT READ` (20) where it would have said `VERIFIED` or `NOT REVIEWED`, and `vault apply` writes nothing (`HISTORY_UNREADABLE`). So a page put back to an earlier version never keeps that version's verdict because the later one is missing from the clone. Git's own environment variables, as a hook sets them, are not passed on.
3. **A page is written over only when a commit holds it (`PAGE_NOT_COMMITTED`).** This was advice. Written over, the version between two signed changes was lost, and the page could never be verified again. The same case goes through once the page is committed.
4. **Characters nobody sees are named.** The proposal lists the zero-width, direction-changing, tag and control characters in its diff and hypothesis, and is refused without (`HIDDEN_CHARACTERS`). HTML comments and long lines are not named.
5. **A rejected change that was taken out of the page may be put to a person again,** with anything added: the diff shows it.
6. **A proposal over the relay's 65,536 bytes is refused before it is signed.** A page of about 60 kB cannot be changed with `--whole-page`.

The digest, and so the case, covers `page_check` and the named characters. A proposal with neither hashes as before, so cases already filed keep their ids. One made with `--whole-page` before this note is refused if the page is not in order, and has to be proposed again.

**Not done:** a history rewritten whole cannot be told from an honest one; one made-up stamp on any branch still holds a page until a person looks; a squash merge of two changes, or a renamed vault directory, still makes an honest page unproven; the whole vault's exit code stays at 15 while pages without a recorded review are stable.

## Vault follow-ups, 2026-12-26 at `e3a1adb8e`

Both notes above were compared with the code when they were written. The clauses of the decision and of the earlier notes that rest on the changed files were read again: the order (refuse, claim, admit, compute, confirm, write, record, receipt) is the same, with the check between computing and confirming; a run again still changes nothing twice. Two are replaced: the exit codes (17 to 20, and 5), and what is said of a page whose stamp was taken away. `cargo test -p vault -p vault-core` and the same with `--features apply` pass, 52 of them against the built command; the server library passes (2,577). Fourteen planted faults, one for each new check, each fail at least one of the 52.

## Merged with the small repairs, 2026-12-26 at `4f0f2d92a`

Three changes met in a merge: the check of a page's history, the roster rule for generators and new tests for refusals (`apply.rs`, `vault_apply.rs`). Read together: the refusals those tests name come before the check, so they answer as they did; the replay's use of the roster is in the note of ADR-2221. The clauses hold.

## The fifth read, 2026-12-26 at `38d8389ec`

An independent read of the points above found two ways past them. Both are closed.

1. **What git says does not depend on anybody's settings (completes point 2 of the note of 26 December).** The history was read with `git log`, which obeys the settings of the reader and of the repository. With `log.follow`, a page renamed into place lost its earlier reviews, and `vault apply` wrote over a signed change. With `log.showSignature` and signed commits, the reader passed over the lines it did not know, and with them a review. It now reads `git rev-list` and `git diff-tree`, whose output is for programs, and anything it does not understand makes the history unread (`HISTORY NOT READ`, `HISTORY_UNREADABLE`).
2. **Everything the signer was told is checked (completes point 1 of that note).** `vault apply` compared the verdict and the missing decisions, not the lines nobody signed. It now makes that list, and what it is compared with, again with the function `vault propose` uses, and refuses a proposal that differs (`NOT_TOLD`). A page nobody has reviewed may still be written over, but not when its signer was told that it is `VERIFIED`.

Egyptian hieroglyph and shorthand format controls and the object replacement character are now named as characters not shown. Wide and no-break spaces are not, and the README says so.

Tests: `apply_cli.rs` runs the command against a repository with both settings on, and with five altered checks; `vault-core` covers a signed commit and output that is not understood. Undoing each repair makes a test fail. The other points of the record hold.

## One poll, and two points of the vault review, 2026-12-26 at `3014b05ef`

Two points the reviewer left open after the fifth read. A page whose earlier signer the operator still trusts, but the corpus no longer lists, may be written over as before, and no longer when its new signer was told that it is `VERIFIED`: that arm was missing from point 2 of the note above. When git cannot list the commits, the reason it gives is shown. Each has a test. The other points of the record hold.

## A helper for tests, 2026-12-26 at `5c07a8e91`

`lifecycle.rs` gained a helper compiled for tests only. What `vault apply` records, and when, is unchanged. The points of the record hold.

## Re-verified 2026-12-25 (`2b18d556c`, an approved case can wait)

The state table gained the wait of an approved application; `vault apply` still writes only after a confirmed decision.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`659a2720a`, an elevation applies exactly what was signed)

`vault apply` uses neither the wait nor the closing. The claim, the outcome in force and the refusal of a retry are the same for its cases.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`forum_confirmation.rs`: only its stand-in for tests answers one more address. Applying a page is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/adapters/sqlite_enrichment_repository/lifecycle.rs` gains a wait that keeps an approval, and a way to close a case so that its subject is proposed anew; `src/actors/case_application.rs` gains the call for the wait. Only the elevation actor calls either, so `vault apply` keeps its states, its claim and its confirmation directly before the write. `src/services/acsp/forum_confirmation.rs` changed in its stand-in for tests only. The difference in the wording of the reference, recorded on 2026-12-26, stands. The other clauses hold.

## Re-verified, 2026-12-26 at `4add2aef4`

`case_application.rs` gains `log_decision`, which logs a decision without its reasoning. How a confirmed decision is claimed, applied, held or failed did not change.

**Not checked clause by clause.** Checked by reading the diff against the decision.
