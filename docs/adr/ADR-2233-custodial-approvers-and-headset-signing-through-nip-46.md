---
id: ADR-2233
title: Approver keys are labelled human or custodial, and the headset signs through the human's own remote signer (NIP-46)
date: 2026-12-20
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: c7a362f84beef5167dc342f08c0e4ef11f4a8529
verified_paths: [src/services/signed_decision.rs, src/services/headset_signer.rs, src/handlers/headset_signer_handler.rs, src/handlers/enrichment_proposals_handler.rs, src/adapters/sqlite_enrichment_repository.rs, migrations/sqlite/0008_decision_approver_label.sql, xr-client/scripts/hud.gd]
owner: jjohare
review_trigger: a change to VISIONCLAW_DECISION_APPROVERS labels or to the agent-only sign-off default; leaving development (see the checklist); a `nostr` or `nostr-sdk` version change (NIP-44 properties below); a headset that can hold a signer itself; a request to offer nostrconnect:// pairing
repo: visionclaw
domain: IDENTITY-authority-chain
depends_on: [ADR-2006, ADR-2076, ADR-2027]
amends: [ADR-2006]
relates: [ADR-2026, ADR-2039, ADR-2108, ADR-2205]
evidence_class: source+test
acceptance_boundary: Source and unit tests on branch fix/golden-thread-2026-12-20 at aafb185d2 (Rust library tests with an in-process NIP-46 signer and a loopback relay; client vitest and tsc). It does not establish a running server, a configured roster, a paired real signer, a live relay, the headset behaviour (the GDScript was not run) or anything in production.
---

# ADR-2233 — Approver keys are labelled human or custodial, and the headset signs through the human's own remote signer (NIP-46)

> **Accepted 2026-12-20 by the owner's rulings, quoted below. Built on branch `fix/golden-thread-2026-12-20` (`4c772288d`, `aafb185d2`); not running anywhere.** Activation needs the roster set in the operator's environment, a signer paired from the control centre, and a rebuild and restart.

## Context
- Since the golden-thread changes (ADR-2006 notes of 2026-12-20) a decision is attributed only from a verified kind-31403 signed by a key on `VISIONCLAW_DECISION_APPROVERS`, not the proposal's signer, bound to the stored case.
- The roster held bare keys, so a key an agent holds for the owner would read exactly like the owner's own signature.
- The headset holds only a device key (`XR_NOSTR_SECRET`, ADR-2076) used for NIP-98. It has never been bound to a human, so its decisions were recorded unattributed and not applied.
- Owner rulings, 2026-12-20, verbatim:
  1. "my key approves with stratum agent backup"
  2. "fine to have full agent signoff while in dev" — with the instruction that agent-only sign-off in development is to stay noted, easy to see and review
  3. "go with NIP-46 for the headset"

## Decision

**D1. Labelled roster.** An entry in `VISIONCLAW_DECISION_APPROVERS` is either `<key>`, a human approver, or `<key>:custodial`, a custodial backup. The key is 64-hex (a `did:nostr:` prefix is allowed) or an `npub`. Any other label, a malformed key, or one key listed under both labels refuses start-up with a message naming the entry (exit 2). At request time a bad value still fails closed to nobody. A custodial decision is verified exactly like any other.

**D2. A custodial key is an agent holding a key, and it is shown as one.** The label travels with the decision everywhere a decision is recorded or shown:
- the stored row (`approver_label`, migration 0008);
- the decide response;
- the `enrichment_decision` audit broadcast and log line;
- the provenance-trace rows and the relay-intake records;
- the control centre's case history;
- the write-back provenance (`ngm:approverLabel` on the `:summary` subject; the regenerate replay writes the same).

A key not on the roster carries no label; rows recorded before labels existed carry none.

**D3. The proposer rule stays, and a custodial guard follows from the label.** A decision's signer may not be the signer of the proposal it answers. In addition, a custodial approver may not approve a proposal whose signer is also a custodial roster key or this service's own agent key (the ACSP panel key). That would be an agent approving an agent's proposal with no human anywhere. Such a decision is refused unless agent-only sign-off is allowed (403 `decision_agent_only_signoff`; on the relay path it is not dispatched). The case stays open for a human. A custodial key approving a human's or a third party's proposal is allowed, and is labelled custodial.

**D4. Agent-only sign-off follows the profile (ruling 2).**
- **Default.** Allowed in a development profile, refused in a production one. "Production" is the notion the decide route's forum gate already uses (`is_production_profile`: a production `BuildIdentity` artefact, or `APP_ENV`/`NODE_ENV=production`). No second notion is introduced.
- **Override.** `VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF` overrides the default either way. Turning it on in production also needs `VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION`, or start-up is refused.
- **Notice.** Whenever agent-only sign-off is enabled, start-up logs one line saying so.
- **Marking.** An allowed approval is marked `no_human_signer`: in the row, the API, the audit record and the write-back provenance (`ngm:noHumanSigner true`).
- **Review.** `GET /api/broker/decisions/agent-only` (the broker scope's power-user gate, like the other decision-history reads) lists every such approval newest first: case, proposal signer, approving key, time and what was written back. The control centre shows it as "Agent-only sign-offs". `GET /api/broker/cases/{id}/history` gives one case's decisions with their labels.

Plainly: **in development, an agent's proposal can be approved by an agent's key with no human involved.**

**D5. The headset signs through the human's own signer, with the server as the NIP-46 client (ruling 3).**
- **Pairing.** A signed-in human, using the control centre with their own NIP-98 identity, pairs once: `POST /api/broker/headset-signer/pairings` with the headset's device key and the `bunker://` URI from their signer.
  - The server generates a per-pairing client key with the library and sends `connect` (with the URI's secret), then `get_public_key`. It refuses unless the signer reports the signed-in human's key.
  - This binds the device key to that human explicitly. Only `bunker://` is offered, not `nostrconnect://`.
- **Pairing store.** The pairing lives in its own file, `data/headset-signer.sqlite3`. It is created and kept at mode 0600, the same protection as the panel key file (`src/services/acsp/key_file.rs`). It is **not encrypted at rest**; `secure_delete` is on.
  - It holds the signer's public key, the relays, the human and device public keys and the client key. It never holds a user secret.
  - Unpairing (`DELETE …/pairings/{device}`, only by the human who paired) deletes the row and the client key.
- **Deciding.** The headset sends a decision intent with its existing NIP-98 device key: `POST /api/broker/cases/{id}/signer-decisions {action, reasoning}`. The reasoning is the human's own words.
  1. The server finds the pairing by the authenticated device key; an unbound or unpaired device gets 403 `device_not_paired`.
  2. It checks the forum's rationale rule before asking anyone.
  3. It builds the unsigned 31403 exactly as the control centre does (`decision_template`, pinned byte for byte to the control centre's and the contract's golden events) and sends `sign_event` to the paired signer.
  4. It waits up to `VISIONCLAW_HEADSET_SIGNER_TIMEOUT_SECS` (default 120); the human approves on their signer.
  5. The returned event must be the event requested (pubkey, time, kind, tags, content) and must verify.
  6. It then goes through the same `admit_decision` and `apply_decision` as every decision: verification, roster, binding, proposer rule, custodial guard. Nothing is attributed or applied unless that passes.
- **Headset panel.** It polls `GET /api/broker/signer-decisions/{id}` (same device only) and shows each state:
  - awaiting your signer;
  - signed and applied;
  - refused, with the reason;
  - timed out, with the case left open.
- **Cryptography.** None is written for this, in Rust or GDScript. Keys, NIP-44, NIP-46 messages and event signing and verification are the `nostr` crate's 0.43.1, the version `nostr-sdk` 0.43 already locks, with features `nip44` and `nip46` switched on. The transport is the `nostr-sdk` relay pool.

## Consequences
- **Threat notes (compromised server).**
  - A compromised VisionClaw server can ask the human's signer to sign events. The human sees each request on their signer and can refuse it.
  - It can also decline to forward or apply a signed decision, or simply never ask.
  - It cannot sign as the human: the human's key never leaves the signer.
  - It holds per-pairing client keys, which let it talk to the signer, not sign as the human. A copied pairing store would let an attacker send signing requests that the human still has to approve.
  - The headset's device key authenticates intents only. A stolen headset can request signatures, each still approved on the human's signer, until the human unpairs it.
- **Threat note (custodial keys).** A custodial backup is an agent holding a key. Whatever controls that agent, or its key, can approve as the backup. That is why its decisions are labelled, guarded against approving agent proposals, and listed for review.
- **Known property of the dependency, not worked around here.** `nostr` NIP-44 decryption compares the MAC with `!=` (variable time). The same code is in 0.44.8, where Stratum's maintainers reported it, and in the 0.43.1 used here. It also refuses plaintexts over 65,408 bytes. NIP-46 messages here are a few hundred bytes, so the limit does not bite.
- **Development mode.** With `VISIONCLAW_DEV_MODE=1` (ADR-2039, armed by default in the dev compose profile by ADR-2108), every request is the non-key identity `dev-mode-local-admin`. Pairing and decide intents are therefore refused (fail-closed). Headset signing needs NIP-98 with the device key, so dev mode must be off for it.
- **Timeouts.** The pairing route has a 110 s request timeout: two 50 s signer waits, under nginx's 120 s `/api` read timeout. The decide intent answers at once (202) and the wait happens off-request.
- **Restarts.** Decisions in flight are kept in memory. After a restart a late signature is not received, and the case simply stays open.
- **Dependencies.** `Cargo.toml` gains a direct `nostr = 0.43.1` (`std`, `nip44`, `nip46`, default features off). The lock gains only an edge to the already-present `aes`.
- **Not yet done** (so implementation is `partial`):
  - The KPI reads (`decisions_since`, `decided_cases_since`) do not carry the label, so HITL precision can still count a custodial approval as a human review.
  - `nostrconnect://` pairing is not offered.
  - The headset has no reasoning-entry control wired to `set_decision_reasoning`.
  - The relay intake path never consulted the roster for human responders (the forum relay's admin rule admits them). It now labels them from the roster and applies the custodial guard, and leaves an unlisted responder unlabelled.

### Before leaving development
1. Turn agent-only sign-off off: set `VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF=0`, or run a production profile, where it is off unless both settings are given.
2. Review every row of `GET /api/broker/decisions/agent-only` (the control centre's "Agent-only sign-offs"). Each one is a write-back no human signed. Decide whether to keep it, or to supersede it with a human decision.

## Verification
At `aafb185d2` on `fix/golden-thread-2026-12-20`, `cargo test --lib`:
- **Item 1, roster and guard (`4c772288d`).**
  - Roster parsing: hex, npub, did, labels, an unknown label, a contradiction.
  - A human approves.
  - A custodial key approves a human or third-party proposal, and is labelled custodial in the row, the history, the audit record and `:summary`.
  - A custodial key on a custodial- or agent-signed proposal is refused by default (the case stays pending, nothing is written) and, when allowed, is marked and listed newest first.
  - Policy resolution in both profiles; the start-up notice in development; the refusal in production without the acknowledgement; the pre-0008 migration; the relay-path label and guard.
- **Item 2, headset signing (`aafb185d2`).** An in-process signer built from the same library is used (real keys, real NIP-46 messages, real NIP-44).
  - A paired headset's decision is signed by the human, verified, attributed and applied.
  - A signer that returns a different content, kind, tags or pubkey is refused.
  - A signer off the roster is refused.
  - A timeout or a decline leaves the case open.
  - An unbound or unpaired device is refused without the signer being asked.
  - Pairing refuses another user's signer, a `nostrconnect://` URI, a bad device key and a wrong secret.
  - The store is 0600 and leaves no client key in the file after unpairing.
  - The production relay transport pairs, signs and times out end to end against a loopback NIP-01 relay.
- **Mutation checks.** Disabling the guard fails two tests; disabling the event comparison fails one.
- **Whole library.** 2005 passed. The 34 failures are the same as before these commits: 33 need a CUDA device, and one GPU source scan also fails on `main`.
- **Client.** vitest 69/69 in the governance suites; `tsc --noEmit` clean.
- **Not run.** The GUT tests and `hud.gd` (no Godot binary); a live relay, a real signer, the headset, and a server start.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`, estate audit wave 2):

- `src/services/kpi_compute.rs` and `src/adapters/sqlite_enrichment_repository.rs` (`88f218fce`): the KPI reads carry the approver label, and every decision-derived KPI counts human, custodial, no-human-signer, unlabelled and gate decisions apart. HITL Precision and Trust Variance now count human-labelled decisions only; unlabelled rows, which they used to count as human, are reported apart.
- `src/services/headset_signer.rs` and `src/handlers/headset_signer_handler.rs` (`91313d934`): pairing by `nostrconnect://` (the control centre shows a code the signer scans) alongside `bunker://`, through the same `nostr` library and the same check that the signer reports the signed-in human's own key; new routes `POST /api/broker/headset-signer/nostrconnect` and `GET …/nostrconnect/{pairing_id}`.
- `xr-client/scripts/hud.gd` (`3d0ca99fc`) gains a reasoning line and an on-screen keyboard (a second `OnscreenKeyboard` instance) in the intervention panel, so the human can type the reasoning sent with a headset decision; nothing else in the file changes. Not run (no Godot here).

**Amendment of fact.** The body says only `bunker://` pairing is offered; from `91313d934` `nostrconnect://` pairing is offered too, with the same checks (the signer must report the signed-in human's key; nothing is stored otherwise). The decision itself (custodial labels, agent-only sign-off kept visible, headset decisions signed by the human's own signer through NIP-46) is unchanged.

The decision holds.

## Note — 2026-12-21: the pairing store stays unencrypted, because nothing here is encrypted at rest

Register row `VC-HEADSET-PAIRING-STORE-PLAINTEXT` asked that each pairing's NIP-46 client key in `data/headset-signer.sqlite3` be brought under the protection the repository gives its other secrets at rest. Checked at `11043e11f`: the repository protects none of them by encryption.

- The service's own governance signing key, the most valuable secret here, is a hex file at mode 0600 (`src/services/acsp/key_file.rs:10`, `:13`), or hex in the environment (`:15`).
- The environment secrets (`JWT_SECRET`, `MANAGEMENT_API_KEY`, the API keys) are plaintext `.env` files. ADR-2104 (SOPS with age, or withdraw ADR-109) is still `proposed`; nothing it describes exists.
- With the `redis` feature, user sessions and their API keys are written to Redis as plain JSON (`src/services/nostr_service.rs`, `persist_session`).
- `scripts/backup-secrets.sh` bundles the env files into a plaintext zip.
- No crate in any `Cargo.toml` provides an AEAD (`aes-gcm`, `chacha20poly1305`, `age`), and no code path reads a data-encryption key.

Encrypting this one file would need a key, and the only places a key could come from today are the same 0600 file system or the same plaintext environment; a key stored beside the data it protects adds nothing. So the store is left as it is: mode 0600 and `secure_delete` on. Whoever can read it can send requests to the human's signer as that pairing; each request still reaches that signer, which applies its own permissions; a copied key stays usable until the human revokes that connection in the signer. When the owner settles ADR-2104 (a secrets store or an age identity), this store, the panel key and the Redis session record should move under it together. The decision above is unchanged.

## Note — 2026-12-21: the start-up check runs before anything else starts, and is tested on the binary

`startup_check_or_exit` (the roster labels and the agent-only sign-off policy) ran in `main` after the application state, the stores and the GPU actors had started. It reads only the environment, so it now runs straight after the environment is validated and logging starts. A refused start therefore does nothing else, and the refusal no longer depends on the rest of start-up succeeding: before the move, on a machine without the data directory, the binary exited 1 at the settings database and never reached the check.

`tests/startup_refusals.rs` runs the real `visionclaw-server` binary with no GPU and asserts: an unknown roster label exits 2 with a `FATAL:` line, in development and in production; agent-only sign-off switched on in production without `VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION` exits 2; and in development the binary logs the agent-only notice (with how to turn it off) before any application state starts. All four failed against the old position and pass now. The route table is not covered: it is built inside `HttpServer::new` from the application state, which needs the GPU actors. The decision is unchanged.

## Note — 2026-12-21: fixes after an independent review of this branch

An independent reviewer read `fix/golden-thread-2026-12-20` at `83aed36f9` and reported the findings below. Each was first reproduced by a test that performs the attack or the misbehaviour through the same admission, decide core and stores the routes use, then fixed; the test names are given. The decision above is unchanged; these fixes make the code hold to it.

1. **A custodial key could approve its own self-made proposal (high).** The decide routes accepted a 31402 from the request body and checked it against the stored case only when the case recorded a `request_event_id`; older rows, and the stub an unsigned decision created for an unknown case, had none. The custodial guard counted a proposer as an agent only if it was a custodial roster key or the panel key, so a proposal signed with a fresh key passed as a human's. Fixed in `d46365b1a`: a signed decision is admitted only when the stored case records the `request_event_id` of the request the trusted intake published (the elevation actor stamps it after this server signs and publishes the 31402); a `signed_request` in the body must have that id and can never establish it; the journal is read by the stored id. The guard now treats every proposer that is not a **human** roster key (or that is one of this service's agent keys) as an agent. A decide-route decision never creates a case (404 `case_not_found`). **Older rows**: a case with no recorded `request_event_id` (rows from before the intake stamped it, decision-elevation cases, and stubs the ingest write-back route still creates) answers 409 `decision_request_unbound` to a signed decision and cannot be decided by signature until it is re-proposed through the intake. Test: `attack_custodial_key_approves_its_own_self_made_proposal_in_production`.
2. **`POST /api/ingest/writeback` was recorded as an attributed decision (high).** Whether that route may write at all is still the owner's open decision, so its write is kept. Its record now says what it is: an **unsigned administrative write** by the authenticated key, never attributed, with the label `unsigned-administrative` in the stored row, the API response and broadcast (`attribution`), the case history (`attribution`; `attributed` is true only for a signed row, and an older row stored as attributed without a signed event id reads `unverified`), the KPIs (its own signer class, never human) and the write-back provenance (`approverLabel`); `unsigned_write_audit` already records the route. Attribution is now an enum on the admitted decision, `record_decision_signed` attributes only through a `VerifiedDecision`, and `VerifiedDecision` carries a private seal so only `verify_signed_decision` can build one. Before, a human roster key's write-back was labelled `human`. Server `eec89ba15`, control centre `e45ce38eb`. Test: `attack_writeback_approval_is_recorded_as_an_attributed_decision`. The other unsigned write surfaces were checked: `POST /api/decisions/record` and the mutating `/api/ontology/*` routes record authorship (`prov:wasAttributedTo` the authenticated key, ACSP verdict pending), not an approval, and are not shown as signed decisions; the relay path records only decisions that passed the roster check with their signed event id. `POST /api/ontology/derived` could forge decision provenance in `:summary`: item 7 below.
3. **A later or stale signed decision reopened a case and wrote back again (medium).** Fixed in `6913b069b` and `dfc130782`: in the same transaction as the decision insert, a replayed event id is still a no-op, a signed decision dated before the newest signed decision recorded on the case is refused (`decision_stale`), and the case moves only from `pending` (rows affected checked; otherwise the insert is rolled back, `decision_case_closed`); a 31403 dated before the 31402 it answers is refused at verification. A probe on the old code established that a second pull request was possible: after the first approval and `claim_application` (`applying`), a second distinct approval moved the case back to `approved`, wrote back again, and `claim_application` succeeded a second time; the decision-elevation actor's boot reconciliation opens the pull request of any `approved` case with no recorded PR. The elevation actor no longer opens a pull request when its approval was not recorded. Test: `attack_a_second_signed_decision_reopens_a_claimed_case`.
4. **Headset pairing takeover (medium).** The store replaced any pairing of a device on conflict and pairing needed no proof from the device, whose key is public. Fixed in `f8c55fa0f`: the store re-pairs a device only for the same human (one statement; otherwise 409 `device_paired_to_other`, the other human must unpair first), and both pairing routes require a one-time code the headset obtains with a request signed by its device key (NIP-98, the same verification as its decision intents): `POST /api/broker/headset-signer/device-codes`, eight characters from the operating system's generator, five minutes, single use, withdrawn after five wrong guesses (403 `device_proof_required`). The control centre has the code field; the headset asks for a code when it is not paired and shows it. The headset change was **not run** (no Godot here). Test: `attack_another_user_re_pairs_someone_elses_headset`.
5. **Compose still defaulted an unknown key to Editor (low).** The compose file is build configuration: `w11-visionclaw-rbac-compose-defaults.patch` in the estate-audit directory changes `RBAC_DEFAULT_ROLE` to `viewer` and `RBAC_ALLOW_OWNERLESS` to `0`, matching the code. In code (`cea314a60`) one start-up line states the effective default role and where it came from.
6. **Relay notifications dropped under lag; roster read once per subscription (low).** Fixed in `b6712da9d`: on a lag the window from the processed cursor (less the overlap) is re-read from the relay through the same intake, and the roster and policy are read for each decision. Tests `a_lagged_stream_re_reads_the_skipped_decisions` and `a_roster_change_mid_subscription_applies_to_the_next_decision` (both fail when the code is put back to the old behaviour).
7. **Items the reviewer did not reach.** `POST /api/ontology/derived` accepted quads using the decide path's provenance predicates, so a power user could write `approverLabel "human"` for a decision that never existed; those predicates (and the regeneration marker) are now refused on that route (`c7a362f84`; test `attack_a_derived_write_forges_a_human_approval_in_summary`). The relay roster refusal test did not test what its name claimed for self-approval (the panel key was never on the roster, so the case passed as off-roster); it now asserts each refusal's reason and repeats self-approval with the panel key on the roster (`b6712da9d`).

Checks at the tip of these commits: library 2054 passed, 35 failed (the same 35 as before them: 33 need a CUDA device, 2 read a PTX older than the kernel change); control-centre vitest 235/235 in `src/features/control-center` and `tsc --noEmit` clean. Not run: the headset GUT tests (no Godot), a live relay, a real signer, a server start.

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review, w11):

- The changes in this range are the fixes described in the note of 2026-12-21 above (`d46365b1a`, `eec89ba15`, `6913b069b`, `f8c55fa0f`, `b6712da9d`, `c7a362f84`).

The decision holds.
