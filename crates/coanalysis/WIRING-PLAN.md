# Co-analysis: wiring plan

How co-analysis is wired into the server, the desktop client and the headset client. Written on 28 December 2026 from the
code of branch `closing/candidate`, which is about to merge. **Nothing here is built, and no test here has been run.**

The decisions are in four proposed records:

| Record | Decides |
|---|---|
| ADR-2279 | Built and tested before a method passes; off by default, and always off in production |
| ADR-2280 | Identifier, store, bundle, erasure |
| ADR-2281 | Routes, who may use them, the blind rule, draft proposals; agents left out |
| ADR-2282 | Desktop panel, headset page, the mark in the scene, the shared room |

This plan adds file paths, reasons, slices, tests, risks, amendments and the questions for the owner.

## 1. The nearest existing feature

It is the approval inbox, end to end:

| Part | Where |
|---|---|
| Server | `src/handlers/broker_inbox_handler.rs`, `src/handlers/enrichment_proposals_handler.rs`, `src/services/broker_events.rs` |
| Store | `src/adapters/sqlite_enrichment_repository.rs` |
| Desktop | `client/src/features/control-center/governance/` (`AcspCaseQueue.tsx`, `brokerCaseQueue.ts`, `useBrokerCaseQueue.ts`), mounted in `client/src/app/MainLayout.tsx` |
| Headset | `xr-client/scripts/hud_decisions.gd`, `hud_agents_pages.gd`, `second_press.gd` |

**The shape fits well:** a list, a card, a decision, signed REST, one SQLite file, a corner panel, a headset card.
**The rules do not fit:**

| Approval inbox | Co-analysis needs |
|---|---|
| Power users | People with a stored Editor role |
| A total and every case | No total, and nothing hinting at what is left out |
| Everything shown at once | Blind until one's own verdict |
| A decision changes shared facts and is signed for the forum | A verdict changes nothing |
| New cases are announced on the socket | No announcements |
| Quoted text is kept as the record | No text; erased with the page |

So the shape is copied, and the store, scope and types are not shared. For storage the closer model is
`src/adapters/sqlite_share_repository.rs`; for a test, `tests/governance_reads_auth.rs`; for one message read by several
programs, `xr-client/rust/src/memory_query.rs` with its fixture.

## 2. Decisions that need more detail than the records give

### 2.1 One small crate for the shared types
`crates/visionclaw-candidate`: kinds, verdicts, template codes, the bytes to be hashed, the bundle, and the blind and
revealed replies. It depends on `serde`, `serde_json`, `sha2` and `thiserror` only, and has the MIT licence, like
`visionclaw-splat`, because the headset client links it. Users:

- the server (workspace member);
- `crates/coanalysis` and `xr-client/rust`, by path, since both are workspaces of their own.

It does **not** mint. `candidate()` is in `crates/visionclaw-domain/src/uri.rs`, too heavy a crate for the headset and not
needed there. A bundle has no ids in it; the server mints on loading. An offline sheet numbers its own items.

### 2.2 Page names
The crate `coanalysis` uses the file stem as a page's id; the server uses `page_name_from_repo_path`, which also decodes
old name forms. S3 makes the bundle command use the server's rule, and a parity test (T5) holds them together. If two
public pages have the same name, no candidate may name it, because the graph has one node for both.

### 2.3 Method without a relation
The simple methods propose a pair and no relation. For these the subject is `unstated`, and the question reads "Is something
missing between A and B?" The same pair with a named relation is another question with another id.

### 2.4 Tables of `data/candidates.sqlite3`

| Table | Holds |
|---|---|
| `runs` | generation, bundle digest, synthetic or not, when loaded |
| `candidates` | id, full SHA-256, kind, subject, template codes, last run that found it |
| `candidate_pages` | candidate, position, page, page digest; index on page, for erasure |
| `passages` | candidate, for or against, page or URL, byte range, digest |
| `findings` | candidate, run, method, version, score, simplest method, comparison, novelty |
| `verdicts` | candidate, person, verdict, blind or revision, given in a room or not, run, when; one blind row per person and candidate |
| `removed_verdicts` | candidate only |
| `proposal_refs` | random reference, candidate |

All but `runs` go with their candidate (`ON DELETE CASCADE`). The blind reply is made by a function that takes no `findings`
and no `verdicts` except the caller's own.

### 2.5 The page check
One service, `src/services/candidate_sight.rs`, answers "may this candidate be shown now?" for every route and for the
room. It uses the graph the server holds, `NodeVisibility` (`visibility_filter.rs`) and the record of unpublished pages.
"Public" means public to everybody, not visible to its owner. No graph, or a graph without pages, is a 503.

Erasure is at the end of a sync in `src/services/github_sync_service.rs`: pages this sync judged not public, and, if the
listing was complete, pages of candidates that are not in it. `settle_withheld` alone is not enough: its "gone" covers
pages already on that record, not a public page that was deleted.

### 2.6 The caller
One extractor, `src/handlers/candidate_caller.rs`: principal from the request, then `human_of(device)` from
`src/services/headset_signer.rs`, then `RoleStore::get`. All routes use it, so the order cannot differ between them. If the
pairing store is there but cannot be read, the answer is 503, not "unpaired".

### 2.7 Reading passages
`src/services/candidate_passages.rs` reads through `CorpusSource` (`page_at`, `fetch_page`), not the Markdown mirror, which
is empty for a local corpus. It compares digests before it sends anything. If the page changed, the reply says "this page
has changed since the run" and sends no passage. Links to pages that are not public are cut as in `visibility_filter.rs`.

### 2.8 What the server never calls
No route, and no part of the store, writes to Oxigraph, builds triples or sends to a socket. T3 checks that every
graph, search, export, ontology and share answer is the same bytes with and without candidates loaded.

### 2.9 Agents
Left out, on purpose (ADR-2281, 12). To do it properly later needs: an identity delegated by a person (NIP-26 is not
wired), passage digests and locations in `/api/ontology-agent/read`, a safe way to check a URL without letting callers make
the server fetch things, and agents' opinions hidden with the other blind fields. The reference type and its check for corpus
pages are built now, so that adding an agent changes no stored format.

## 3. Slices

One pull request each. **Opus** builds what is hard or guards something; **Sonnet** builds what this plan specifies fully.
"Touches" lists existing files only.

| # | Slice | After | New files | Touches | Model |
|---|---|---|---|---|---|
| S0 | Records accepted; amendments of section 6.1 | sprint merge | — | ADR-2275, ADR-2276, `docs/BASELINE-architecture.md`, index | main session |
| S1 | Shared crate, bytes and mint | S0 | `crates/visionclaw-candidate/`, `tests/candidate-vectors.json` | root `Cargo.toml`, `Cargo.lock`, `crates/visionclaw-domain/src/uri.rs`, `src/uri/mod.rs`, `.github/workflows/ci.yml` (`CPU_CRATES`), `docs/IDENTIFIER-taxonomy.md` | Opus |
| S2 | Store, page check, erasure, backup | S1 | `src/adapters/sqlite_candidate_repository.rs`, `src/services/candidate_sight.rs`, `src/services/candidate_erasure.rs` | `src/adapters/mod.rs`, `src/services/mod.rs`, `src/app_state.rs`, `src/services/github_sync_service.rs`, `scripts/backup-sqlite.sh`, `crates/visionclaw-backup/src/run.rs`, `docs/DATA-authority-erasure.md`, `docs/BASELINE-architecture.md` (Stores) | Opus |
| S3 | Bundle command and synthetic bundle | S1 | `crates/coanalysis/src/bundle.rs`, `crates/coanalysis/src/bin/coanalysis.rs`, `tests/fixtures/candidate-bundle.json` | `crates/coanalysis/Cargo.toml`, `Cargo.lock`, `src/lib.rs` | Sonnet |
| S4 | Flag, caller, routes, blind rule, loading | S2, S3 | `src/config/co_analysis.rs`, `src/handlers/candidate_handler.rs`, `src/handlers/candidate_caller.rs`, `src/services/candidate_passages.rs`, `tests/candidate_routes.rs` | `src/config/mod.rs`, `src/handlers/mod.rs`, `src/api_routes.rs`, `src/main.rs`, `docs/PROTOCOL-registry.md`, `docs/IDENTITY-authority-chain.md`, `docs/SECURITY-profiles.md`, `env.example` | Opus |
| S5 | Draft proposal | S4 | `src/services/candidate_proposal.rs` | `candidate_handler.rs`, `docs/PROTOCOL-registry.md` | Sonnet |
| S6 | Desktop panel and types | S4 | `client/src/features/co-analysis/` (`candidate.ts`, `useCandidates.ts`, `candidateStore.ts`, `CandidatePanel.tsx`, `__tests__/`), `tests/candidate-replies.json` | `src/bin/generate_types.rs`, `client/src/app/MainLayout.tsx` | Sonnet |
| S7 | Desktop mark | S6 | `CandidateMark.tsx`, `candidateMarkLayout.ts` | `client/src/features/graph/components/GraphManager.tsx` (one line) | Sonnet |
| S8 | Headset logic | S4 | `xr-client/rust/src/candidate.rs`, `xr-client/rust/tests/candidate_replies.rs` | `xr-client/rust/Cargo.toml`, `Cargo.lock`, `src/lib.rs` | Opus |
| S9 | Headset page and mark | S8 | `xr-client/scripts/hud_candidates.gd`, `candidate_mark.gd`, `xr-client/tests/unit/test_hud_candidates.gd`, `test_candidate_mark.gd` | `hud_ia.gd`, `hud.gd`, `backend_caps.gd`, `graph_scene.gd` (set-up and one forward), `docs/XR-client.md` | Sonnet |
| S10 | Open question in a room | S7, S9 | `tests/room-candidate-parity.json` | `crates/visionclaw-xr-presence/src/participants.rs`, `src/actors/presence_actor.rs`, `src/actors/room_roster.rs`, `src/handlers/socket_flow_handler/desk_seat.rs`, `client/src/features/room-presence/roomStore.ts`, `useRoomLink.ts`, `xr-client/rust/src/presence.rs`, `docs/PROTOCOL-registry.md` | Opus |
| S11 | Across the clients, end to end; writeup | S5, S7, S9 (S10 for its row) | `examples/candidate_server.rs`, `scripts/co-analysis-acceptance.sh`, `client/src/features/co-analysis/__tests__/live.test.ts`, `xr-client/rust/tests/candidate_live.rs` | `CHANGELOG.md` | Opus, and Sonnet for the writeup |

**Order.** S1 first. Then S2 and S3 side by side, then S4. After S4, three lines run side by side: S5; S6 and S7; S8 and S9.
S10 can be dropped without harm to the rest. Every slice leaves the feature off.

**Before the sprint merges**, only new files are safe: the new crate's sources (S1), and S3, which must be agreed with
whoever is working in `crates/coanalysis`.

**A second reader.** S2, S4 and S10 guard hidden pages and the blind rule. Each gets a review by someone other than
its builder, who is given the code and the records and not the builder's conclusions.

### Files that other work is likely to touch

| Risk | Files | Why |
|---|---|---|
| High | `xr-client/scripts/graph_scene.gd`, `src/services/github_sync_service.rs`, `docs/XR-client.md`, `docs/BASELINE-architecture.md` | Changed most often in the sprint; `graph_scene.gd` has over 7,000 lines |
| High | `docs/PROTOCOL-registry.md`, `docs/DATA-authority-erasure.md`, `docs/SECURITY-profiles.md`, `docs/IDENTITY-authority-chain.md` | Each change adds a version and a changelog line at the same place |
| Medium | `src/app_state.rs`, `src/api_routes.rs`, `src/main.rs`, `src/handlers/mod.rs`, `src/services/mod.rs`, `src/uri/mod.rs`, `src/bin/generate_types.rs` | Lists that every feature adds to |
| Medium | `scripts/backup-sqlite.sh`, `crates/visionclaw-backup/`, `xr-client/scripts/hud.gd`, `hud_ia.gd`, `client/src/app/MainLayout.tsx`, `GraphManager.tsx` | Changed in the sprint, or the usual place to mount things |
| Medium | Root `Cargo.toml` and `Cargo.lock`, `CHANGELOG.md`, `docs/adr/README.md` | Regenerate the lock file and the index, never merge them by hand |
| Low | `participants.rs`, `presence_actor.rs`, `room_roster.rs`, `desk_seat.rs` | Changed only by room work |
| Now | `crates/coanalysis/` | Another session is working there |

An environment flag keeps `src/settings/`, the desktop's settings registry, `ia.json` and the settings manifest out of this list.
The first of these changed heavily in the sprint.

## 4. Test matrix

None of these exist yet. "Gate" is the slice that may not merge without it.

| # | Holds | Where | Gate |
|---|---|---|---|
| T1 | Flag unset, `0` or odd text: every route 404, no store file | `src/config/co_analysis.rs`, `tests/candidate_routes.rs` | S4 |
| T2 | Flag on under a production determination: still off, and logged | `src/config/co_analysis.rs` | S4 |
| T3 | Graph, search, export, share and ontology answers are the same bytes with and without candidates | `tests/candidate_routes.rs` | S4 |
| T4 | Id: fixed vectors for kinds (a) to (e); order of symmetric ends; length prefixes keep `ab`+`c` and `a`+`bc` apart; generation and method change nothing | shared crate, `tests/candidate-vectors.json` | S1 |
| T5 | The offline run and the server give one page the same name, old name forms included | `crates/coanalysis/tests/` and `crates/visionclaw-domain`, one fixture | S3 |
| T6 | Same inputs and seed give the same bundle bytes; changed byte, unknown kind and free text are refused | `crates/coanalysis`, repository tests | S3 |
| T7 | Load is all or nothing, repeatable, and refuses two digests under one id | repository tests | S2 |
| T8 | A page made private, withdrawn or deleted: candidate, verdicts, passages and references gone from every table; no log line; a word planted in the row is not in the file or its log afterwards | repository tests, sync test | S2 |
| T9 | Incomplete listing or empty graph erases nothing | sync test | S2 |
| T10 | Unchanged digests keep verdicts; one changed digest marks them `stale`; unjudged and not found again: deleted | repository tests | S2 |
| T11 | Backup copies the file if present and succeeds without it; a restored old copy shows no page that is private now | `crates/visionclaw-integration-tests/tests/backup_posture.rs`, repository tests | S2 |
| T12 | Default role, power-user list, development identity, open rooms, not signed: the same as on an unknown path (ADR-2281, point 9); stored Editor: 200 | `tests/candidate_routes.rs` | S4 |
| T13 | POST without `payload` tag, or with a wrong one, is refused | same | S4 |
| T14 | Blind reply has exactly the allowed keys, and no value of method, score or others' verdicts appears anywhere in it | same, and a key list in the shared crate | S4 |
| T15 | Others' verdicts change nothing in the blind reply or the list: same bytes before and after | same | S4 |
| T16 | Second blind verdict 409, also for two at once; a revision keeps the first | same | S4 |
| T17 | Unknown, erased and hidden: same status, headers and body. The list shows no gap, and pages do not come up short | same | S4 |
| T18 | Page made private after the load and before the next sync: gone at once | same | S4 |
| T19 | Paired headset and desk are one person: a verdict on one reveals on the other, and a second blind one gets 409 | same, with the real pairing store | S4 |
| T20 | Private room: refused if not on the list, in both notations of a key | same | S4 |
| T21 | Draft is not posted; `vault propose --dry-run` accepts it once a change is written; after erasure its reference finds nothing | `src/services/candidate_proposal.rs`, `crates/vault/tests/` | S5 |
| T22 | One file of replies is read by the server's types, Vitest and the gdext crate; an unknown field is ignored, an unknown kind is refused in words | `tests/candidate-replies.json` | S6, S8 |
| T23 | Panel: nothing on 404 or 403; labels shown; first verdict asks once more; hidden parts only after it; keyboard and screen reader | Vitest | S6 |
| T24 | Desktop mark: only the open question; not in edge data, filters, paths or export; not amber, no dashes; cannot be picked | Vitest | S7 |
| T25 | Headset state: blind, sending, revealed, refused, lost connection; an answer for a question no longer open is ignored | gdext tests | S8 |
| T26 | Headset page fits 532 px with the longest names; absent on 404 or 403; two presses for the first verdict, one for a revision; 0.8 s wait | GUT | S9 |
| T27 | Controller and bare hand give the same press | GUT, through the virtual tracker | S9 |
| T28 | Headset mark: right dots for the ends, gap and "?", gone when the question closes or a node is hidden | gdext tests, GUT | S9 |
| T29 | Room: the id reaches Editors who may see it; everybody else gets the same message as if none were open; verdicts never travel | `tests/desk_presence.rs`, presence crate | S10 |
| T30 | Older client and older server work with the new field | presence crate, parity file | S10 |
| T31 | **End to end**, see below | `scripts/co-analysis-acceptance.sh` | S11 |
| T32 | No text in either client or the documents claims better discovery | a word check over the new files, and a reader | S6, S9, S11 |

### The end-to-end check (T31)
1. `coanalysis bundle` makes a bundle from a synthetic vault.
2. `examples/candidate_server.rs` starts the real routes, stores, role check and NIP-98 check on a free port of
   this machine, with that vault and test keys. It refuses to start under a production determination.
3. An Admin key loads the bundle.
4. Person 1 opens a question with the desktop's own modules, under Vitest, and gives a verdict.
5. Person 2 opens the same question with the headset's Rust client. It must be blind, with no sign that person 1 has judged.
6. Person 2 gives a verdict and must now see person 1's. Person 1 asks again and sees person 2's.
7. The same, starting from the headset.
8. A page is made private and a sync runs. Both clients get the 404, and the store holds nothing about it.

In 5 the requests are sent by a small test client, because Godot's `HTTPRequest` needs the engine. T26 covers that binding
with GUT. So one step is not covered in one piece: the real headset scene against a running server.

### What cannot be tested here

| Limit | Needs | Until then |
|---|---|---|
| Whether the page can be read, and the mark judged in stereo | A headset and a person | "built, not confirmed" |
| Real controller and hand input, slipped presses | The same | The virtual tracker only |
| Frame time with the mark over the real graph | A headset and its graphics card | Draw calls counted in GUT |
| The desktop mark as drawn | A browser with a graphics card | Layout tested; one picture taken by hand |
| Server tests on a machine without CUDA | Not checked: the server crate builds with `gpu` by default | Run on a machine with the toolkit |
| GitHub Actions | Switched off for this repository, per `scripts/xr-gate.sh` | Run the gates by hand and keep the output |
| Whether any of it helps discovery | ADR-2276 and ADR-2277 | No claim |

## 5. Risks

| Risk | Held by |
|---|---|
| A hidden page shows through a count, gap, log or error | One page check for all routes; T8, T17, T18, T29 |
| The blind rule leaks through order, a message or a second device | Two reply types; order by id; no announcements; T14, T15, T19 |
| A question is taken for a fact | No graph writes; its own mark; T3, T24, T28 |
| An unproven feature reaches users | ADR-2279, 3 and 4; T1, T2 |
| A method's free text carries page text into the store | Template codes only; T6 |
| A bad listing erases verdicts | Erase "gone" only after a complete listing; T9 |
| A renamed page loses its verdicts | Accepted: keeping them would mean keeping a name that may be hidden |
| Work is thrown away if no method passes | Own files, few shared lines, S10 last |
| Conflicts with the sprint | Start after the merge; small, late changes to shared files |

## 6. Amendments to existing files

Not made here. Those of 6.1 come with S0; the others with the slice named. Each governing document also gets a version bump
and a changelog line, and `verified_commit` where its own rules ask for it. After any change to the records:
`node scripts/adr-index-gen.js docs/adr`.

### 6.1 Records and baseline (S0)

**ADR-2275**, `relates`: add `ADR-2279, ADR-2280, ADR-2281, ADR-2282`.

**ADR-2275**, Decision 5. Replace "An agent may gather passages" with:
> In a later version, under its own record, an agent may gather passages

**ADR-2275**, Decision 4, last point. Replace "before the first run" with:
> before the first candidate is stored

**ADR-2275**, Consequences. Replace the point starting "No product interface is built" with:
> - The interface may be built and tested before a method passes ADR-2276, but stays off by default and is never on in
>   production until one does (owner decision of 28 December 2026, ADR-2279). A provisional pass is not enough. If none
>   passes, this record is rejected and the interface is deleted.

**ADR-2275**, Consequences. Replace the point starting "If a method passes ADR-2276, follow-on ADRs" with:
> - The store, identifier, erasure, routes and interface are settled in ADR-2280 to ADR-2282. If a method passes ADR-2276,
>   follow-on ADRs settle: (i) per-node ownership, session scoping and delegated agent identity for private or team
>   co-analysis; and (ii) federation key custody if cross-node co-analysis is adopted.

**ADR-2276**, Decision, where it says a provisional pass "opens no way to an interface". Replace those words with:
> does not allow the interface of ADR-2279 to be switched on for users

**ADR-2277, ADR-2278**: no change.

**`BASELINE-architecture.md`**, "Proposed (not built): co-analysis". Replace the last paragraph with:
> The interface is built and tested before a method passes ADR-2276, by the owner's decision of 28 December 2026
> ([ADR-2279](adr/ADR-2279-the-co-analysis-interface-is-built-before-a-method-passes-and-stays-off.md)). It is off by
> default and always off in production. Store, identifier and erasure are in ADR-2280, routes and the blind rule in
> ADR-2281, both clients in ADR-2282. Delegated agent identity, private or team pages and key custody between nodes stay
> gated follow-on records.

### 6.2 `IDENTIFIER-taxonomy.md` (S1)
New row in the table of section 1, after `execution`:
> | `candidate` | `urn:visionclaw:candidate:<sha256-12>` | unscoped question about public pages; not a graph node; never sent to anyone who may not see the candidate (ADR-2280) | `candidate()` |

"the seven typed constructors" becomes "the eight typed constructors". The "seven invariants" are something else and stay.
Add below the table:
> `candidate` hashes the versioned, length-prefixed bytes that ADR-2280 sets out: kind, pages and subject, never the
> generation or the method. The store keeps the full SHA-256 and refuses two questions under one id.

### 6.3 `DATA-authority-erasure.md` (S2)
New row in the ownership matrix:
> | Co-analysis candidates and verdicts (ADR-2280; off by default) | The server; an offline run owns nothing once it is loaded | `data/candidates.sqlite3`, `sqlite_candidate_repository.rs`; page names, byte ranges and digests, no text | SQLite transaction commit |

New row in "Text or facts of the page can remain elsewhere":
> | Bundle files of offline co-analysis runs | page names, passage places and digests, no text; kept outside the server and the repository | whoever made the file deletes it |

New paragraph after that table:
> **Candidates (ADR-2280).** At the end of a sync every candidate that names a page that is private, withdrawn or gone is
> deleted with its verdicts, passages and proposal references, without a note, count or log line. "Gone" needs a complete
> listing. Until then the check on every read hides it. A person's verdicts are deleted on request; the note that a verdict
> was removed names nobody. Backups keep both until they are rotated out; after a restore, repeat the persons' erasures.

In the backup paragraph, after "(`liveness`)":
> ; `candidates` is optional too, because a server with co-analysis off has none. Where it is on, name it in
> `REQUIRED_DBS`: verdicts cannot be rebuilt

New invariant:
> A co-analysis candidate is never written to Oxigraph and is sent only while every page in it is public.

### 6.4 `PROTOCOL-registry.md` (S4, S5, S10)
New rows in "REST + WebSocket endpoints and auth":
> | `/api/candidates` | GET | NIP-98 or bound session key; stored role Editor or above | Questions of ADR-2275, sorted by id; `after`, `limit`; `more`, never a total. All `/api/candidates` routes are 404 unless `CO_ANALYSIS_EXPERIMENT` is on, and always in production |
> | `/api/candidates/{id}` | GET | same | `CandidateBlind` until the caller has given a verdict, then `CandidateRevealed`. Unknown, erased and hidden: the same 404 |
> | `/api/candidates/{id}/verdicts` | POST | same, `payload` tag required; private room: on its list | `{verdict, revision, room?}`; second blind verdict 409 |
> | `/api/candidates/{id}/proposal` | GET | same, after own `worth-pursuing` | Draft for `vault propose`; the server posts nothing |
> | `/api/candidates/verdicts/mine` | DELETE | same | Erases the caller's verdicts |
> | `/api/candidates/verdicts/erase` | POST | stored role Admin or above, with their own key | `{person}` in the signed body. Erases a person's verdicts |
> | `/api/candidates/runs` | POST | stored role Admin or above, `payload` tag required | Loads a `coanalysis` bundle; all or nothing, repeatable |

In the table of room messages, for the state and the list of participants (S10):
> optional `candidate`: the question this person has open. Sent on only to receivers with a stored Editor role who may see
> it; otherwise left out without a sign. Verdicts are never in a room message.

New invariant:
> Nothing about candidates is sent on `/wss` or as a broker event, except the optional `candidate` of a room participant.

### 6.5 `IDENTITY-authority-chain.md` (S4)
> **Verdicts on candidates (ADR-2281).** The person is the principal of the request; a paired device key counts as the
> human it is paired with, before the role and blind checks. Only a role stored for that key counts, Editor or above. The
> default role, the power-user list, `PRESENCE_ADMIT_ANY_KEY`, a place on a room's list and development identities do not.
> A verdict is not a signed decision and has no authority over shared facts.

### 6.6 `SECURITY-profiles.md` (S4)
New row in the flag matrix, and the same line in `env.example`:
> | `CO_ANALYSIS_EXPERIMENT` | ADR-2279: co-analysis candidates, an experiment whose methods have not passed | **OFF** (only `1` or `true` opens; ignored, and logged, wherever `production_determination()` says production) | `src/config/co_analysis.rs` |

### 6.7 `XR-client.md` (S9, S10)
In the table of "Menus of the headset", Find becomes "By name · Memory · Query · Questions". Below the table:
> **Questions** (ADR-2282) is there only while the server offers it. It shows a possible gap in the graph as a question,
> blind until the wearer has given a verdict. The first verdict takes two presses, a revision one. The mark is a
> row of dots with a gap and a "?" and is not a link: it cannot be picked and is in no count, filter or path. No headset
> evidence yet.

## 7. Questions only the owner can answer

Each has a default, so work can start on S1 to S3 without an answer. Q1 is needed before S4 and Q2 before S9.

1. **Who counts as a person?** The server cannot tell a person's key from an agent's if both have a stored role. Default:
   administrators must not give agents' keys an Editor role while this is on. The alternative is a mark on the role itself,
   which changes the role store.
2. **May an Editor pair a headset?** Today pairing is for power users, so an Editor's headset gets 403 unless an administrator
   gives its key a role. Default: leave it so. This matters most for testing across the clients.
3. **Which data may the experiment show?** Default: synthetic only, until you say that questions made from the real public
   pages by unproven methods may be shown on a development server, labelled as such.
4. **How long may a backup keep an erased verdict or candidate?** Default: until the normal rotation removes it, with a
   person's erasure repeated by hand after a restore.
5. **If no method passes, is the interface deleted?** ADR-2279 says yes. The other choice is to leave it in, switched off.
6. **Is it right that agents take no live part in this version?** ADR-2275 lets them gather passages. Default: left out
   until a person can delegate an identity to an agent.
7. **May anyone below Editor read candidates?** Default: no. ADR-2275 says only who may give a verdict.
