---
id: ADR-2281
title: Candidate routes are for Editors, and blind until a verdict
date: 2026-12-28
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 9074067124402d460f8476c895272f9f729a87e4
verified_paths: [src/handlers/candidate_caller.rs, src/handlers/candidate_handler.rs, crates/visionclaw-candidate/src/reply.rs, crates/visionclaw-candidate/src/codes.rs, src/middleware/rbac_gate.rs]
relates: [ADR-2002, ADR-2010, ADR-2116, ADR-2127, ADR-2205, ADR-2234, ADR-2236, ADR-2260, ADR-2275, ADR-2279, ADR-2280, ADR-2282]
owner: jjohare
review_trigger: "Agents get an identity delegated by a person, Editors can pair a headset, or a role below Editor is to read candidates."
repo: visionclaw
domain: IDENTITY-authority-chain
evidence_class: source+test
acceptance_boundary: "Tests and an acceptance run at verified_commit, over made-up data. No agent route."
---

# ADR-2281 — Candidate routes are for Editors, and blind until a verdict

## Context
The nearest thing in the product is the approval inbox: `/api/broker/inbox` with a list, a case and a decision. Its shape
is reused. Its gate, replies and socket messages are not: it is for power users, gives totals, shows everything to
everyone it admits, and announces cases to all. An unknown key has the default role, which an operator can set to Editor
(ADR-2010), and a headset signs with its own device key, not with its wearer's.

## Decision
1. **Routes**, in a scope of their own, in place only while ADR-2279 allows it:

   | Route | Who | What |
   |---|---|---|
   | `GET /api/candidates` | Editor | A page of the list, and whether there is more |
   | `GET /api/candidates/{id}` | Editor | One candidate, blind or revealed |
   | `POST /api/candidates/{id}/verdicts` | Editor | `{verdict, basis, revision?, room?}`; answers with the revealed view |
   | `GET /api/candidates/{id}/proposal` | Editor whose latest verdict is "worth pursuing" | A draft for `vault propose` |
   | `DELETE /api/candidates/verdicts/mine` | Whoever has given a verdict, whatever their role is now; an Editor | Erases the caller's own verdicts |
   | `POST /api/candidates/verdicts/erase` | Admin | `{person: <key>}`. Erases that person's verdicts at their request |
   | `POST /api/candidates/runs` | Admin | Loads a bundle |

2. **Who is asking.** NIP-98, or a session key bound to a person (ADR-2205). A paired headset key counts as the human it
   is paired with, before any other check, so one person has one verdict on all devices. It reads, gives and revises. The
   Admin routes and the erasure of one's verdicts need the person's own key or a session key bound to it: a headset that
   asks for one gets 403 `own-key-only`, after the role has been checked.
3. **Role.** The handler asks `RoleStore::get` for a **stored** role of Editor or above. The default role, a power-user
   list, `PRESENCE_ADMIT_ANY_KEY` and development identities do not count. The server's own key, and a key that the corpus
   roster has as something other than a person, are refused whatever their role. If the roles, the pairings or the roster
   cannot be read: 503. **Taking back one's own verdicts asks for no role**: whoever signs with the key they were given
   under may erase them, also after the role has gone and before the first sync since the start.
4. **Writes carry their body's hash.** Every POST here must have the NIP-98 `payload` tag. Elsewhere it is optional.
5. **Blind until one's own verdict.** There are two reply types. `CandidateBlind` has the question, kind, pages, paths,
   passages for and against, what would disprove it, what is missing, and whether the run is synthetic. The kind is
   inside `question`. The blind reply also has `view`, `wording`, page titles and `basis`, a digest over every page and
   passage digest of the evidence.
   `CandidateRevealed` adds method, scores, the simplest method that also finds it, the comparison, novelty, others'
   verdicts and `verdictRemoved`, a yes or no: neither whose, nor when, nor how many. The blind type has no fields for these, so a leak does not compile. The fact that
   others have judged is not shown either. The list is sorted by candidate id, because an order by score would tell the
   score, and it stays in the blind form for everybody.
6. **Verdicts.** `worth-pursuing`, `already-known`, `wrong`, `cannot-tell`. The first is stored as blind and never
   changed. Later ones have `revision: true` and are added beside it. A second blind one gets 409. Each names the `basis`
   it was given on. If a newer run has replaced the evidence meanwhile, nothing is stored, and the 409 carries the
   candidate as it is now, always in the blind form.
7. **In a room.** A verdict given in a room names it. The server takes that only from somebody who is in the room now, at a
   desk or in their paired headset, with a key that the room admits; otherwise 403 `not-in-room`, and nothing is stored. Only
   "given in a room" is stored. No verdict from these routes counts for ADR-2276.
8. **What is left out leaves no sign.** A candidate is sent only if every page in it is public and in the graph now, and
   is not on the record of unpublished pages. The files themselves are read again for every answer, so a page that turned
   private since the last sync is noticed too. The list has no total, gap or placeholder, only `more`; a short page is
   filled up from the next ones. An unknown id, an erased one and a hidden one give the same 404, and so does one of which
   something cannot be read (ADR-2280, point 9). The role is checked first.
9. **Errors.** Whoever may not use the routes gets what the same request gets on a path that does not exist, so a refusal
   does not tell that the feature is on: 404 for a read; for a write 401 without a signature, 403 from a key below the level
   of a writer, as an unknown key is by default, and 404 from any other. The general gate lets any signed caller through to these paths, because a
   paired headset key has no role of its own, and puts its own 403 in the place of an answer in which the routes have let
   nobody in. The same holds for another method or path under `/api/candidates`, whoever asks. (Changed twice on 29 December
   2026: to follow the code, and so that a Viewer's write is no exception.)

   | Status | When |
   |---|---|
   | 401 | An unsigned write, and an unsigned read while public reads are off, from the general gate as on every path; an Editor's POST whose signature does not cover its body |
   | 403 | A write by a key below the level of a writer that the routes do not let in, as on every path; an Editor on a route for Admins; a headset's key where the person's own is needed; not in the room that the verdict names, or no longer on its list |
   | 404 | No person with a stored role of Editor or above; feature off; unknown, erased, hidden or unreadable candidate; other method or path |
   | 409 | Blind verdict already given; a revision without one; `basis` replaced; a draft without "worth pursuing" |
   | 413 | A verdict over 4 KiB, a bundle over 2 MiB |
   | 422 | Body, room, cursor or limit not understood; bundle refused |
   | 429 | More than 120 requests of one person in a minute, from all their devices together. Only after they were let in, so nobody else learns of it |
   | 503 | No sync since the start has yet seen a complete, non-empty corpus and finished its erasure; graph, corpus, roles or store not readable, so that the page check cannot be made; a load while a sync runs |

   A 503 never says which candidate. A refused bundle is answered with a code from a fixed list and, if it could not be
   read, the class of the error with its line and column; nothing of its text.

   **Known tell.** While the roles, the pairings or the roster cannot be read, or the store cannot for an erasure, every
   signed caller gets the 503, which an unknown path does not give. It says nothing about any candidate.

   **No log has an address of these routes.** An identifier in it would outlive the erasure of its question, and a key would
   tell who has judged. The request log leaves them out, a line about a refused signature or a time-out has only
   `/api/candidates`, whatever was asked (`src/utils/log_path.rs`), and the development proxy logs none; the production one
   logs no request at all. The key of a person whose verdicts are erased is in the signed body, never in the address.
10. **No announcements.** Nothing about candidates goes over a socket or the broker events, with one exception: the identifier of
    a question that somebody shows their room (ADR-2282, point 7). The room passes it on only to those whom
    `GET /api/candidates/{id}` would answer without a verdict of theirs. A question that no newest run finds is there only for
    those who have judged it, so passing it on would tell of a verdict; nobody is told of it. The look for this uses the rule of
    the routes and the same kept listing of the corpus (30 s; a room that asks has it renewed from 15 s on, a request does not; one
    that may lack pages serves a request for a moment only, see Verification), reads roles, roster and the pages named
    anew each time, and does its work off the room's thread. A listing that takes longer than somebody waits is finished and kept all the same. Roles, and whether the question is still there with the same evidence, are asked after the
    listing and the files. After a listing that failed, a room has none made for 30 s; a request tries anew each time and answers
    503 while it fails. Clients ask again.
11. **Draft proposal.** The reply has the page concerned, a hypothesis citing a random reference (32 hex digits, kept in
    the candidate's record, the same each time), and an empty change. The server posts nothing. `vault propose --dry-run` works out the
    digest, base and blockers. After an erasure the reference points to nothing.
12. **Agents are left out of this version.** `/api/ontology-agent/read` returns text without location or digest, and an
    agent has no identity delegated by a person. Passages come from the offline run. The reference
    `(page_id or URL, location, content_digest)` and its check exist from the start; a URL that the run holds no copy
    of is shown as "not checked", and the server fetches none. Of one that the run did hold a copy of, the reply says so and
    shows no text, because the server has no copy. An agent route needs its own record.

## Consequences
- An Editor with an unpaired headset key gets the 404 in the headset, so the page is not there, unless an administrator gives that key a role of its
  own. Pairing is for power users today, so the wearer may be unable to fix this alone.
- The server can tell an agent from a person only by the corpus roster. An agent's key that the roster does not know and
  that was given an Editor role passes as a person's. Administrators must not give an agent's
  key an Editor role while the feature is on.
- Someone who erases their verdict has already seen the others'. A new verdict of theirs is not truly blind, and the store
  cannot know, because it no longer knows them.
- Two people learn of each other's verdict only by asking again.
- `PROTOCOL-registry.md` and `IDENTITY-authority-chain.md` change in the same pull request as the routes.

## Verification
Read at `2cd120590` on 29 December 2026: `src/handlers/candidate_caller.rs`, `src/handlers/candidate_handler.rs`,
`src/middleware/rbac_gate.rs` (`serving_candidates`) and the reply types in `crates/visionclaw-candidate/src/reply.rs` and
`codes.rs`. The tests are `tests/candidate_routes.rs` and, for the draft, `crates/vault/tests/candidate_draft.rs`; they were
read or located for this note, not run. The known tell of point 9 was read from the gate;
`scripts/co-analysis-acceptance.sh` prints it as a note and does not fail on it. Points 1, 3,
5, 6, 8, 9, 11 and 12 were brought into line with the code on that day.

Read again at `39ae4268d` on 29 December 2026, after the final review: `candidate_caller.rs`, `candidate_handler.rs`,
`codes.rs` and `rbac_gate.rs`. Points 1, 2, 3, 5 and 9 were changed with the code. `tests/candidate_routes.rs` was run;
it compares every candidate path with an unknown one for each class of caller. `scripts/co-analysis-acceptance.sh` was
run too: it does the same against a real server with request logging on, prints the replies, and fails on a difference.
The known tell named above, a signed Viewer's write, is gone.

Read again at `a0cebbd7d` on 29 December 2026, with rooms built: `candidate_caller.rs`, `candidate_handler.rs` and `codes.rs`.
Points 7, 9 and 10 were changed with the code. That the person must be in the room, and not only on the list of a private
one, was decided while building: a list says who may come, not who is there. `tests/candidate_routes.rs` was run, and
`scripts/co-analysis-acceptance.sh`, which puts two Editors and a Viewer in one room of a real server: the Viewer gets the
same bytes with a question open as without one.

Read again at `6990f052c` on 29 December 2026, after the review of rooms: `candidate_caller.rs` and `candidate_handler.rs`. Who may be told of a
question is still whoever `GET /api/candidates/{id}` would answer without a verdict of theirs; the question is refused early where a
lookup by key is enough, and the rest is worked out off the room's thread (point 10). `tests/candidate_routes.rs` was run. It has the time
that this takes a room with 6,000 pages, and that no line of the log tells of a question that is shown.

Read again at `7ed7f877a` on 29 December 2026, after a second look at rooms: `candidate_handler.rs`. A look went by a question, and by roles, that it had read before it
waited for the corpus; both are asked after that now (point 10). The routes answer as before. The test is
`a_look_that_takes_long_goes_by_what_is_so_at_its_end` in `tests/candidate_routes.rs`; that file was run.

**A listing that may lack pages, 31 December 2026 (point 10).** Since `ea6608948` a request no longer goes for 30 s by a listing made while a
folder could not be read. It has the corpus listed again once that listing is 1 s old, or ten times as old as it took to make if that is longer, and at the
latest after 30 s. Before, a question whose page was back answered 404, and the list was empty, for up to 30 s, also after a complete sync. A
room does as before: it has no listing made for this, and goes by the one that a request got. The answers, who gets them and the limit of
120 requests a minute did not change. `once_a_locked_folder_is_open_again_the_questions_are_back` in `tests/candidate_routes.rs` was seen to
fail without the change. ADR-2280, Verification, has the cause and what the change cannot do.

**Owner decision of 31 December 2026.** This record stays proposed until people have reviewed candidates. The only review of
candidates so far is a screen by language models: "Directional screen by language models. No person judged anything."

**Questions about the selected page, 31 December 2026 (ADR-2282, point 9).** The routes did not change. Each client picks them out of the list it got from
`GET /api/candidates`, which has the pages of each question already. Selecting a page, counting its questions and narrowing the list send nothing here; opening a question and reading
on send what they always sent. The server sees which questions are opened, and could notice that they share a page. The headset now asks for the list once more when a question is not
found, as the desktop did already, to learn whether the role is gone. Who gets a list, and what everybody else gets, is as in this record. Tested with automated tests and simulated clients only: no person and no real headset.

Read again at `907406712` on 1 January 2027: `candidate_handler.rs`. `POST /api/candidates/runs` takes a bundle that is not marked synthetic if the owner's
trial is switched on (ADR-2275), and refuses it as before if not. Who may load, who may read, what a blind reply has and what is left out did not
change, and do not depend on the mark. `in_the_owners_trial_a_real_bundle_is_loaded_and_kept_like_any_other` in `tests/candidate_routes.rs` holds that; that file was run.
