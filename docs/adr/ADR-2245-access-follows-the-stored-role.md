---
id: ADR-2245
title: Access follows the stored role, and unsigned changes to facts are refused
date: 2026-12-23
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 39ae4268ddf75e5c638c3b2c89e7b8c1ab234dcd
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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 7 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- 1. Pinning and unpinning need the Editor role, with no list (`src/handlers/socket_flow_handler/ws_auth.rs:323-366`, `position_updates.rs`)
- 2. Export needs only a signed-in caller and holds what they may read; share and publish stay Editor (`src/middleware/rbac_gate.rs`, `src/handlers/graph_export_handler.rs:144-170`)
- 3. Unsigned fact changes on /api/ontology and /api/ontology/derived answer 403 unsigned_write_disabled unless the variable is 1; queries, validator operations and reloads are not affected (`src/middleware/unsigned_write_switch.rs:64-88`, `src/handlers/api_handler/ontology/mod.rs:1769`)
- 4. An unknown key is a Viewer in development too; the operator names their key in RBAC_OWNER_PUBKEY or POWER_USER_PUBKEYS (`src/services/role_store.rs:297-312`, `docker-compose.unified.yml:158`)
- 5. demo-open and single-tenant accept viewer or editor, multi-user-locked only viewer; demo-open requires PUBLIC_DEMO read-only (`src/config/security_profile.rs:123-157`)
- 6. A read-only demo refuses drags and pins on /wss and the upgrade of the writing sockets; /ws/speech stays open and checks each command (`ws_auth.rs`, `ws_upgrade.rs:81-84`)
- Role table: Viewer reads and exports; Editor also moves, pins, shares, starts agents; Admin and Owner also change settings, decide cases, reload the corpus and grant roles (`src/utils/auth.rs:41-51`, `rbac_gate.rs`)

**Read since, on 2026-12-28 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, two more pins (read on 2026-12-28).** `security_profile.rs` adds checks of `APP_ENV` and the memory cloud's exclusion list to every declared profile. The roles each profile accepts and `demo-open`'s `PUBLIC_DEMO=read-only` are unchanged, so decision 5 holds, as do the others.
- **`19027a6b4`, the retired proposal route (read on 2026-12-28).** `rbac_gate.rs` gains one exception: `POST /api/ontology-agent/propose`, that method and path alone, needs no sign-in, because it only answers 410 (`26f1ba536`). No role in the table gains a write by it. The clauses hold.
- **`9bb6e66ef`, the co-analysis routes (read on 2026-12-29).** `rbac_gate.rs` can now be told that `/api/candidates` is mounted. Only then, and on those paths alone, any signed caller passes the gate, reads and writes alike; the routes' own check asks for a person with a stored Editor role (`candidate_caller.rs`). No role gains a write to the graph, and Viewers are refused there. While that experiment is on, an Editor may also give verdicts and an Admin load a run (ADR-2281, proposed), which the role table does not list. The clauses hold.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `rbac_gate.rs`: while the co-analysis routes are mounted, an answer in which they have let nobody in is replaced by the 403 that the same request gets on any other path, so a Viewer's write there is a 403 again. No role gains a write to the graph. Whoever has given verdicts may erase their own with the key they were given under, also after their stored role has gone (ADR-2281, point 3): that takes back what is theirs and opens nothing. A paired headset's key has none of the Admin routes there. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-23, `6581f3852`.** The REST routes that pinned a node went with the unused `/api/physics` group (ADR-2247), so pinning is on `/wss` only, under the same role rule.

**Earlier wording.** This entry replaced 5 sections on 2026-12-26; 4 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2245-access-follows-the-stored-role.md`; a pointer elsewhere in this record to a re-verification means that text.
