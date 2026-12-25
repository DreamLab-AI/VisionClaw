---
id: ADR-2245
title: Access follows the stored role, and unsigned changes to facts are refused
date: 2026-12-23
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 49e1b7521f534009e64738b59bc2e80177ccd21d
verified_paths: [src/middleware/rbac_gate.rs, src/middleware/unsigned_write_switch.rs, src/settings/auth_extractor.rs, src/config/security_profile.rs, tests/unsigned_write_paths_auth.rs]
relates: [ADR-2006, ADR-2010, ADR-2011, ADR-2027, ADR-2169, ADR-2236]
owner: jjohare
review_trigger: "A caller needs to change facts through the ontology routes; a deployment declares demo-open; a role gains or loses a right."
repo: visionclaw
domain: IDENTITY-authority-chain
evidence_class: source+test
acceptance_boundary: "Unit and route tests cover each rule. Not established: a live server started with the new defaults."
---

# ADR-2245 — Access follows the stored role, and unsigned changes to facts are refused

## Context
Pinning a node asked for a key on an environment list, whatever role an Admin had granted. A Viewer could
read the graph but not take a copy of what they read. Nine ontology routes and the derived-graph routes
changed shared facts on role alone, with no signed decision. The development service made every unknown
key an Editor, and anyone can make a key. Two of the three deployment profiles refused the safer default,
and the profile called read-only did not require the guard that makes it so. The owner approved the
changes below on 2026-12-23.

## Decision
1. **Editors pin.** Pinning and unpinning need the Editor role, as moving a node does. No list is asked.
2. **Viewers export.** `POST /api/graph-export` needs only a signed-in caller, because the file holds what
   that caller may already read. Sharing and publishing stay Editor writes.
3. **Unsigned changes to facts are refused.** The `/api/ontology` routes that change stored facts, and the
   `/api/ontology/derived` writes, answer 403 `unsigned_write_disabled` unless
   `VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES=1`. Queries, the validator's own operations and corpus
   reloads are not affected.
4. **An unknown key is a Viewer in development too.** An operator names their own key in
   `RBAC_OWNER_PUBKEY` or `POWER_USER_PUBKEYS`.
5. **Profiles accept the stricter role.** `demo-open` and `single-tenant` allow `viewer` or `editor`;
   `multi-user-locked` still requires `viewer`. `demo-open` also requires `PUBLIC_DEMO=read-only`.
6. **A read-only demo is read-only on the sockets too.** The guard covers `/api` only, so with the switch on,
   `/wss` refuses every drag and pin whatever the role (`requires: writable_server`), and the sockets that
   write refuse the upgrade. `/ws/speech` stays open and checks each command.

| Role | May |
|---|---|
| Not signed in | Read, where public reads are on |
| Viewer | Read, export |
| Editor | Also move and pin nodes, share, start agents |
| Admin, Owner | Also change settings, decide cases, reload the corpus and grant roles |

## Consequences
A development server with neither variable set lets nobody but the holder of an already granted role write,
until an Owner is named. `RBAC_DEFAULT_ROLE=editor` restores the old behaviour. A release that declares
`demo-open` without the guard no longer starts. Headset rooms are unchanged: they still need a stored role
(ADR-2236), so the default role admits nobody.

## Verification
`tests/unsigned_write_paths_auth.rs` runs the real routes under the real gate: every fact-changing route
refuses an Owner by default, and the reads, queries and reloads beside them do not. Unit tests in
`rbac_gate.rs`, `ws_auth.rs` and `security_profile.rs` cover export, pinning and the profiles.

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The REST routes that pinned a node went with the unused `/api/physics` group (ADR-2247), so pinning is on `/wss` only, under the same role rule.

**The decision holds.** Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`e6e9cdf85`, the signature setting is strict)

The first start-up check refuses the same variables as the profile check. The cited code holds.

**The decision holds.**

## Re-verified 2026-12-24 (`cde8366c5`, reading the environment)

The cited code holds.

**The decision holds.**

## Re-verified 2026-12-24 (`bafa13cc0`, unreadable settings are named by their place)

The .env reader, two argument checks and the help of the vault commands changed; no setting has another meaning.

**The decision holds.**

## Re-verified 2026-12-25 (`49e1b7521`, histories go by the files that gave the class)

The table in `tests/unsigned_write_paths_auth.rs` also has the two routes that query the ontology store: power users only. No access changed.

**The decision holds.** Checked by reading the diff.
