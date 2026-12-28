---
id: ADR-2281
title: Candidate routes are for Editors, and blind until a verdict
date: 2026-12-28
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
relates: [ADR-2002, ADR-2010, ADR-2116, ADR-2127, ADR-2205, ADR-2234, ADR-2236, ADR-2260, ADR-2275, ADR-2279, ADR-2280, ADR-2282]
owner: jjohare
review_trigger: "Agents get an identity delegated by a person, Editors can pair a headset, or a role below Editor is to read candidates."
repo: visionclaw
domain: IDENTITY-authority-chain
evidence_class:
acceptance_boundary:
---

# ADR-2281 — Candidate routes are for Editors, and blind until a verdict

## Context
The nearest thing in the product is the approval inbox: `/api/broker/inbox` with a list, a case and a decision. Its shape
is reused. Its gate, replies and socket messages are not: it is for power users, gives totals, shows everything to
everyone it admits, and announces cases to all. By default an unknown key counts as an Editor (ADR-2010), and a
headset signs with its own device key, not with its wearer's.

## Decision
1. **Routes**, in a scope of their own, in place only while ADR-2279 allows it:

   | Route | Who | What |
   |---|---|---|
   | `GET /api/candidates` | Editor | A page of the list, and whether there is more |
   | `GET /api/candidates/{id}` | Editor | One candidate, blind or revealed |
   | `POST /api/candidates/{id}/verdicts` | Editor | `{verdict, revision, room?}`; answers with the revealed view |
   | `GET /api/candidates/{id}/proposal` | Editor who said "worth pursuing" | A draft for `vault propose` |
   | `DELETE /api/candidates/verdicts/mine` | Editor | Erases the caller's own verdicts |
   | `DELETE /api/candidates/verdicts/{pubkey}` | Admin | Erases a person's verdicts at their request |
   | `POST /api/candidates/runs` | Admin | Loads a bundle |

2. **Who is asking.** NIP-98, or a session key bound to a person (ADR-2205). A paired headset key counts as the human it
   is paired with, before any other check, so one person has one verdict on all devices.
3. **Role.** The handler asks `RoleStore::get` for a **stored** role of Editor or above. The default role, a power-user
   list, `PRESENCE_ADMIT_ANY_KEY` and development identities do not count. If the store cannot be read: 503.
4. **Writes carry their body's hash.** Every POST here must have the NIP-98 `payload` tag. Elsewhere it is optional.
5. **Blind until one's own verdict.** There are two reply types. `CandidateBlind` has the question, kind, pages, paths,
   passages for and against, what would disprove it, what is missing, and whether the run is synthetic. The kind is
   inside `question`. The blind reply also has `view`, `wording` and page titles.
   `CandidateRevealed` adds method, scores, the simplest method that also finds it, the comparison, novelty, others'
   verdicts and notes of removed ones. The blind type has no fields for these, so a leak does not compile. The fact that
   others have judged is not shown either. The list is sorted by id, because an order by score would tell the score.
6. **Verdicts.** `worth-pursuing`, `already-known`, `wrong`, `cannot-tell`. The first is stored as blind and never
   changed. Later ones have `revision: true` and are added beside it. A second blind one gets 409.
7. **In a room.** A verdict given in a room names it. If the room is private, the person must be on its list. Only "given
   in a room" is stored. No verdict from these routes counts for ADR-2276.
8. **What is left out leaves no sign.** A candidate is sent only if every page in it is public and in the graph now, and
   is not on the record of unpublished pages. The list has no total, gap or placeholder; a short page is filled up from
   the next ones. An unknown id, an erased one and a hidden one give the same 404. The role is checked first.
9. **Errors.** 401 not signed; 403 no stored role, or not on the room's list; 404 as in 8, or feature off; 409 blind
   verdict already given; 413 bundle too large; 422 body not understood; 503 graph, corpus or roles not readable.
   A 503 never says which candidate.
10. **No announcements.** Nothing about candidates goes over `/wss` or the broker events. Clients ask again.
11. **Draft proposal.** The reply has the page concerned, a hypothesis citing a random reference (32 hex digits, kept in
    the candidate's record), and an empty change. The server posts nothing. `vault propose --dry-run` works out the
    digest, base and blockers. After an erasure the reference points to nothing.
12. **Agents are left out of this version.** `/api/ontology-agent/read` returns text without location or digest, and an
    agent has no identity delegated by a person. Passages come from the offline run. The reference
    `(page_id or URL, location, content_digest)` and its check exist from the start; a URL that the run holds no copy
    of is shown as "not checked", and the server fetches none. An agent route needs its own record.

## Consequences
- An Editor with an unpaired headset key gets 403 in the headset, unless an administrator gives that key a role of its
  own. Pairing is for power users today, so the wearer may be unable to fix this alone.
- The server cannot tell whether a stored role belongs to a person or an agent. Administrators must not give an agent's
  key an Editor role while the feature is on.
- Someone who erases their verdict has already seen the others'. A new verdict of theirs is not truly blind, and the store
  cannot know, because it no longer knows them.
- Two people learn of each other's verdict only by asking again.
- `PROTOCOL-registry.md` and `IDENTITY-authority-chain.md` change in the same pull request as the routes.

## Verification
Nothing is built. Read on branch `closing/candidate`: `src/handlers/broker_inbox_handler.rs`, `src/middleware/auth.rs`,
`src/middleware/rbac_gate.rs`, `src/services/role_store.rs`, `src/services/headset_signer.rs`,
`src/services/room_admission.rs`. The checks to come are rows T12 to T21 of the test matrix in
`crates/coanalysis/WIRING-PLAN.md`.
