---
id: ADR-2233
title: Approver keys are labelled human or custodial, and the headset signs through the human's own remote signer (NIP-46)
date: 2026-12-20
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 4add2aef4c9961434e9402482869bdd2ac02be29
verified_paths: [src/services/acsp/forum_confirmation.rs, src/services/signed_decision.rs, src/services/headset_signer.rs, src/handlers/headset_signer_handler.rs, src/handlers/enrichment_proposals_handler.rs, src/adapters/sqlite_enrichment_repository.rs, migrations/sqlite/0008_decision_approver_label.sql, migrations/sqlite/0009_decision_supersessions.sql, migrations/sqlite/0010_case_lifecycle.sql, src/adapters/sqlite_enrichment_repository/lifecycle.rs, src/actors/case_application.rs, src/services/acsp/client.rs, src/actors/elevation_actor.rs, src/actors/decision_elevation_actor.rs, src/services/github_pr_service.rs, src/adapters/sqlite_enrichment_repository/lifecycle_properties.rs, src/adapters/sqlite_enrichment_repository/writer_scan.rs, src/config/security_profile.rs, xr-client/scripts/hud.gd, xr-client/scripts/hud_decisions.gd, client/src/features/control-center/governance/decisionHistory.ts, client/src/features/control-center/governance/AcspCaseQueue.tsx]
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

> **Current state, 2026-12-21.** The decisions are built and tested in source. The header stays `partial`/`inactive`, because nothing has been run against a live relay, forum or signer, or on a headset.

> **Accepted 2026-12-20 by the owner's rulings, quoted below. Built on branch `fix/golden-thread-2026-12-20` (`4c772288d`, `aafb185d2`); not running anywhere.** Activation needs the roster set in the operator's environment, a signer paired from the control centre, and a rebuild and restart.

> **Extended 2026-12-25 (ADR-2262, decisions 12 to 14).** D5 also has the person's signer sign what a task confirmed in the headset is made of: a kanban card (30302) and an agent intent (38000), and the decision (31403) on an agent's result on the forum's board. It is the same pairing, the same comparison of what comes back with what was asked for, and no second mechanism. The owner: "confirmation in the headset explicitly should have the same authority as that user approving in the forum". Of the forum's record of it: "that's the governance record of most merit i think"; so for these events VisionClaw keeps no record of its own.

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
- **Known properties of the dependency, not worked around here.** Stratum's maintainers have reported a hardening point in the `nostr` crate's NIP-44 code upstream; it applies to the 0.43.1 used here, and an update follows the crate. The crate also refuses plaintexts over 65,408 bytes. NIP-46 messages here are a few hundred bytes, so the limit does not bite.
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

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/services/kpi_compute.rs` and `src/adapters/sqlite_enrichment_repository.rs` (`88f218fce`): the KPI reads carry the approver label, and every decision-derived KPI counts human, custodial, no-human-signer, unlabelled and gate decisions apart. HITL Precision and Trust Variance now count human-labelled decisions only; unlabelled rows, which they used to count as human, are reported apart.
- `src/services/headset_signer.rs` and `src/handlers/headset_signer_handler.rs` (`91313d934`): pairing by `nostrconnect://` (the control centre shows a code the signer scans) alongside `bunker://`, through the same `nostr` library and the same check that the signer reports the signed-in human's own key; new routes `POST /api/broker/headset-signer/nostrconnect` and `GET …/nostrconnect/{pairing_id}`.
- `xr-client/scripts/hud.gd` (`3d0ca99fc`) gains a reasoning line and an on-screen keyboard (a second `OnscreenKeyboard` instance) in the intervention panel, so the human can type the reasoning sent with a headset decision; nothing else in the file changes. Not run (no Godot here).

**Amendment of fact.** The body says only `bunker://` pairing is offered; from `91313d934` `nostrconnect://` pairing is offered too, with the same checks (the signer must report the signed-in human's key; nothing is stored otherwise). The decision itself (custodial labels, agent-only sign-off kept visible, headset decisions signed by the human's own signer through NIP-46) is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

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
5. **Compose default role (low).** The compose file is build configuration, so a patch for the owner brings its role default into line with the code. In code (`cea314a60`) one start-up line states the effective default role and where it came from.
6. **Relay notifications dropped under lag; roster read once per subscription (low).** Fixed in `b6712da9d`: on a lag the window from the processed cursor (less the overlap) is re-read from the relay through the same intake, and the roster and policy are read for each decision. Tests `a_lagged_stream_re_reads_the_skipped_decisions` and `a_roster_change_mid_subscription_applies_to_the_next_decision` (both fail when the code is put back to the old behaviour).
7. **Items the reviewer did not reach.** `POST /api/ontology/derived` accepted quads using the decide path's provenance predicates, so a power user could write `approverLabel "human"` for a decision that never existed; those predicates (and the regeneration marker) are now refused on that route (`c7a362f84`; test `attack_a_derived_write_forges_a_human_approval_in_summary`). The relay roster refusal test did not test what its name claimed for self-approval (the panel key was never on the roster, so the case passed as off-roster); it now asserts each refusal's reason and repeats self-approval with the panel key on the roster (`b6712da9d`).

Checks at the tip of these commits: library 2054 passed, 35 failed (the same 35 as before them: 33 need a CUDA device, 2 read a PTX older than the kernel change); control-centre vitest 235/235 in `src/features/control-center` and `tsc --noEmit` clean. Not run: the headset GUT tests (no Godot), a live relay, a real signer, a server start.

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- The changes in this range are the fixes described in the note of 2026-12-21 above (`d46365b1a`, `eec89ba15`, `6913b069b`, `f8c55fa0f`, `b6712da9d`, `c7a362f84`).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Note — 2026-12-21: an independent review — one admission, no reopened cases, supersessions recorded, the profile stated

An independent review read `fix/golden-thread-2026-12-20` at `628fd90ac`. Each VisionClaw finding below was first reproduced on `628fd90ac` by a test that performs the misbehaviour, then fixed (`0ee867a96`..`2d60c56ee`); the tests are named in the commits. The decision above is unchanged except where this note says it is amended.

**One admission for every path (finding 1).** `admit_signed_decision` is the only admission of a signed kind-31403, used by the decide routes, the headset and the forum relay intake. The relay path used to take any panel-signed request still in the journal whose `d` matched; it now binds a decision to the request the **stored** case records, exactly as the decide route does.
- *What an approval applies.* The signed 31402 now commits to the draft (`draft_sha256` in its fields). The case row writes the draft and the request id together once, and is never rewritten. Both elevation actors refuse an approval whose cited request is not the case's, or whose draft does not match. Before, an approval committed the case's current draft, whatever request it cited.
- *Cases are never reopened in place.* Cases are opened insert-only. At boot the "already proposed" set is seeded from every stored row, in any status, so a closed case's subject is never proposed again on restart.
- *Re-proposing on purpose.* The deliberate path is a spoken "elevate X" after a refusal, expiry, abandoned review or supersession. It opens a NEW case, `vc-elev-<slug>--<n>`, with a new request.
- *What the forum sees.* A new case id. Its case upsert keeps the first request an id was opened with, so a re-proposal under the old id could never have been decided there. The old case stays closed with its history.
- *Choice made: a new case, not a skip.* A rejected proposal can be proposed again later, deliberately, and never silently on restart.
- *Request journal.* It is pruned by the rule that closes cases: a request and its dispatch claim are removed once their case is no longer pending, and a request no case references is removed after the 14-day open-case TTL.
- *Older rows.* A case written by the old upsert keeps whatever request and draft it last held, which were written together, and is decided only by a decision citing that request.

**Supersession (finding 3).** A superseding kind-31403 that the forum relays is now verified and recorded against its case (migration 0009). The record holds who signed it, when, which recorded decision it supersedes, and how its authority was established.
- *Authority, as the contract states it* (`supersede_authority`, DDD §7a.1): the original signer, checked here; or a different roster key admitted by the forum relay. The relay's ingest gate refuses a superseder without a strictly higher governance role before storing the event. VisionClaw cannot read the forum's roles, so the decide routes refuse a supersession (409 `decision_supersession_via_forum`).
- *Other checks.* The roster, the custodial guard, the forum's rationale rule and the future-skew bound apply to a supersession as to any decision.
- *Not yet applied.* If the superseded approval has not been applied (case `approved`, nothing written back, no pull request), the case moves to `superseded` and the application is stopped. Both actors now claim the case (`approved` → `applying`) before opening a pull request, and that claim then fails.
- **Limitation, deliberate: VisionClaw does not reverse an applied change.** If it had already written back or opened a pull request, nothing is undone. The supersession is marked *pending review* in `GET /api/broker/decisions/superseded`, in the case history (`superseded_pending_review`) and in the control centre's "Superseded" view, so a human sees that the forum overturned something VisionClaw had applied. How to reverse an applied change, and how a review is closed (no route clears the mark yet), is the owner's design question.
- *Approval of something refused.* A supersession that approves what VisionClaw refused is also marked for review. It never reopens the case.
- *Two smaller limits.* A supersession that arrives before the decision it names is recorded here is refused and logged, not retried. A decide-route approval writes back within its own request, so only an approval the elevation actors have not yet claimed can be stopped.

**Findings 6 to 10.**
- **6.** `POST /api/ontology/derived` now also refuses `prov:wasGeneratedBy` and `ownerDid`, and any quad whose subject is in `urn:visionclaw:kg:` or `urn:ngm:enrichment-proposal:`, the decide path's own subjects.
- **7.** Wrong pairing-code guesses are counted per human. The guesser is locked out of the code; the device's code stays live for everyone else.
- **8.** Boot expiry moves only a case that is still pending (`expire_if_pending`), and sends its receipt after that. A case decided in between keeps its status.
- **9.** `regenerate` **keeps** unsigned administrative write-backs, and counts them apart (`replayed_administrative`). They were written and audited, so dropping them on regenerate loses data. They are replayed exactly as written, with their `unsigned-administrative` label.
- **10.** A decision dated more than the kit's `nostr_bbs_core::FUTURE_SKEW_SECS` (600 s) ahead of this server is refused on every path, so its date cannot move the decision cursor past real decisions. The forum relay does not refuse such events: it accepts any event within `MAX_CREATED_AT_DRIFT_SECS` (seven days) of its clock. A refused decision is admitted by a later re-read, once the clock has caught up.

**Attribution only from the sealed decision (informational item).** The relay's `CaseDecision` now wraps the sealed `VerifiedDecision` and has no public fields and no `Default`. Both actors build their records only from the verified event. The consistency gate's own rejection is a separate unattributed record. There is no second attribution path.

**Amendment of fact to D4: what "production" means.** D4 said production is a production artefact or `APP_ENV`/`NODE_ENV=production`.
- *The new determination.* There is now one determination (`security_profile::determine_production`), used by the forum gate, the agent-only default and both elevation actors' defaults. In order:
  1. a production artefact;
  2. `VISIONCLAW_SECURITY_PROFILE` set to a ratified deployment profile (`demo-open`, `single-tenant` or `multi-user-locked`; an unrecognised value counts as production);
  3. `APP_ENV`/`NODE_ENV=production`;
  4. otherwise development.
- *Where it is shown.* Start-up logs one line, always, giving the profile, the input that decided it, and whether agent-only sign-off is ON or OFF and why. `GET /api/broker/decisions/agent-only` and the control centre's "Agent-only sign-offs" view show the effective state.

Deployment paths in the repository, read at `628fd90ac` and not changed:
- **`scripts/launch.sh` with no arguments (`up dev`).** It starts the compose `visionclaw` service: `Dockerfile.unified` target `development`. The server binary is built by `scripts/rust-backend-wrapper.sh` (`--profile dev-runtime` with debug assertions, features `gpu,ontology,dev-auth`), with `NODE_ENV` defaulting to `development`. `VISIONCLAW_SECURITY_PROFILE` is empty unless `.env.dev` or the environment sets it.
  - *Profile.* Development, so **agent-only sign-off is ON by default**.
  - *Exposure.* Ports bind to `127.0.0.1` unless `VISIONCLAW_BIND` is set. The cloudflared tunnel belongs to the production profile only.
- **`scripts/launch.sh up prod`.** It starts `visionclaw-production`: `Dockerfile.production`, a `cargo build --release` without `dev-auth`, with `NODE_ENV=production`.
  - *Profile.* Production, so agent-only sign-off is OFF unless both settings are given.
- **`Dockerfile.unified` target `production`.** It builds with `cargo build --release --features gpu` and `NODE_ENV=production`, so it runs as production. The compose file does not use it.
- **Not examined.** The `codescape` service, which also builds the development target, was not examined.

So agent-only sign-off is on wherever the development container is the live deployment and declares no profile. Per the owner's ruling that is acceptable in development. Setting `VISIONCLAW_SECURITY_PROFILE` now turns it off, and the start-up line states it either way. A patch for the owner (launch scripts are build configuration) makes `launch.sh` warn when the development container is published beyond loopback with no declared profile.

**What a custodial backup can do in production, after these fixes: nothing.**
- *Why.* Every case that can be decided was opened by this server's intake, which signs its requests with the ACSP panel key, an agent key. Since `d46365b1a`, only intake-stamped requests can be decided by signature.
- *How the guard then applies.* The custodial guard treats the panel key, and every proposer that is not a human roster key, as an agent. So a custodial key's decision on any case is agent-only sign-off, and production refuses it. That covers every action, including a rejection and a supersession.
- *The one exception.* Both `VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF=1` and `VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION=1` are set. The decision is then admitted, marked no-human-signer and listed.
- *The unreachable branch.* The branch "a custodial key approving a human roster key's proposal" (D3) cannot be reached on any decide path, because no intake records a human-originated proposal.

The owner's ruling "my key approves with stratum agent backup" therefore gives the backup no role in production today. There are two options, not chosen here:
- (a) a trusted intake for human-originated proposals: a 31402 signed by a human roster key and recorded on a case through an authenticated route, which a custodial backup could then approve, as D3 envisages;
- (b) the custodial backup is declared a development-only facility, and production keeps human-only approval, plus the acknowledged agent-only switch for exceptional use.

Checks at `2d60c56ee`:
- **Rust library.** 2070 passed, 35 failed. These are the same 35 as the baseline: 33 need a CUDA device, and 2 read a PTX older than the kernel change.
- **Control centre.** vitest `src/features/control-center` 249/249; `tsc --noEmit` clean.
- **Not run.** A live relay or forum, a real signer, a server start, the headset, the patch applied to a running launch.

## Note — 2026-12-21: an independent review — one state machine for a case

An independent reviewer read the branch at `7a5624582`. An independent review found that a write-back approval was recorded as an attributed decision and that a second signed decision could reopen a claimed case; the second (`r2`) found that the relay path skipped the request binding and a restart reopened closed cases; the third found that an unsigned write-back still led to a corpus pull request (finding 1), that supersessions arriving early were lost (2), that a signed approval through the decide routes or the headset was never applied (3), that decisions caught up at boot could be dropped (4), that two concurrent proposals bound the forum and VisionClaw to different requests (5), that a failed application stayed `applying` for ever (7), that supersession chains were refused (8), and that the cursor overlap was narrower than the future-skew bound (9). Each round fixed its findings in place, and each left a neighbour: the lifecycle of an elevation case was spread over both elevation actors, the relay intake, the decide routes, boot reconciliation and the write-back route, each with an in-memory working set, unconditional status writes and its own reading of a status. Commits `87585a5b8` (server) and `54c63b4d7` (control centre) replace those writers with one design instead of further point fixes. The decision above (D1 to D4) is unchanged.

**The state machine** (`src/adapters/sqlite_enrichment_repository/lifecycle.rs`, `TRANSITIONS`). It is the only code that writes the case, decision, supersession and transition tables; a source-scanning test fails on any other writer. Every transition is one conditional `UPDATE … WHERE status = <from>` in one `BEGIN IMMEDIATE` transaction, logged with its cause, reason and detail in `enrichment_case_transitions` (migration 0010).

| from | to | cause |
|---|---|---|
| — | `pending` | case opened (row inserted before the request is published) |
| `pending` | `approved`, `rejected`, `reviewed` | a recorded decision; for an elevation case only a signed, attributed one built from `VerifiedDecision` |
| `pending` | `expired` | open-case TTL |
| `pending` | `publish_failed` | the request was not published, or the forum did not take the case (reason kept) |
| `approved` | `superseded` | a supersession stopping an unapplied approval |
| `approved` | `applying` | the owning actor's claim (needs a signed approval and no supersession waiting) |
| `applying` | `elevating` | pull request opened (URL kept) |
| `applying` | `failed` | application failed (reason kept) |
| `elevating` | `elevated`, `abandoned` | pull request merged or closed |
| `failed` | `approved` | a deliberate retry (`POST /api/broker/cases/{id}/retry`) |

Terminal: `rejected`, `reviewed`, `expired`, `publish_failed`, `superseded`, `elevated`, `abandoned`. A re-proposal never reopens a case; it opens `<base>--<n>` (now for `vc-decelev-` too) after any terminal state but `elevated`, after `failed`, and after a pending case that records no request. Rows with `published` (the decision-elevation actor's old word for merged) read as `elevated` and are not rewritten.

**How each finding is closed.**
- *1.* The write-back route refuses `vc-elev-` and `vc-decelev-` ids (409 `elevation_case_needs_signed_decision`); the store refuses an unsigned write on one; boot no longer resumes `approved` cases by opening a pull request; every application re-admits the stored signed 31403 through `admit_signed_decision` and runs `check_applied_draft`. Whether the route may write `:summary` triples for other cases stays the owner's open decision.
- *3, 4.* The relay intake records each decision itself; both actors apply every `approved` case of their prefix found in the store, woken by an in-process approval signal, a one-minute timer and boot. No working set is consulted, so the order of subscription and reconciliation is irrelevant.
- *2, 8.* A supersession whose target is not recorded is parked durably and settled when the target is recorded; a claim is refused while one is waiting. Chains are accepted and ordered by signed time; refused supersessions are kept with their reasons.
- *5.* Insert, then publish, then stamp, with an in-flight guard per label; a publish the forum refuses (`OK false`, the companion forum change) closes the case as `publish_failed`.
- *7.* The URL is durable for both actors and re-armed by the store-driven poll; interrupted applications fail at boot with a reason; failures are listed on `GET /api/broker/cases/lifecycle` and in the case history.
- *9.* The overlap equals `FUTURE_SKEW_SECS`, and the cursor is clamped to the local clock.
- *S1.* Immediate transactions with a busy timeout; tested with two connections writing at once (the same test fails with deferred transactions).
- *S2.* A signed decision the forum refused to take is recorded against it and shown in the case history and on the lifecycle route. No existing setting tells VisionClaw who the forum's admins are, so there is no start-up comparison.
- *Data on disk.* Pending cases from `main` record no request; they are listed once at boot and on the lifecycle route, and a deliberate re-proposal opens the next generation. Tested on databases created with `main`'s and `628fd90ac`'s schemas.

**Behaviour changes.** An approval through the decide routes or the headset on an elevation case is now applied. An approval whose draft check fails is recorded and then `failed`, instead of being dropped before recording. The consistency gate's refusal is recorded beside the human's approval and the case is `failed`, not `rejected`. A second supersession of one decision is recorded.

**What remains.** Reversing an applied change, and closing a pending review, are the owner's design questions. A supersession that brings an approval back into force is marked for review, not applied. Whether a roster key must also be a forum admin is policy. The forum's `OK false` answer is another engineer's change. Not run: a live relay, forum, signer, GitHub, or server start.

## Note — 2026-12-21: an independent review — the outcome in force, a branch per case, boot ordering, a way out for old rows

An independent review read the redesign at `723b5d747` and would not merge it until four conditions were met. What the reviews so far found: first, that a write-back approval was recorded as an attributed decision and a second signed decision could reopen a claimed case; then, that the relay path skipped the request binding and a restart reopened closed cases; then, that an unsigned write-back still led to a corpus pull request and that the lifecycle was spread over five writers (answered by the state machine above); and this one, that the redesign's retry route and `failed` state (added with it) let a retry apply an approval the forum had overturned (H1), that every class elevation shared one GitHub branch and every decision elevation another, so a second case overwrote the first's open pull request (H2, older code the new path relied on), that boot reconciliation could fail an application this same process had just started (M1), and that old `approved` rows with no signed approval blocked their subject for ever (M2). Three of the four rounds found defects in the previous round's own fixes; the fourth found two in states and routes added one round earlier. This round therefore adds no state, and writes down for every transition, route and flag it adds or changes its interaction with supersession, retry, re-proposal, boot reconciliation, expiry and the write-back route (commit `e673cf23c`'s message).

**Invariants** (stated in `lifecycle.rs`'s module documentation; asserted after every step of a property test over random event sequences).
- I1. A case is claimed for application only if the outcome in force is an approval from a signed, attributed decision, computed by one SQL statement (`OUTCOME_IN_FORCE_SQL`) that the supersession, the claim, the retry transition and the retry route all read.
- I2. No pull request is requested for a case whose outcome in force is not an approval, on any path; the store is asked again immediately before the request (`confirm_in_force`). Timing around the call itself is open for the owner (register VC-H-0826).
- I3. Each case's pull request is on a branch that belongs to that case alone; no case adopts or overwrites another's branch or pull request.
- I4. Every state has an exit or is deliberately terminal; every terminal state permits re-proposal except `elevated`, a deliberate permanent block (merged into the corpus).
- I5. Nothing at boot fails or alters an application this same process started.

**How each condition is met.**
1. *H1* (`e673cf23c`, client `7f7a147de`). The claim, and so every retry, requires the outcome in force to be an approval; the chain is followed by its links (L2: of two successors of one link the earlier signed is followed, so dating ahead never wins). `failed → superseded` and `applying → superseded` were added (cause `supersession`); a supersession acts by the state it finds (`approved`, `failed`: stopped; `applying`: stopped at the application's next step; `elevating`, `elevated`: pending review; otherwise recorded). For an elevation case "applied" is having entered `elevating`; a decide-route `:summary` write-back no longer counts. The retry route refuses with `approval_superseded` while the approval is not in force; the control centre offers Retry only when the server says the case is retryable and shows why not. Tests: `r4_h1_a_retry_after_a_failed_application_never_applies_an_overturned_approval` and `r4_h1_a_decide_route_approval_superseded_before_its_claim_is_never_applied` (the reviewer's two sequences; both failed on `723b5d747`), and per state `r4_h1_a_supersession_acts_by_the_state_it_finds_the_case_in`.
2. *H2* (`b7b9efd49`). The branch is named from the case id (`ontology/case/<id>`, or a hashed form for ids git refuses or over-long ones); an existing branch is reused only when its tip carries this case's trailer and draft digest, otherwise refused; nothing force-updates a ref; an open pull request is adopted only on this branch at that commit. The mutation service had the same collision (two proposals by one agent) and now names its branch from the proposal id. Tested against a fake GitHub over HTTP with exact call sequences (two cases one after the other; a retry; refusals); the two-case test failed on the old function (one shared branch).
3. *M1* (`e673cf23c`). Both actors refuse to drive until boot reconciliation has finished, and a claim records its process: boot fails only a claim another process took before this one started. Either alone suffices. Tests: `r4_m1_reconciliation_after_a_boot_claim_leaves_the_live_application_alone` (the catch-up scenario; failed on `723b5d747`), `r4_m1_only_a_claim_from_before_this_process_started_is_interrupted`, `r4_m1_no_drive_claims_before_boot_reconciliation_has_finished`. The actor's own message ordering was not run (it needs a relay connection).
4. *M2* (`e673cf23c`). At boot, before any drive: an `approved` elevation case with a recorded `pr_url` moves to `elevating` with it; one with no applicable signed approval moves to `expired` with the reason (re-proposable); an `elevating` case with no pull request recorded moves to `failed` (cause `legacy_reconciliation`). They are listed at boot and on the lifecycle route. `main` tracked a class elevation's pull request only in memory, so for those rows there is no recorded URL to carry; the reason tells the operator to check the corpus repository's old shared branches before re-proposing. Tests on databases built with `main`'s and `7a5624582`'s schemas holding every old status under both prefixes (both failed on `723b5d747` with eight rows stuck).

**Smaller findings.** L1 (`841d050c2`): a case-opening request is re-sent (same event) on a temporary refusal, up to three attempts; after a transport failure the relay is asked for the event by id, and a case is never closed while the relay may hold its request. L2: above. L3 (`b5877b087`): the ADR-2110 probe no longer writes the case tables (it uses an existing pending case through the HTTP routes), and the single-writer scan covers `scripts/`, `crates/` and `migrations/` by whole statement, with qualified and quoted names and triggers. L6: a missing journal entry of a case that keeps its request is `decision_request_missing`.

**Open, pending the owner (M3): how case ids are chosen and protected.** The id scheme is not changed here: it interacts with the forum contract and with the owner's open decision on per-agent case-id namespaces (`FORUM-H-0151`; register VC-H-0877). A conflict is now classified and shown distinctly on the lifecycle view.

**What remains.** Reversing an applied change, a supersession that brings an approval back into force, and timing around the pull-request call (register VC-H-0826) stay for a person (pending review). Two VisionClaw processes on one data directory are still not supported. Not run: a live relay, forum, signer, GitHub, server start, or the actors' message ordering.

## Re-verification — 2026-12-21 (`adc4ba296`)

`adc4ba296` removes a needless `mut` from the single-writer scan (`writer_scan.rs`); behaviour is unchanged. The note above holds.

## Note — 2026-12-21: an independent review — unconfirmed requests, reinstated approvals, one successor per decision

An independent review read the answer to the previous one at `ed5a5dcea`. It found the four earlier conditions met and would merge once two more were fixed: F1 (MEDIUM), introduced by the relay retry `841d050c2`, and F2 (LOW). Five rounds running, a fix in this area had opened something beside it, the last one (F1) through a retry added for another finding. This round therefore adds no case state and no route. Each commit message states its interaction with supersession, retry, re-proposal, boot reconciliation, expiry and the open-case budget, and the property test (`lifecycle_properties.rs`) generates each new behaviour and asserts its invariant. Each fix was broken on purpose and the property test failed, shrinking to the reviewer's own sequence where there was one.

**The two conditions.**
1. *F1* (`d3c1d94e5`). A case-opening request the relay could not confirm now leaves its case `pending` with a `request_unconfirmed` marker in the body (not a state). Such a case is bound, so a decision the relay delivers on it is admitted, but it does not count against the open-case budget. Every 600 s cycle (the class-elevation `RunCycle`; a decision-elevation `Maintain` tick) asks the relay for the request by id:
   - "held" confirms it;
   - "not held" re-sends the same signed event from the journal, and `duplicate:` or a store confirms it;
   - a definite refusal closes the case `publish_failed` with the forum's reason;
   - no answer counts one check.

   After six checks (about an hour) the case closes `publish_failed`, saying the relay could not be reached, so the subject may be proposed again. A final transport failure is now unconfirmed even when the lookup said "not held", because the send may still be in flight. Pending cases expire in the running process on the cycle timer by the rule boot uses (`case_application::expire_stale_pending`, shared by both actors). One difference between the two sides' counts of cases remains, for the owner (register VC-H-0829).
2. *F2* (`b3e617641`). A case is applied only while EVERY link of its supersession chain is approval-class (`OutcomeInForce::chain_all_approval`, read by `permits_application`). So a chain that passed through a refusal is never applied, from any state: the reviewer's sequence (approve, claim, a higher role's reject, a re-approval of the reject) stops at `confirm_in_force` (`applying → superseded`), as it already did from `approved` or `failed`. This is the rule this ADR and the module documentation already stated.

**The smaller findings.**
- F3 (`d1788cb06`): VisionClaw no longer relies on the forum to keep one successor for each decision. It refuses a second successor at intake, whatever its date. The refusal is kept with its reason and shown on the lifecycle view (`supersessions_refused`). Siblings an earlier version recorded are ordered by when they were received, never by signed date. How the two sides agree is open for the owner (register VC-H-0620).
- F5 (`b589485d9`): a live claim is judged by the random process id alone, never the clock.
- F6 (`1c2640eda`): the drive gate opens only after a boot reconciliation that succeeded. A failed one is retried after 2 s, doubling to at most 5 minutes. Meanwhile the actor claims, applies and cycles nothing; the relay intake and the merge poll carry on.
- F7 (`5a3044e0c`, client sentence): a failed case whose approval was recorded without its signed event is not retryable (`approval_not_readmittable`, "re-propose the subject"); the store's retry agrees.
- F8 (`a598c6fbd`): a legacy `applying` row with no signed approval is moved `applying → expired` under `legacy_reconciliation`, not logged as a supersession. This is the one new transition-table row.
- F11 (`a79725220`): every call of the GitHub pull-request service has a 30 s request and 10 s connect timeout, the repository's existing 30 s convention for GitHub. A timeout fails the application with that reason.

## Open for the owner to accept or not — 2026-12-21

The following are NOT changed by this round. They are written here so that a person accepts them knowingly, or asks for them to be changed. They restate an independent review's "residual risks a human should accept knowingly", with the items it left informational.

- **Which successor of a decision stands** (F3). VisionClaw and the forum each choose one, and could choose differently. Open: how the two agree. The owner decides, for both repositories (register VC-H-0620).
- **What `elevated` proves** (F4). It records that the pull request was merged. Open: whether it should also state that the merged content is the approved draft. The owner decides (register VC-H-0122).
- **How a case recognises its own pull-request branch.** Open: accept the present check, or strengthen it. The owner decides (register VC-H-0634).
- **A second process on one data directory is unsupported and undetected.** A later process fails the earlier one's in-flight claims at its boot (since F5, whatever their time), and the earlier one's `mark_elevating` then finds the case moved.
- **Rules that depend on the clock.** An interrupted case is no longer affected; some rules remain. Open: accept them, or change them. The owner decides (register VC-H-0334).
- **How case ids are chosen and protected** (M3). Open: accept the present scheme, which reports a conflict, or change it. The owner decides (register VC-H-0877).
- **Timing around the pull-request call** (I2 and I5). A supersession that arrives then is recorded for review. Open: accept, or change it. The owner decides (register VC-H-0826).
- **What an overturned approval leaves behind** (F9). Open: accept it, or ask for a change. The owner decides (register VC-H-0958).
- **How retry and re-proposal are ordered** (F10). Open: accept it, or ask for a change. The owner decides (register VC-H-0131).
- **A case whose pull request or repository no longer exists.** Open: what should become of it (it predates this branch). The owner decides.

**Nobody has run this against a live relay, forum, signer or GitHub, nor started the server with these actors.** Everything above rests on source reading, library unit tests and the property test, a SQL replay by the reviewer, and, for F3, a reading of the forum's committed source. The actors' timers and message order were not run under Actix.

### Restated, first time — 2026-12-21

An independent review (the note below) lists the residual risks a human must accept knowingly. Restated here, with what this round changed:

- **Cases the two sides count differently (new).** The forum can show a case VisionClaw has closed. Since this round the closure publishes a receipt when the relay is reachable, and the budget limits how many there can be. Open: accept, or ask for a change. The owner decides (register VC-H-0829).
- **Which successor of a decision stands.** Still open as above. Since this round a difference can only fail safe: successors that disagree in class are never applied here.
- **What `elevated` proves** (F4): open as above.
- **How a case recognises its own branch**: open as above.
- **A second process** on one data directory is unsupported and undetected.
- **Rules that depend on the clock** remain open as above; the bound on an unconfirmed request is now measured in time as well.
- **How case ids are chosen and protected** (M3): open as above.
- **Timing around the pull-request call** (I2 and I5): open as above.
- **F9 and F10** stand as an independent review described them.
- **A case whose pull request no longer exists**: open as above.
- **Nobody has run this against a live relay, forum, signer or GitHub, nor started the server with these actors.**

### Restated, second time — 2026-12-21

An independent review (the note at the end of this record) left these open. The owner asked on 2026-12-21 for open choices to be parked here and the round wrapped; items not begun in this round are listed with their options.

- **Item 10.4, older refused successors (not fixed).** Cases stored by one short range of earlier versions can carry the wrong reason; nothing is applied wrongly. Options: (a) move such cases to `superseded` with the right reason at start-up (recommended); (b) leave them. The owner decides (register VC-H-0782).
- **Item 10.3, whether the open-case limit is strict (wording not yet corrected).** The N1 note above and the code comments call it an upper bound; it is a limit per cycle or request, not a strict total. Options: (a) correct the wording only; (b) make it strict, which changes behaviour, including whether spoken requests count. The owner decides (register VC-H-0779).
- **Item 10.5 informational items (not done).** Two small clean-ups in decision handling, with no effect on what is applied (register VC-H-0302). The stale doc comment on the drive gate IS corrected in `3fd54f7dd`.
- **Property test (not extended).** The review asked for the new boot sequence and legacy refused siblings to be generated, and for the sibling oracle (`independent_permits` / `chain_has_refusal`, which restate the `second_successor:` rule) to be replaced by one computed from the raw rows (every received successor of any node of the case's tree, approval-class by the model's own literal). Not begun.
- **The merged-content check (F4; not started).** Open as above. The recommendation, under the owner's general instruction of 2026-12-21, was to compare the merged content with the approved draft and to mark a difference for review. The owner has not chosen this in their own words. Options: (a) build it as recommended; (b) accept that `elevated` means "merged" and a human reviews the merged diff; (c) a new state for "merged but differs" (rejected so far by the no-new-state rule).
- **The forum dependency.** These conclusions rest on a forum branch that was not merged when this was written (`fix/estate-audit-2026-12-20`). It should go live before or with this one.
- **A relay that cannot be read at boot now holds the gate shut (new, by design).** Until the catch-up completes, nothing is claimed or applied and the cycle does not run, retried with the existing back-off for as long as it takes. If the cursor's own event is deleted from the relay while older history is held, the catch-up stands with a warning; if the relay drops history back past the cursor, the gate stays shut until an operator intervenes (there is no route to reset the cursor). Options: accept, or add an operator action (a route, which this round did not add).
- The residual risks restated the first time stand unchanged.

### Restated, third time — 2026-12-21

An independent review led to the redesign in the note below (point-of-use confirmation). What a person should accept knowingly, or ask to change:

- **Applying now depends on the forum's API** (`FORUM_API_URL`). While it cannot be read, approved cases wait (each `failed` with `forum_unconfirmed:`, retried with a back-off, STUCK after 24 hours for a person). Options: accept; or shorten or lengthen the 24-hour bound.
- **The forum is the system of record** by the estate's contract, and VisionClaw relies on what it serves. Open: accept, or ask for a change. The owner decides (register VC-H-0139).
- **A decide-route approval the forum refused to store is never applied** until the forum holds it (an independent review's divergence now fails closed). There is no re-forward route; options: accept (re-propose, or have the approver publish to the forum), or add a re-forward action.
- **A case the forum reopened** (more than one first-order decision on the case) is not applied here.
- **Timing around the pull-request call**: narrower than before; a supersession that arrives then is marked `pending-review` by the merge poll. Open as above.
- **The first deployment needs the forum's migration `0021` and an auth worker that serves `signed_event`**; rows written before it carry no signed event and are verified from the relay or not at all.
- The items restated the second time stand, except: "A relay that cannot be read at boot now holds the gate shut" is withdrawn (the gate no longer waits for the relay), and the recovery item 12.1 described is no longer needed.

### Note — 2026-12-22: wording of this section, what has closed since, and what is open

**Wording.** On 2026-12-22 the items above that are still open, and the places in the other notes that repeat them, were reworded. The current text describes open items by area and says who decides. The earlier wording remains in this repository's history, and the working detail is held privately by the maintainers. The options and recommendations are the same.

**Closed since.**
- A second process on one data directory: start-up now takes the operating system's lock on `visionclaw-server.lock` in the data directory, and a second server that finds it held exits and says why. This is by design, also between two containers that mount one volume: signatures, sessions and rate limits are kept in one process's memory. No variable turns the refusal into a warning. The estate has one deployment (owner, 2026-12-22), so one server on the volume is the intended state.
- Sockets: every socket route signs its caller in by one check; identity comes from a signature or a live session, never from a header; a signature counts once and for this server, and is bound to the request body only when the signed event carries a `payload` tag; a browser session key cannot log in.
- Role changes on an open socket: a layout write reads the role each time, so an Editor who becomes a Viewer keeps the graph socket as a Viewer and is told why a node does not move. A socket that needs a higher role ends when the caller loses it, except the speech socket: it stays open and refuses each frame, and closing it is later work. A spoken request needs the role its HTTP route needs.
- Client logs need a signed-in user, the MCP relay connects only to a configured address, and only our own proxies may name a client's address.

**Open, for the owner or for later work.**
- A signed write whose event has no `payload` tag is accepted with its body unbound (ADR-2002).
- The speech socket does not close when its user loses the role; it refuses each frame.
- Proxy configuration behind the tunnel: the owner sets `VISIONCLAW_TRUSTED_PROXIES` to the proxy's own address.
- Signed writes to a pod, and creating a pod with a signed request, are refused (401). Both were so before this branch.
- Browser pod notifications connect but deliver nothing, because client and server speak different protocols. This was so before this branch.
- How soon a socket stops sending after a role change: within seconds, not at once.
- What a private presence room promises about confidentiality.
- The browser client opens an analytics socket path that the server does not serve.

## Note — 2026-12-21: an independent review — the budget bounds the forum again, conflicting siblings never apply

An independent review read the answer to the previous one at `459064b4a`. It found the earlier review's two conditions met, and would merge once two more were met: N1 (MEDIUM), opened by the earlier review's F1 fix, and N2 (LOW-MEDIUM); N3 and N4 (LOW) it wanted in the same pass. This round adds no case state, route, setting, timer or message type, and restructures nothing. Each commit message states its interaction with the open-case budget, supersession (live, parked, chain, refused sibling), retry, re-proposal, boot reconciliation, expiry and the unconfirmed marker.

**The two conditions.**
1. *N1* (`270daaa2d`). Unconfirmed cases count against the open-case budget again (`counts_against_budget` is `pending` and bound), so the budget is again an upper bound on the cases the forum can see. The re-check bound is now time AND checks: a case closes at the bound only when 60 minutes have passed since the marker's `since_ms` and it has had at least six relay checks, so a burst of extra cycles cannot close it in minutes and a long outage of VisionClaw itself still asks the relay six times. A re-check that cannot re-send the request (not in the journal under the panel key) asks the relay by id and otherwise counts like an unreachable relay, closing only at the bound with a reason that says so, never as a refusal. A closure at the bound publishes the expiry receipt (kind 31404, the existing path) when the relay is reachable, and is classed `transport` on the lifecycle view. The marker (reason, since, checks) is shown in the case history and on the lifecycle view, and in the control centre's case detail and lifecycle view.
2. *N2* (`ca2681f69`). A supersession refused as a second successor whose action is not approval-class, naming any link on a case's chain, stops the case: `permits_application` is false, `confirm_in_force` stops it, and an `approved` or `failed` case moves to `superseded` saying the forum relayed conflicting supersessions. So the two sides can only disagree in the fail-safe direction, whichever sibling either kept. Parked supersessions settle in the order they were received.

**What "first received" means, path by path** (correcting an earlier note's "it keeps the first it receives", which was not true on the catch-up paths):
- live delivery: the first successor broadcast to the subscription is recorded;
- lag recovery: the re-read window is processed in signed order (`created_at`, then id), so among siblings re-read together the earliest-signed is recorded;
- parked supersessions (received before their decision): settled in received order, which on a cold catch-up is the order the relay returned them.
On every path, siblings that disagree in class are never applied (N2), so the order decides only which of two same-class siblings is recorded. This holds with relays that do and do not store at most one successor per decision, and with events a subscriber already holds.

**N3 and N4.**
- N3 (`24fcd98a8`): a supersession of a legacy `approved` row whose body names a pull request is `pending-review` with no move, so boot still tracks the pull request (`elevating`). A legacy `elevating` row with no pull request whose approval a supersession took out of force before boot goes on `failed → superseded` (the table's row) rather than staying `failed` with a refusal in force. The decision subscription starts only after boot reconciliation has succeeded; decisions signed meanwhile are caught up from the cursor (or, with none yet, from when the process started).
- N4 (`243089764`): the chain flag is trusted only when the path splits into one outcome per link; decision and supersession intake refuse actions outside the contract's vocabulary (`DECISION_ACTIONS`, the forum's `DecisionOutcome::action_str`), as malformed.

**Informational items taken.** One unreadable case body no longer fails every read of its prefix, so boot reconciliation and upkeep continue; the row is skipped, logged at boot and listed on the lifecycle view (`81cca7911`). A closure at the bound is classed `transport` (`270daaa2d`).

**Tests.** The property test and the all-pairs test were extended (`937e89d51`): I1 and the budget are now judged from the raw rows and the model's own record, not the store's own predicates; the marker is a row of the all-pairs test's model; each fix was broken on purpose and the property test failed. The F11 and F6 oracles remain the implementation's own.

**Additions in this round** (for the "add nothing" rule): constant `UNCONFIRMED_WINDOW` (60 min) and the phrase constant `CLOSED_AT_BOUND`; enum variant `RequestCheck::NotResendable`; fields `OutcomeInForce::sibling_conflict` and `RecheckReport::at_bound`; an eighth column `ids` in `OUTCOME_IN_FORCE_SQL`; JSON keys `request_unconfirmed` (case history), `pending_unconfirmed` and `unreadable_cases` (lifecycle view); functions `unconfirmed_marker_of`, `note_unconfirmed_check_at`, `recheck_unconfirmed_at`, `recheck_unsendable`, `check_contract_action`, `unreadable_cases_with_prefix`, `spawn_decision_subscription` (moved code), and private helpers; the test-only `insert_raw_case`; in the client, the `RequestUnconfirmed` type, `parseRequestUnconfirmed`, `requestUnconfirmedText`, the `requestUnconfirmed`, `pendingUnconfirmed` and `unreadableCases` fields, and two sections of the existing lifecycle view. No state, route, setting, timer, message type, table or column.

**Not run:** a live relay, forum, signer or GitHub; a server start; the actors' timers and message order under Actix (so the subscription's new start point and the receipts at the bound are covered by reading, not by a test). The forum was read at `3af16705` on `fix/estate-audit-2026-12-20`, where another change is making the relay store at most one successor per decision; VisionClaw's rule above does not depend on it.

## Note — 2026-12-21: an independent review — missed decisions are caught up before anything is applied

An independent review read the answer to the previous one at `5106db584`. It found N1 to N4 met and would merge once item 10.1 is fixed, with item 10.2's paging in the same change; it wanted item 10.4 in the same pass. The owner then asked for the round to be wrapped at the next stop point, so only item 10.1 and item 10.2 were done.

**Fixed in this range.**
- **Item 10.1, the merge condition: DONE** (`3fd54f7dd`). The decision intake had started in the same turn as the first `Drive` after boot (independent review, N3), so a rejection or supersession signed while the server was down could lose the race to an approved case's application. Now each boot attempt runs the store part, then starts the relay intake and waits for its catch-up: every kind-31403 signed since the cursor (less 600 s; with no cursor, since process start) is read back and run through the existing intake in signed order, to completion. The gate opens, and the first `Drive` and cycle run, only when both succeeded. If the catch-up fails (relay unreachable, a page fails, the read cannot reach the cursor, no case store), the attempt counts as a failed reconciliation: the gate stays shut and the existing back-off (2 s doubling to 5 min) repeats the whole attempt; the operator sees "catch-up of missed decisions FAILED: …" and "boot reconciliation or the catch-up of missed decisions incomplete … trying again in N s" each attempt. Live events arriving during the catch-up are held (the live REQ is sent before the first page) and processed after it. A recorded supersession now also settles parked supersessions at once. No state, route, setting, timer or Actix message was added (a tokio oneshot carries the answer). Tests: `r10_1_the_catch_up_records_a_missed_rejection_before_anything_is_claimed`, `r10_1_a_live_event_during_the_catch_up_is_processed_after_it`, `r10_1_a_supersession_parked_before_its_link_settles_when_the_link_is_recorded`. The full boot sequence before and after, with what happens if a decision, supersession, voice command or relay disconnect lands between each adjacent pair of steps, is in the commit message of `3fd54f7dd`.
- **Item 10.2: DONE** (`3fd54f7dd`). The forum relay returns at most `limit` (500 when absent, clamped to 1000), newest first by `created_at`, without an id tie-break, and has no tag-prefix filter (forum `fix/estate-audit-2026-12-20` at 55d197c9). The catch-up and the lag re-read now page with `until` (inclusive) and recognise events already seen by id; only an empty page ends the read; a full page at one second, more than 200 pages, or a failed page fails it. With a cursor, the read must reach the cursor's own event; if it does not, and the relay holds nothing at or before the cursor's second, the catch-up fails (history dropped). The filter stays kind 31403 with the case prefix applied client-side. Tests: `r10_2_a_rejection_on_the_last_page_is_caught_up` (1 202 events, the rejection on the last page; the same fake shows the old unpaged read misses it), `r10_2_more_events_in_one_second_than_a_page_fails_the_catch_up`, `r10_2_a_page_that_fails_fails_the_catch_up`, `r10_2_a_cursor_the_relay_no_longer_reaches_fails_the_catch_up`, `r10_2_the_real_client_pages_a_websocket_relay_with_the_forums_limit` (nostr-sdk against a websocket relay with the forum's semantics).
- The stale doc comment on `DriveGate::reconciled` (item 10.5) is corrected in the same commit.

**Not fixed in this range:** item 10.4; item 10.3's wording correction; the other item 10.5 items; the property-test extension and the replacement of the sibling oracle; the merged-content check (independent review, F4). Each is listed, with its options, under "Restated, second time" above.

**Not established.** The new tests use API introduced in `3fd54f7dd`, so none was run against `5106db584` (the old ordering lived in the Actix handlers, with no seam). The actors' `Reconcile` handlers were not run under Actix; nothing was run against a live relay, forum, signer or GitHub, nor was the server started.

## Note — 2026-12-21: point-of-use confirmation with the forum (after an independent review)

**Who decided.** On 2026-12-21 the owner said "keep pushing on, follow your own recommendations and re-engineer around the design toward best utility". The redesign below is a recommendation, applied under that general instruction; the owner did not choose it in their own words and may reverse it.

**Why.** Eight review rounds patched one design: VisionClaw subscribed to every kind-31403 on the forum relay, kept a cursor, and tried never to miss one (at boot, during the catch-up, after a reconnect, past a page limit, on a store error). Each round found another hole. An independent review found seven more (item 12.1 to item 12.7), among them that the boot catch-up could lock elevation for ever (item 12.1) and that the design was fail-closed at boot and fail-open after it (item 12.4).

**What replaces it: confirm with the source of truth at the point of use.** Correctness no longer depends on the subscription seeing every event. Immediately before an approved case's pull request is requested (where `confirm_in_force` alone ran before), and so also before a retried case is applied, VisionClaw asks the FORUM about that one case (`case_application::confirm_at_point_of_use`, called by both actors' `apply_case`):

1. **Read.** Every page of the forum's decisions API, `GET /api/governance/decisions?case_id=<case>&limit=200&offset=<n>` (NIP-98 under the panel key; read at nostr-rust-forum `fix/estate-audit-2026-12-20` `c868e0f4`), until a short page; a failed page, or more than 50 pages, is "unknown", never "no rejections". Then, best effort, the relay's 31403s for the case (a `REQ` by `#d`). The API is primary because it is the forum's own record of the whole chain: since forum `0731f75e` it serves each row's full signed event (`signed_event`), and `superseded_by` states which decision is in force; a `#d` read returns only what the relay still stores, and a signer's newer 31403 replaces their older one there.
2. **Verify.** Everything fetched is untrusted. Each row must carry a signed event whose id gives its decision id, whose signature verifies, whose signer is the row's, and whose action has the row's class. A row served with `signed_event: null` (written before `0731f75e`) is taken from the relay's answer by its decision id, or the case is unknown. There must be exactly one first-order decision and at most one successor of each decision, and every row must lie on the chain from it. The first-order decision is admitted through `admit_signed_decision` (roster, binding to the request the case records, action vocabulary, future-skew bound, custodial guard) and must be the approval recorded here; each supersession is admitted through `admit_supersession` against the links before it. The outcome in force is computed HERE, by THE statement (`OUTCOME_IN_FORCE_SQL`) over a private in-memory copy holding exactly the verified links (`lifecycle::outcome_in_force_of_chain`), not taken from the forum. The forum's own statement (`superseded_by`) must name the same chain; any verified 31403 on the relay for the case that the API does not list is a disagreement.
3. **Record.** The verified supersessions are recorded here through the relay intake's own path, so the local view catches up with whatever the subscription missed.
4. **Decide.** The store's `confirm_in_force` runs as before (it may stop the case, `superseded`). The pull request is requested only when the store confirms AND the forum's first-order decision is the approval recorded here AND the outcome in force computed from the forum's links is an approval with every link approval-class AND the forum's statement agrees.

**When the forum cannot confirm a case: per case, fail-closed.** Only that case waits; other cases, the cycle, the routes and the merge poll carry on, and there is no gate on it. The case moves `applying → failed` with a reason beginning `forum_unconfirmed:`, saying why and when it is tried again; `failed` was chosen because it adds no state and no transition (`applying → approved` is not in the table, and the state machine stays as it is). Each drive then moves such a case back to `approved` through the existing retry transition (recorded as `system:forum-confirmation`) once its back-off has run out (1 min, doubling, at most 30 min), and only when the store would accept a retry (an approval still in force, its signed event kept, not re-proposed). After 24 hours of unconfirmed tries in a row, automatic tries stop: the reason says STUCK, and the lifecycle view (`GET /api/broker/cases/lifecycle`, `failed[].forum_unconfirmed`, with `attempts`, `next_at_ms` and `stuck`) shows it for a person, whose retry starts a new run.

**The merge poll** does not need the confirmation (the merge happened). For a pull request still open, it asks the forum: when the VERIFIED outcome in force is no longer an approval, the forum's links are recorded here, which marks the supersession `pending-review` (the existing mark), and a warning names the case.

**The subscription is now a notification.** It still records what it sees and wakes the actor, so the local view is fresh and the common path is fast. Removed or softened, each with the finding it existed for:
- **The boot catch-up as a precondition of the gate** (independent review, item 10.1, built in `3fd54f7dd`): removed. The gate opens after the STORE part of reconciliation alone; the intake starts then and nothing waits for it. A missed rejection is met at the point of use. So a relay outage at boot no longer stops all elevation.
- **The cursor-reach check as a fatal condition** (item 10.2): removed. It existed so that a relay that dropped history could not make a catch-up call itself complete; it was the main cause of item 12.1's permanent lock.
- **The 200-page cap and the one-second tie rule as fatal conditions** (item 10.2): kept as limits on a read, no longer fatal. A read that hits them is logged and nothing else follows.
- **The manual, fail-open recovery item 12.1 described** (editing `acsp_decision_cursor`): no longer needed; nothing can lock now.
- **Kept, best effort:** a paged read from the cursor when the intake starts and again whenever a relay connection comes back after a loss (and after a lag); each fails soft with a log line.

**The review's findings.**
- Item 12.1 (permanent lock modes): closed by design; no lock mode remains (the gate depends only on the store).
- Item 12.2 (events published during the catch-up race the first application): moot; nothing waits for a catch-up, and no equivalent race remains because the decision to apply reads the forum at the point of use, not the intake.
- Item 12.3 (a store failure swallowed): fixed. The intake reports a store failure as such, logs it as an error, keeps the event and records it before the next one, and does not move the cursor while any is kept.
- Item 12.4 (fail-open after boot; the reconnect read unpaged and capped at 500): closed by design; an outage after boot holds the cases it touches, and a reconnect now triggers a paged refresh.
- Item 12.5 (expiry can truncate a read): closed by design for correctness; the API is not subject to NIP-40, and a truncated relay refresh only leaves the local view behind.
- Item 12.6 (a failed lag re-read is silent): logged, and harmless by design.
- Item 12.7 (a rejection of a refused sibling parks for ever and does not block): fixed locally too. A supersession, parked or refused, that names a supersession refused here as a second successor counts as a sibling conflict, so the claim and `confirm_in_force` refuse the case, and parking or refusing it moves an unapplied case to `superseded` saying why; the forum's chain decides at the point of use in any case.

**What it cannot protect against.**
- **A forum that lies consistently** by serving a forged chain is defeated by the signature and roster checks: it cannot make a link VisionClaw admits without a roster key.
- **What applying relies on.** By the estate's own contract the forum is the system of record for governance, and VisionClaw relies on what it serves. Open: accept, or ask for a change. The owner decides (register VC-H-0139).
- **Timing around the pull-request call.** A supersession that arrives then is met by the merge poll (pending review) as before. Open for the owner (register VC-H-0826).
- **Decisions made on VisionClaw's own decide routes that the forum refused to store** (an independent review's divergence): such an approval has no counterpart on the forum, so it is NOT applied; the reason names the failed forward (`forwarding it to the forum did not succeed: …`) and the case waits, then shows as stuck.

**New dependency.** Applying needs the forum's API reachable, at `FORUM_API_URL` (a new setting: the forum's API origin; without it nothing is applied, said at start-up and in every reason). Recording decisions does not need it. The compose files are not changed here (the owner's standing rule); a patch for them waits for the owner.

**Tests.** Against a fake forum serving the decisions API over real HTTP (the NIP-98 header checked with the forum kit's verifier) and the relay over a real websocket, read through the production client: a rejection the subscription never delivered is found and stops the case; an unreachable API holds that case only, and it is applied once the forum answers and the back-off runs out; API and relay both down; the relay down with the API confirming; a forged link; a link signed off the roster; a stated outcome that disagrees with the verified one; `null` signed events (resolved from the relay, or the case waits); a decision on the relay the API omits; a local approval the forum never stored; a forum decision other than the approval recorded here; a reinstated approval; an open pull request overturned on the forum (pending review); paging to the end; the back-off and the stuck state. Item 12.3 and item 12.7 (both orders) are tested in the intake. The property test gained a forum view that can differ from the local one, with the invariant that nothing reaches `elevating` unless the forum's own chain (walked by the model, not by the statement) puts the local approval in force; a pull-request step whose recording of the forum's links fails (`OpenPrUnrecorded`) makes the forum's verdict the only guard. With the verdict disabled on purpose, the root-mismatch test and the property test failed (the latter shrunk to open, approve, a forum-only rejection, claim, pull request); before those two were added, no test failed with it disabled, because recording the forum's links let the store's own check stop every other scenario first. The actors' handlers were not driven under Actix (the actors read their configuration from the process environment, which the parallel test run shares); their calls to the tested function are covered by reading.

**Additions in this round** (for the "add nothing" rule). A setting, `FORUM_API_URL`. A module, `services::acsp::forum_confirmation` (types `ForumDecisionRow`, `DecisionsResponse`, `ForumView`, `AdmittedRoot`, `VerifiedChain`, `ForumAnswer`, `LiveForum`; the crate-internal trait `ForumReader`; functions `decision_id_for_event`, `read_forum_view`, `verify_forum_view`, `judge`, `forward_note`, `ask_forum`; constants `FORUM_API_URL_ENV`, `DECISIONS_PAGE_LIMIT` = 200, `DECISIONS_MAX_PAGES` = 50, `FORUM_REQUEST_TIMEOUT` = 10 s). In `case_application`: `PointOfUse`, `UnconfirmedPlan`, `confirm_at_point_of_use`, `release_unconfirmed(_at)`, `unconfirmed_plan`, `forum_retry_backoff`, `recheck_open_pull_request`, constants `FORUM_UNCONFIRMED`, `FORUM_RETRY_BY`, `FORUM_RETRY_FIRST` = 60 s, `FORUM_RETRY_MAX` = 30 min, `FORUM_RETRY_GIVE_UP` = 24 h. In the client: fields `forum_api` and `http` and `forum()` on `AcspClient`; `refresh` and `Refreshed` (replacing `catch_up` and `CatchUp`), `fetch_filter`, `case_events`, `record_relayed_supersession` and `RelayedSupersession`, the intake's kept events, a `reconnected` input to `pump_decisions`, constants `SUBSCRIBE_RETRY_FIRST` = 5 s and `SUBSCRIBE_RETRY_MAX` = 300 s; two kinds of tokio task (a watcher per relay for reconnects; the subscribe retry). In the store: `ChainLink`, `outcome_in_force_of_chain` (writes only a private in-memory database). On the lifecycle view, `failed[].forum_unconfirmed`. In the property test, events `ForumOnlySupersede`, `ApproveNotForwarded`, `AutoRelease` and `OpenPrUnrecorded`. Removed: `await_catch_up`, `catch_up`, `CatchUp` and the oneshot that carried it. No state, transition, route, Actix message or timer, table, column, or dependency was added (`reqwest` and `nostr_bbs_core::nip98` were already dependencies).

**Not established.** Nobody has run this against a live relay, forum, signer or GitHub, nor started the server with these actors. The forum's API was read at `c868e0f4` on its unmerged branch; it must be deployed with migration `0021` and an auth worker that serves `signed_event` before rows carry their events.

## Note — 2026-12-21: after an independent review — the roster and the forum's authority, the API's trust, and four kinds of failure

**Who decided.** The independent review would merge the point-of-use confirmation on three conditions. What follows meets them. Where the review left a choice open, the choice below is a recommendation, applied under the owner's general instruction of 2026-12-21 ("keep pushing on, follow your own recommendations and re-engineer around the design toward best utility"); the owner did not choose it in their own words and may reverse it.

### Decision (item 16.1): the forum is the system of record for governance, and VisionClaw's roster must sit inside the forum's authority

- **The rule.** For an approval to be applied, every roster key that decides must be a key the forum accepts a kind-31403 from on that case: a forum admin (the static `ADMIN_PUBKEYS` set or the relay's `whitelist.is_admin`), or a `reviewer` an admin has delegated that case to (forum `nip_handlers.rs`, `response_admission`, at `d01eb549`). VisionClaw's roster (`VISIONCLAW_DECISION_APPROVERS`) must therefore be a subset of the forum's admins and delegated reviewers.
- **A forum admin outside the roster can stop a case and cannot cause one to be applied.** A link of the forum's chain signed by a key the roster does not include is not admitted here, so the case is not applied, whatever the link says (even `approve`).
- **This withdraws the open item of an earlier note** ("Whether a roster key must also be a forum admin is policy"): the point-of-use confirmation decided it, and it is now written down.
- **Consequences.** A roster key the forum will not accept never has an approval applied: its approval is recorded here, refused by the forum, and the case stops with the reason "the forum refused to store the approval … of roster key …". A forum admin off the roster has a per-case power of denial. Both are shown, with exactly those words, on `GET /api/broker/cases/lifecycle` (`failed[].reason`, `forum_unconfirmed.class` = `disagreement`, `needs_person`), distinct from an outage, and are not retried by themselves.
- **Alternatives for the owner to choose later.** (a) Admit, without a roster check, a forum-admin supersession that can only make the outcome MORE restrictive (a rejection of an approval), so an admin off the roster can still stop a case but the reason is a decision, not a refusal. (b) Mirror the forum's admin list into VisionClaw's roster (needs a forum route that lists admins, which does not exist; see below). Neither is built.
- **The start-up check.** The forum's NIP-11 document names no admin (`nip11.rs` leaves `pubkey` empty), and no route lists the admins. The nearest are the relay's public `GET /api/check-whitelist?pubkey=` (its `isAdmin` reads the relay's database only, not the static `ADMIN_PUBKEYS`) and the auth worker's `GET /api/governance/roles` (any NIP-98; reviewer roles). At start-up VisionClaw asks both, once, best effort, and WARNS naming each roster key that is neither (`forum_confirmation::roster_coverage`); the warning says that a static admin cannot be seen and that a key may still be delegated per case. When neither answers, the warning says the keys could not be checked.

### Item 16.2: what the API is trusted for, `https://`, and a failed relay cross-read

- **`FORUM_API_URL` must be `https://`**; `http://` is accepted only for a loopback host (`localhost`, `127.0.0.0/8`, `::1`), for tests and local development. It is validated at start-up (`forum_confirmation::forum_api_url`): a missing or refused URL disables applying for the process, said once at ERROR and shown on the lifecycle view (`forum_confirmation.applying_enabled`, `disabled_because`); decisions are still recorded. The process is not stopped: the server does much else.
- **A failed relay cross-read does not stop a case** (availability); the case records "confirmed by API only (the relay was not consulted: …)" as the reason of its `elevating` transition. The API is the forum's own record; what applying relies on is open for the owner (register VC-H-0139).
- **The threat statement of the point-of-use note is corrected.** It described too narrowly what applying relies on. Every link is still verified and admitted here, so none can be forged. The rest is open for the owner (register VC-H-0139).

### Item 16.3 and item 16.4: four kinds of failure, treated differently

| class | what | what follows |
|---|---|---|
| `not-configured` | no or a refused `FORUM_API_URL`; the API answers 401 or 403 (the forum refuses the NIP-98 token: the reason says the clock difference from the answer's `Date` header when it exceeds the forum's 60 s window) or 404 (no decisions route) | applying is disabled process-wide; the drive claims nothing while it stands, so no case moves to `failed` in a loop; a case that met it is held once and never counts towards STUCK; a fault the forum reported is probed with one read a minute and cleared by a good read; held cases are then released by themselves |
| `unreachable` | transport failure, timeout, 5xx, 429; a pre-`0731f75e` row the relay cannot supply | today's back-off (1 min doubling to 30 min) and STUCK after 24 h; a STUCK case is probed (a read only) every 30 min and released when the forum answers, with no retry per case |
| `disagreement` | the forum's VERIFIED chain says the approval is not in force or reinstated, names another first decision, holds a link signed off the roster, holds no decision because it refused the approval, or holds a reopened case | `failed` with "a person must look", logged at ERROR, not retried by itself (a person's retry is allowed, under the retry rules) |
| `invalid-response` | a link that fails signature or binding checks, a malformed or oversized body (over 4 MiB), the forum's stated chain not the verified one, a decision on the relay the API omits, more pages than any case holds, a chain deeper than the store can evaluate | logged at ERROR, counted (`forum_confirmation.invalid_responses`, `last_invalid_response`, `possible_tampering`), retried every 30 min |

The reason of each held case begins `forum_unconfirmed: [<class>]` (a reason written before this round reads as `unreachable`). The merge poll logs a chain that does not verify at WARN and counts it, and warns about an overturned open pull request once, when it is first marked, not every 120 s.

### Item 16.5 to item 16.10

- **Item 16.5.** The relay's disagreement rule counts only a kind-31403 that verifies AND is signed by a roster key or by a key that already signs a link of the API's chain; anything else on the relay for that `d` is logged and ignored, so nobody can deny a case by publishing junk under its id.
- **Item 16.6.** A chain whose walk reaches 4,096 supersessions (`lifecycle::CHAIN_DEPTH_BOUND`, the statement's own bound) is unknown and never permits an application, in the store (`OutcomeInForce::permits_application`, read by the claim, `confirm_in_force` and the retry rules) and in the in-memory copy; the forum's view is refused when it serves more rows than that.
- **Item 16.7.** The merge poll skips a run while one is in flight (a `polling` flag, as `driving` is for the drive); no timer was added.
- **Item 16.9: when a pending case expires.** The rule is accepted for now because it fails safe (nothing is applied that was not confirmed); the cost is an occasional re-proposal. Open: keep it, or ask the forum first. The owner decides (register VC-H-0139).
- **Item 16.10.** Timing around the pull-request call: the statement in the point-of-use note was too narrow; open for the owner (register VC-H-0826). The additions list of that note also omitted these private helpers: `hold`, `record_forum_links`, `unconfirmed_streak`, `wall_ms`, `names_refused_sibling_tx`, `stop_on_conflict_tx`, `watch_reconnects` (named there only as "a watcher"), `deliver_one`, `retained_count`, `signed_action`, `page_url`, and the test helper `ws_relay_shared`; and `forum_confirmation` is a `pub mod`.

### Additions in this round

A module-level type and functions in `services::acsp::forum_confirmation`: `FailureClass`, `ForumFailure`, `ForumHealth` (and `process_health`), `LocalRoot`, `forum_api_url`, `relay_http_origin`, `roster_coverage`, `bounded_body`, constant `FORUM_MAX_BODY_BYTES` (4 MiB); `LiveForum` gains a `health` field and a constructor. In `case_application`: `prepare_drive`, `unconfirmed_class`, `PointOfUse::ProceedApiOnly` and `PointOfUse::note`, `UnconfirmedPlan` gains `class`, `stuck`, `needs_person` and `possible_tampering`, constant `FORUM_CONFIG_PROBE` (60 s); `release_unconfirmed` is removed (the drive calls `prepare_drive`). In the store: `CHAIN_DEPTH_BOUND`, `mark_elevating_noted`, and a test-only `backdate_transitions`. `ApproverRoster::entries`. The handler gains `lifecycle_status_body_with`; the lifecycle view gains a top-level `forum_confirmation` block and `failed[].forum_unconfirmed.{class, stuck, needs_person, possible_tampering}`. Both actors gain a `polling` flag. No state, transition, route, Actix message, timer, table, column, setting or dependency was added.

**Not established.** Nobody has run this against a live relay, forum, signer or GitHub, nor started the server with these actors; the actors' drive and merge poll were read, not run under Actix.

## Note — 2026-12-21: Part A residuals of an independent review

**Who decided.** The independent review found Part A (the response to an earlier one) mergeable and named three residuals. The fixes below are recommendations, applied under the owner's general instruction of 2026-12-21 ("follow your own recommendations and re-engineer around the design toward best utility"); the owner did not choose them in their own words and may reverse them.

- **The start-up roster check no longer warns about what it cannot assess.** The relay's public `GET /api/check-whitelist` reads `whitelist.is_admin` from its database only, so a static `ADMIN_PUBKEYS` admin (the owner's own key, typically) reads "not an admin", and per-case reviewer delegations cannot be read ahead of a case. A roster key the forum's routes do not positively show as an admin or a reviewer is now said ONCE at INFO as "could not be checked", with why; nothing is logged at WARN (at `23a0e07b2` the owner's key was named as "not a forum admin" on every start). `forum_confirmation::roster_coverage`.
- **No redirect is followed from the forum's API.** Both clients (the server's ACSP client and `vault apply`, and `vault verify`'s) are built by `forum_confirmation::forum_http_client` with `redirect::Policy::none()`: an API needs none, and a followed `30x` from the `https` origin to `http://` re-opened the plaintext hop the `https` rule closed. A `30x` from the decisions route or the receipt endpoint is `not-configured`, naming the target, and the target is never asked.
- **An empty answer is its own class, `not-held`.** A forum answering "no decisions" for a case whose approval VisionClaw holds (and whose forward the forum did not refuse) parked the case for ever as a `disagreement` for a person, so a broken or wrong forum could park every case. It is now `not-held`: shown as that on the lifecycle view (`failed[].forum_unconfirmed.class`), never applied, not counted as needing a person or as STUCK, asked again by a read every 30 min, and released by itself when the forum serves a decision on the case. An approval whose forward the forum refused stays a `disagreement` (the item 16.1 decision above): the forum will never hold it.

**Additions.** `FailureClass::NotHeld` (`not-held`); `forum_confirmation::{forum_http_client, forum_http_client_builder}`; the probe key `not-held:<case>`. No route, state, transition, table, setting or dependency.

**Tests.** `a_redirect_from_the_forum_api_is_not_followed`, `an_empty_answer_is_not_held_and_released_when_the_forum_serves_the_decision` (at `23a0e07b2` the class was `disagreement` and the case was never released), `the_start_up_check_names_roster_keys_the_forum_does_not_list` (now "could not be checked").

**Not established.** Nobody has run this against a live relay or forum.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `90bac7b14..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `enrichment_proposals_handler.rs`: the decision broadcast names its audience (ADR-2136); two tests were added. `sqlite_enrichment_repository.rs`: one test was added (ADR-2006); no other line changed. `xr-client`: buttons take their press mode from `XRTheme.press_fire`, five scene buttons carry `action_mode = 0`, and the hand that clicked the radial menu stays claimed until its trigger is released (ADR-2033).

Approver labels and headset signing are untouched. Approve and Deny on the headset now fire on press. The decision holds.

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `src/services/headset_signer.rs`: the relays of a `bunker://` URI or a `nostrconnect://` code come from the caller, and the server opened a connection to whatever they named. `RelayTransport` now refuses a relay unless every address of its host is public (`solid_pod_rs`'s address classes); `FORUM_RELAY_URL` and `NOSTR_RELAY_URL` are exempt. A build without `solid-pod-embed` has no classifier and reaches only those two.

**Behaviour change.** Pairing over a private relay needs that relay to be one of the two configured ones, and a stored pairing over another private relay stops working. **Not covered:** the address is looked up again when the library connects, so a name whose answer changes in between is not caught.

**Not checked clause by clause** (corrected 2026-12-26). `a_relay_at_an_internal_address_is_refused_before_connecting` and the loopback pairing tests pass.

## Note — 2026-12-22: the relay connection is pinned (`2eceab354`)

Governed change in `f812a8301..2eceab354` (branch `feat/visibility-conformance-2026-12-21`): `src/services/headset_signer.rs`, `RelayTransport`. This closes the gap the note above records as "Not covered".

A relay's name is now looked up once, by the check, and the connection is made to the addresses that were checked. `nostr-sdk` accepts a transport of the caller's own (`ClientBuilder::websocket_transport`); `PinnedTransport` opens the TCP connection to those addresses and then does TLS and the websocket handshake with the relay's own URL, so the certificate is still checked against the relay's name. It never looks a name up, on a reconnection either, and refuses a relay it has no checked address for. An operator's relay is connected to in the same way, but may be at any address.

**To maintain:** `async-wsocket` and `tokio-tungstenite` 0.26 are now direct dependencies and must move together with `nostr-sdk`; a mismatch does not compile.

**The decision holds.** `the_connection_goes_to_the_address_that_was_checked` (one lookup for each connection; the pairing timed out before, because the library looked the name up itself), `a_pinned_tls_connection_names_the_relay`, `a_relay_at_an_internal_address_is_refused_before_connecting` and the loopback pairing tests pass. **Not established:** nobody has paired through a live relay with this transport.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/services/headset_signer.rs`: a signer's relay must resolve to public addresses, and the connection goes to the address that was checked.
- `xr-client/scripts/hud.gd`: Approve and Deny need a second press within six seconds (ADR-2033); the two buttons change their text while waiting. No tab, colour, layout or render setting changed.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Note — 2026-12-22: `not-held` is bounded, and narrower

**Who decided.** An independent review, under the owner's general instruction of 2026-12-21. This replaces "not counted as needing a person" in the note above.

- **It asks for a person after 24 h** (`FORUM_RETRY_GIVE_UP`), by the clock, since a case that is only read again adds nothing to its log. `needs_person` is then true on the lifecycle view; the forum is still asked every 30 min and the case is still released when it serves the decision. `next_at_ms` now says when.
- **It means both answers were empty.** A superseding decision served without the first decision it starts from, or an admissible decision the relay holds and the API leaves out, is `invalid-response`. An empty API answer when the relay cannot be asked is `unreachable`.
- **Consequence.** An approval the relay has stored and the API has not yet projected reads `invalid-response` ("possible tampering") for up to 30 min, as a missing later link already did.

**Tests.** `a_decision_not_held_for_a_day_needs_a_person`, `an_omission_is_not_taken_for_not_held`. Nobody has run this against a live relay or forum.

Verified at `3c649bac5`: `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `src/actors/case_application.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/adapters/sqlite_enrichment_repository.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/adapters/sqlite_enrichment_repository/lifecycle.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/adapters/sqlite_enrichment_repository/lifecycle_properties.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/handlers/enrichment_proposals_handler.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.
- `src/services/acsp/forum_confirmation.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Note — 2026-12-22 (second): a forum API behind its relay is `not-yet-consistent`

**Who decided.** The second read of an independent review, under the owner's general instruction of 2026-12-21. This replaces the "Consequence" of the note above, and "a decision on the relay the API omits" in the class table.

- A decision the relay holds and the API does not list was `invalid-response`, shown as possible tampering, although a moment's lag looks the same. It is now its own class, `not-yet-consistent`: held, never applied, asked again every 30 min, not counted as tampering, and needing a person once it has lasted 24 h.
- **What this gives up.** For its first day such a case is called behind, not tampering. It is held all the same.

**Tests.** `an_omission_is_not_taken_for_not_held`, `a_change_is_not_written_over_an_overturned_one`. Nobody has run this against a live relay or forum.

## Re-verification — 2026-12-22 (`527657593`)

Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): `not-yet-consistent` as in the note above, and the subject check of a vault case reads the signed bytes strictly. Who may decide, and how a decision is confirmed, are otherwise unchanged. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features, doc tests included: 694 passed, 0 failed), `cargo test -p vault --features apply` (all passed, 32 of 32 against the built binary) and the server library tests (the failures are the 35 device tests in `utils::unified_gpu_compute` and `actors::gpu`).

## Re-verification — 2026-12-22 (`0d568ff0b`)

The vault follow-ups are merged. Governed changes in `94ec690d8..0d568ff0b`:

- `src/actors/case_application.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `src/handlers/enrichment_proposals_handler.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `src/services/acsp/forum_confirmation.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `a6ef16f33` the workspace's tests gave 4481 passed and 35 failed, the library tests that fail by the same name at `57e2960d6` (no GPU here). `vault` passes with `apply` (450) and with no default features (416), and `vault` with `vault-core` by default (698).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/actors/elevation_actor.rs`: a transcript now names its speaker, a spoken reply goes to that user only, and speech may neither open nor rank a case (`src/services/voice_authority.rs`). The roster, the labels and headset signing are unchanged. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

`headset_signer.rs` gains two tests, that pairing and request tables hold a user's key in one spelling. No code changes. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `0d568ff0b..fc5075037`:

- `client/src/features/control-center/governance/decisionHistory.ts`: comments only.
- `src/actors/case_application.rs`: formatting only; comments only.
- `src/actors/decision_elevation_actor.rs`: formatting only; comments only.
- `src/actors/elevation_actor.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it; comments, and example names in one test, only; formatting only; comments only.
- `src/adapters/sqlite_enrichment_repository.rs`: formatting only; comments only.
- `src/adapters/sqlite_enrichment_repository/lifecycle.rs`: comments, and example names in one test, only; formatting only; comments only.
- `src/adapters/sqlite_enrichment_repository/lifecycle_properties.rs`: formatting only; a test message only; comments only.
- `src/adapters/sqlite_enrichment_repository/writer_scan.rs`: formatting only; comments only.
- `src/config/security_profile.rs`: formatting only; comments only.
- `src/handlers/enrichment_proposals_handler.rs`: formatting only; a test message only; comments only.
- `src/services/acsp/client.rs`: formatting only; comments only.
- `src/services/acsp/forum_confirmation.rs`: comments, and example names in one test, only; formatting only; comments only.
- `src/services/github_pr_service.rs`: formatting only; comments only.
- `src/services/headset_signer.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it; comments, and example names in one test, only; formatting only; comments only.
- `src/services/signed_decision.rs`: formatting only; comments only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`3cfb03d1c`)

The XR branch `revamp/xr-legible-hands` changes governed files:

- `xr-client/scripts/hud.gd`: the case panel grows upwards. Before this, the reasoning line pushed Approve and Deny below the edge of the HUD, where they could be neither seen nor pressed. The rest is rail width and Key, Help and Pins text.

**Not checked clause by clause** (corrected 2026-12-26). The two presses, the reasoning line, the pairing page and the signer states are unchanged.

Checked by reading the change against the Decision, with `cargo test` in `xr-client/rust` (724 passed, 3 ignored) and headless GUT (731 of 740 passed; 6 fail on this machine's fonts, as they do without the change). No headset, real GPU or live server was used, so the acceptance boundary is unchanged.

## Re-verification — 2026-12-23 (`8c2dfb76c`)

`src/handlers/enrichment_proposals_handler.rs`: a write-back holds a lock from its append until its commit mark, so a regeneration cannot erase it. Who may decide, how a decision is verified and how it is labelled are unchanged. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `src/handlers/enrichment_proposals_handler.rs`: the lock described above, and nothing else. Who may decide, and how a decision is verified, are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

`security_profile.rs` gains one flag (ADR-2245). Approver labels and headset signing are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`xr-client/scripts/hud.gd`: help text and hints for bare hands (ADR-2242). Pairing, signing and the second press on Approve and Deny are untouched. The headset's own device key is still only a device key: it must be paired or given a role.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-23 (`e4744face`, review of the bare-hand change)

`hud.gd`: wording of the bare-hand Help rows only. Signing and approval are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite under software GL (806 of 806 passed). No headset was used.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`hud.gd`: a Server… button and the server's name on the Connection page, a "See the room" switch on the Headset page, two Help rows for the thumbstick, and a way to put the connection panel over the pages. Pairing, its page and its message format are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`ac6e13bec`, presence and the access rules together)

`hud.gd` has the bare-hand Help wording and hints (ADR-2242). The signing controls are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading both sides' diffs in the merged tree; the server workspace tests gave 4,674 passed, 0 failed, 162 ignored.

## Re-verified 2026-12-24 (`2a3f96328`, the headset connection on main)

The headset's server panel and certificate checks (ADR-2246) meet main's access rules (ADR-2245) in `security_profile.rs`, which this branch does not change. The signing controls and the approver rules are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: `cargo test` in `xr-client/rust` (798 passed, 3 ignored) and the GUT suite (861 of 864 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`hud.gd`: the Room row of the Session page also names the people at desks. Approving and signing are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (870 passed, 3 pending, of 873). No headset was used.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`hud.gd`: the Headset page gains two voice buttons and a line of text, and the microphone badge serves two uses. The approval path and the signer are untouched, and no spoken command reaches them.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (818 passed, 3 ignored) and the GUT suite headless (900 passed, 3 pending, of 903). No headset was used.

## Re-verified 2026-12-24 (`5c73dea65`, ADR-2263)

`hud.gd`: only the Reset Layout and Unpin All buttons changed; the approval card is now drawn over every node (ADR-2263). Approving and signing logic is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (898 passed, 3 pending, of 901). No headset was used.

## Re-verified 2026-12-24 (`1c09c7041`, review of ADR-2263)

`hud.gd`: Approve and Deny still take two presses, now 0.6 s apart; none counts until the card has been up for 0.8 s, nor while it is out of view or covered; and reasoning written for one case is no longer sent with another. What is sent, pairing and the signer states are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (805 passed, 3 ignored) and the GUT suite headless (933 passed, 3 pending, of 936). No headset was used.

## Re-verified 2026-12-24 (`b1228a888`, merge of ADR-2262 with ADR-2263)

Each side was verified on its own above. In the scripts both changed, the one function touched by both is `_apply_hands_focus`: losing focus now lets go of a held node and stops a recording. The merge adds one rule: no decision counts while the voice card shows.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`hud.gd` lost two variables that were written and never read. The approval page and its signing are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

`hud.gd`: the Mute button works and names what it covers, and the header's microphone badge says when it is on. The signing and decision paths are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`hud.gd`: the Key says "No community" for community 0, and that links lose a little strength as they breathe. The signing and decision paths are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

`hud.gd`: the Key and the Swarm tab have a row and a colour for "No word". The signing and decision paths are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`14e5100e0`, crowd and badges)

`hud.gd`: one more row in the Key. The signing and decision paths are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

The card, its signer states and the reasoning keys have moved from `hud.gd` to `hud_decisions.gd` without a change to what is sent or shown of it. New is Later, which closes the card and decides nothing; the case waits in the Agents list, and a case decided elsewhere leaves it. Another server clears the list.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_decisions.gd` and `test_hud_intervention.gd` pass.

## Re-verified 2026-12-24 (`e6e9cdf85`, the signature setting is strict)

The first start-up check refuses the same variables as the profile check. The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`cde8366c5`, reading the environment)

The cited code holds.

## Re-verified 2026-12-24 (`2faff63d8`, half-written work at sign-out)

`AcspCaseQueue.tsx`: a case with a reason typed but not sent is reported, without its words, as unsaved work when the person signs out. What is shown, signed and sent for a decision is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`bafa13cc0`, unreadable settings are named by their place)

The .env reader, two argument checks and the help of the vault commands changed; no setting has another meaning.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

`hud.gd`: a notice's end is timed by a clock that a test can replace. Who approves and how a decision is signed are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f8e2f39f7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`src/services/github_pr_service.rs` loses `PrOwner::Proposal`, whose only user was `OntologyMutationService`. The elevation branch names are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. `src/services/github_pr_service.rs` has only this branch's removals (ADR-2267). No approval or signing step changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`PrOwner` loses the kind for unsigned proposals, which nothing made. Cases keep their branches; signing is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`hud.gd`: the words of the hint on Fit view. Approvals and signing are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`5f65ac7d8`, both grips in a room, merged with main)

The merge joins two sides that were each verified above: `hud.gd` has only the hint's words, `github_pr_service.rs` only main's removal. No approval or signing step changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`hud.gd`: one line that passes the state of the new Spoken replies switch to its page. No approval or signing step changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`4aa169008`, Every kind of page reads its domain by one rule)

Class pages read the older key source-domain too. A domain is a plain name; anything else counts as not written.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9326305c2`, Restamp the decision records for the seventh bundle)

All seven reviewed branches are in.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`d65fb03f0`, small truths in the headset)

`hud.gd`: two small doors for the Agents page, a line of text under its list and whether that list is open. Approvals and signing are untouched.

## Re-verified 2026-12-25 (`d63370f06`, the size of a room is a setting)

`hud.gd` passes the words of the new Room size row to its page. Approval and signing are untouched.

## Re-verified 2026-12-25 (`1a1d93ddc`, the headset signs its body)

`hud_decisions.gd` signs the decision and the cancel request for their bodies, with the same device key. The intent itself and the server's steps are untouched.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`16cbfaa71`, Eighth bundle: reviewed parts together)

engine-breaks e59177741 and spoken-replies e20b6edd2

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`1f4fa7b12`, Ninth bundle: reviewed parts together)

names-in-every-spelling c1857c582, headset-eight 5b63fba11

## Re-verified 2026-12-25 (`b9c407c9c`, Every SQLite store waits for who writes to its new file)

A file that is not in WAL mode yet, while another connection writes to it, refused the switch at once: SQLite
does not ask the busy handler there, whatever the timeout. Two parts that open a new store together could
meet that. All five stores now set the wait and try the switch again through one helper, for ten seconds at
most. The tests hold the lock from a second connection; without the cure both fail.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`65f22efc1`, Ninth bundle: reviewed parts together)

names c1857c582, headset-eight 5b63fba11, stores-wait-to-open 1daa805e0

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`hud.gd` passes on whether the hierarchy's spheres act. Signing is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `hud.gd`: one side passes on whether Spheres act, the other the switch for spoken replies.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b8f6cae05`, fix(client): the corner panels open above the dock)

KPIs, Status, Governance and Headset signer lay on the dock's controls and moved the other chips. All six
now share CornerPanel, one is open per side, and the KPIs say when they could not be loaded.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`f4be20865`, fix(client): a corner panel that gives way keeps what was typed)

From the review of 339843958: the reason for a decision was lost, the left panels covered the settings, and
in a narrow window panel and legend left the screen.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`a16131db8`, fix(client): what the review of the sign-in card found)

The key form stays open when an extension is found late, the texts say what is true, and an extension that does not answer no longer blocks the key.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b40f8c7e8`, fix(store): older databases can be opened by two at once)

Missing columns are looked for and added under the write lock, in one transaction, by one shared function. Two openers of an older KPI or decisions file collided with 'duplicate column name'.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`fc096c60d`, fix(store): a KPI database of the first version opens again)

The schema script made an index on agent_did before the migration added that column. The index is made with the columns now, as in the decisions store.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 15 clauses hold, 2 differ, 0 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

54 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- A paired headset cannot decide with its own key unless that key is an admin or power user: the scope refuses it before the pairing is looked up (`broker_inbox_handler.rs:375`). It errs on the closed side. (VC-HEADSET-DECIDE-SCOPE)
- `GET /api/trace` leaves out the approver's label and the mark that no human signed. The stored rows have both. (VC-TRACE-APPROVER-LABEL)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- D1: roster entries are <key> (human) or <key>:custodial, hex/did:nostr/npub; unknown label, malformed or contradictory entry refuses start-up (`src/services/signed_decision.rs:110-185`, `src/main.rs:256`)
- D2: the label is on the stored row, decide response, broadcast, log line, case history and write-back provenance; an off-roster key carries none (`migrations/sqlite/0008_decision_approver_label.sql`, `src/handlers/enrichment_proposals_handler.rs`)
- D3: the proposal's signer may not decide it; a custodial key may not approve an agent's or custodial key's proposal unless agent-only sign-off is allowed (403 decision_agent_only_signoff) (`src/services/signed_decision.rs`, `enrichment_proposals_handler.rs:1009`)
- D4: agent-only sign-off allowed in development, refused in production; production override needs the acknowledgement; start-up notice; marked no_human_signer; listed at … (`signed_decision.rs`, `src/config/security_profile.rs:316-368`)
- D5 pairing: the signer must report the signed-in human's key; the device proves itself with a code; a device is re-paired only by the same human; only the pairing human unpairs (`src/services/headset_signer.rs:655-694`)
- D5: pairing store in its own file at mode 0600, not encrypted, secure_delete on, no user secret (`src/services/headset_signer.rs:1167-1222`)
- D5 steps 2 to 6: rationale checked first, template event, default 120 s wait, returned event must equal the request and verify, then the common admission; same-device polling (`src/handlers/headset_signer_handler.rs:130-195`, `src/services/headset_signer.rs:69-72`)
- D5: headset panel shows awaiting, signed and applied, refused with reason, timed out (`xr-client/scripts/hud_decisions.gd:339-370`, `xr-client/tests/unit/test_decisions.gd`)
- Cryptography only from the nostr crate 0.43.1 (nip44, nip46); pairing request timeout 110 s under nginx's 120 s (`Cargo.toml:133`, `src/main.rs`)
- One admission for every signed decision, bound to the stored case and request; decide routes refuse supersessions; future-dated decisions refused (`enrichment_proposals_handler.rs:911-1010`, `signed_decision.rs`)
- One durable state machine; claim, stop and retry read the one outcome-in-force statement; a chain through a refusal or with conflicting siblings is never applied; one successor per decision (`src/adapters/sqlite_enrichment_repository/lifecycle.rs`, `lifecycle_properties.rs`)
- Point-of-use confirmation: the forum is asked immediately before the pull request; failures hold only that case, by class, with back-off 1 to 30 min, STUCK after 24 h; no FORUM_API_URL means nothing … (`src/actors/case_application.rs:601-614`, `src/services/acsp/forum_confirmation.rs`)
- Each case has its own pull-request branch, reused only when it carries that case's draft (`src/services/github_pr_service.rs:88-101`)
- POST /api/ontology/derived refuses decision predicates, wasGeneratedBy, ownerDid and decision subjects; the write-back route refuses elevation cases (`src/handlers/ontology_derived_handler.rs:40-66`, `src/handlers/ingest_writeback_handler.rs:201-211`)
- Custodial and no-human decisions are not counted as human review in the KPIs (originally listed as not done) (`src/services/kpi_compute.rs:60-62`)

## Decisions and backups, 2026-12-26 at `3adb41e66`

The second point under **Differs** is settled: a decision in `GET /api/trace` carries `approver_label` and `no_human_signer` (VC-TRACE-APPROVER-LABEL). A decision without a known approver has no label. The clauses that rest on the two changed files were read again. D2: the stored row, the answer, the broadcast and the write-back are untouched. D3 and the single admission: untouched; `is_human_outcome` only asks a rationale of two more verbs. They hold. The first point stands.

## After the review, 2026-12-26 at `8d64f72a5`

The review found the new trace field saying `false` where nobody signed at all, which reads as if a human had. `no_human_signer` keeps the meaning of clause **Marking** (a custodial key approved a proposal no human signed) and is left out of the trace where the decision itself is unsigned; `attributed=false` says that. The clauses hold.

## Elevations declare a risk tier, 2026-12-26 at `163c0f5f8`

The two elevation actors changed in one field: the request they raise, and its case row, declare a risk tier (ADR-2110). Who may approve, the label, the marking and the single admission did not change. The clauses hold.

## Who is answerable for a draft, 2026-12-26 at `f14d41e59`

`elevation_actor.rs`: a drafted page names the server's own key as answerable for the draft. That is authorship, not approval: `verified` is not written, the label and the marking of who approved are as they were, and the server's key gains no right. The clauses hold.

## One poll, and two points of the vault review, 2026-12-26 at `3014b05ef`

The poll of open pull requests is one function for both actors (`src/actors/pull_request_poll.rs`). It does what each copy did: it needs no confirmation for a merge, asks the forum again about a pull request that is still open, marks an outcome that is no longer an approval for a person, and never runs twice at once. New: a test drives every state of a pull request, a failed receipt among them. The clauses hold.

## The poll after its review, 2026-12-26 at `502303799`

The first form of the shared poll read the list of approvers and the time once for a whole run, where each copy read them for each case; it reads them for each case again. A test now holds that the receipt goes out before the store closes the case, and that a case the store could not close is asked about again. `src/services/signed_decision.rs` changed in one comment of a test: elevations declare a tier now. The clauses hold.

## A helper for tests, 2026-12-26 at `5c07a8e91`

`lifecycle.rs` gained a helper compiled for tests only, which makes the store refuse to change one case. The state machine, its transitions and the single writer of the case tables are untouched. The clauses hold.

## Re-verified 2026-12-25 (`d238bd563`, one second press)

`hud_decisions.gd`: Approve and Deny still take two presses, and the second now counts from when its question has been drawn. What is signed and sent is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Note — 2026-12-25: an elevation applies exactly what was signed

The elevation actor publishes the draft an approval was signed for, byte for byte, or nothing. The commit carries the digest of that draft.

- If the draft may not be published as it stands, the case ends as `failed` and is not retried. The approval stays on record. The class is proposed again as a new case, which names the old one (`replaces`) and needs a decision of its own (`close_to_propose_anew`).
- An open case whose text is from an earlier version is closed (`expired`) at boot, before the relay intake starts, and makes room for a new case in the same way.
- While the server cannot judge a draft, the approved case waits: it stays `approved`, or goes back there from `applying`, under the cause `waiting` (`hold_application`), and is tried again once a cycle. As long as it goes on waiting its log does not grow. A supersession stops it as before, and a claim needs the outcome in force as before (I1, I2).
- The case history and the lifecycle view give one general phrase as the reason (`NOT_NOW` in `src/actors/elevation_sight.rs`), and the view says in `nothing_proposed` when no cases are opened at all. `exact_reason` is added for a person who may see everything the draft names. A request that is not sent again has the same phrase.
- The log says less too. The id of a case holds the name of its class, so the log's writer puts a reference in its place (`vc-elev-` and `vc-decelev-` ids; `without_case_names` in `src/utils/log_filter.rs`). A case keeps its reference until the server stops. The words of a decision's reasoning are not logged, at any level, only how many characters there are.

A case that closed only because its request may not be sent again does not keep its class from being proposed again, as a new case.

## Re-verified 2026-12-25 (`103423c7e`, the sight of the elevation actor)

A request that not everybody may see is only looked up at the relay and not sent again. How a decision is signed and admitted did not change.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`2b18d556c`, an approved case can wait)

The new transitions and the text made anew are described in the note of this day; how a decision is signed and admitted did not change.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`659a2720a`, an elevation applies exactly what was signed)

The state table in `lifecycle.rs` has the same twenty moves; closing a case to propose it anew uses two of them. The note on applying exactly what was signed describes the code. Admission, approver labels and headset signing are unchanged.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

The human's own signer (D5) now also signs the card and the intent of a spoken task and the decision on an agent's result, each compared with what was shown after it is signed (ADR-2262, decisions 12 and 14; the dated note above). The routes for cases, their states and their checks are as before. `client.rs` can hand the relay an event once, read stored ones, and ask the forum.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

The person's signer now also signs the card and intent of a spoken task and the decision on an agent's result, each compared with what was asked for (`forum_task.rs`, `forum_result.rs`), and every decision in `hud_decisions.gd` takes the shared second press and signs the hash of its body. In `elevation_actor.rs` an approved case waits or closes if not everybody may see its text; it is still claimed from the store and confirmed with the forum directly before the pull request. The clauses hold.

## Re-verified, 2026-12-26 at `4add2aef4`

`elevation_actor.rs` changes the reason stored for a request that is not sent again, and no longer logs the reasoning of a decision. This makes the note "an elevation applies exactly what was signed" true for such a request too. `decision_elevation_actor.rs` logged the reasoning until this revision; both actors now share one line without it (`log_decision` in `case_application.rs`). D2 holds: the line in the log still has the approver's label. How a decision is signed, admitted and applied did not change. A decision is printed without the words of its reasoning (`RecordedDecision`'s `Debug`).

**Not checked clause by clause.** Checked by reading the diff against the decision.
