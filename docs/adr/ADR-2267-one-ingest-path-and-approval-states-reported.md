---
id: ADR-2267
title: Keep one ingest path and report approval states
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 3cf4f3c1479e4631cad6fa036bf6d04593b52727
verified_paths: [src/services/file_service.rs, src/services/corpus_source/mod.rs, src/services/corpus_source/local.rs, src/handlers/admin_sync_handler.rs, crates/vault-core/src/apply.rs, src/services/proposal_spine.rs, client/src/features/graph/components/NodeDetailPanel.tsx]
owner: jjohare
review_trigger: a second way to build the graph from the corpus, or a proposal that a sync refuse or hide pages by their approval state
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source+test
acceptance_boundary: workspace and client tests, and a debug server on loopback with a synthetic 200-page vault, compared with main; no GitHub corpus, live store, GPU or release build was used
---

# ADR-2267 — Keep one ingest path and report approval states

## Context

The server had several ways to do one job. At start-up an empty store was seeded from a
markdown mirror and its `metadata.json`, whatever their age, beside the corpus sync that reads
the real source. A service that opened ontology pull requests without a signed decision was
built at every start and called by nothing. Several graph queries could only answer with fixed
defaults, and the client asked every two seconds for notices that nothing produces.

An analyst could not see which facts a person had approved: the stamps `vault apply` writes
were checked only by the `vault verify` command.

## Decision

1. **The corpus sync alone builds the graph from the corpus** (`GitHubSyncService` over
   `CorpusSource`). The mirror is a copy for `GET /api/files/get_content/{filename}`; nothing
   builds the graph from it. An empty store stays empty until a sync has run.
2. **No unsigned proposal writer is kept in reserve.** Proposals go through `vault propose`
   (ADR-2116).
3. **A query that nothing can answer is not offered.** Defaults do not stand in for data.
4. **A sync reports approval; it does not enforce it.** Each page the sync admits gets the
   outcome of the offline stamp check on its node, `approval_state`, and the sync's answer
   counts them, `approvals`. No page is refused, hidden or changed by it. If a changed page
   cannot be fetched, its node keeps the state of before until a later sync reads the page.
5. **An approval is shown as a claim.** The check reads no signature, so the state is
   `approval_claimed` and the panel says "approval claimed, not verified". The stamp matches
   the text and binds neither file name nor identity: a copied or renamed page keeps it.
   A stamp that does not match the text gives `approval_mismatch`, "does not match its
   approval stamp". It does not say that the page was ever approved: the stamp may be typed
   by hand or pasted from another page, and a change of line ends is enough.
6. **A held-back page is not counted.** Its state is on its node, under the node's visibility.

### Removed

`BASE` is `b40706b0b`, a commit on main that holds all of these. Read one with
`git show b40706b0b:<path>`; ADR-2238 says how to use an old source.

| Retired feature | Path at BASE | Now |
|---|---|---|
| Unsigned ontology proposals as pull requests | `src/services/ontology_mutation_service.rs`, `PrOwner::Proposal` in `src/services/github_pr_service.rs`, proposal types in `crates/visionclaw-ontology/src/types/ontology_tools.rs` | `vault propose`; `DecisionService` for signed decisions |
| Graph seeded from the markdown mirror, and the scan that rebuilt `metadata.json` | `load_graph_from_files`, `scan_local_files_to_metadata` in `src/services/file_service.rs` | the corpus sync |
| Second GitHub fetch loop, with removal of withdrawn pages from the mirror | `fetch_and_process_files`, `judge_mirrored_copy` in `src/services/file_service.rs` | the corpus sync for the graph; `src/services/markdown_mirror.rs` for the mirror (ADR-2040) |
| Constraint, equilibrium and dirty-node queries, and the port's shortest paths | `src/application/graph/queries.rs`, `src/ports/graph_repository.rs`, `src/adapters/` | the analytics routes for paths; nothing for the rest |
| Client polling for auto-balance notices | `client/src/hooks/useAutoBalanceNotifications.ts` | nothing |

## Consequences

- A stale mirror cannot put old pages into an empty store. Until the first sync ends, a new
  server shows an empty graph.
- A mirror whose fill failed as a whole is tried again at the next start. Before, the seed wrote
  a `metadata.json` that made later starts skip it. If only some pages or a folder failed, the
  list holds the others and passes as complete, so a start does not try those again.
- The server is degraded at start only if the store cannot be read, no longer because the
  mirror directory cannot be written.
- The second fetch loop also held code that removed withdrawn pages from the mirror. It had no
  caller. What becomes of a copy is ADR-2040's rule, carried out after each sync. Whether the
  mirror and its route should stay is the owner's to decide.
- The roster counts as part of the publication rule: when it changes, the next sync reads every
  page again, without clearing the graph. The first sync after this change does so too, which
  gives the pages stored before it their state. A roster that does not load changes nothing.
- A GitHub corpus supplies no roster, so its stamped pages are `unconfirmed`.

## Verification

- `tests/corpus_local_sync.rs`: `a_sync_reports_the_approval_state_of_each_published_page`
  (counts, states, held-back pages neither counted nor visible, an edit noticed at the next
  sync) `a_changed_roster_judges_every_page_again` and
  `a_roster_that_does_not_load_costs_only_the_approval_states`. The states
  themselves: `the_approval_state_is_what_the_offline_check_can_say` in `vault-core`.
- A real start on a synthetic vault of 200 pages, `BASE` and this change: 181 nodes and 408
  edges after the first start, a sync, a restart and another sync, with the same labels at the end.
- A stale page in the mirror, an empty store and a vault that cannot be read: `BASE` put the
  page in the store and the engine (1 node), this change none. Neither served it: the seed
  wrote no `public` key, so the visibility filter hid it.
- One full sync of 10,000 pages, three runs each, alternating, on a loaded machine: `BASE`
  115, 83 and 93 s; this change 91, 88 and 88 s. The check alone takes 0.6 to 0.7 s for the
  10,000 pages.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 9 clauses hold, 1 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- `GET /api/graph/auto-balance-notifications` was deleted on 2026-12-28 (ADR-2238). (VC-EMPTY-ANSWER-ROUTES) **Settled at `7477082b4`.**

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- 1. The corpus sync alone builds the graph from the corpus; nothing builds it from the mirror; an empty store stays empty until a sync (`src/main.rs:614-655`, `github_sync_service.rs:2614`)
- 2. No unsigned proposal writer is kept in reserve; proposals go through vault propose (`src/services/ontology_mutation_service.rs`, `src/services/github_pr_service.rs:59-62`)
- 4. The sync reports approval and does not enforce it: approval_state on each admitted page's node, counts in approvals, no page refused, hidden or changed by it (`src/services/github_sync_service.rs:2517-2521`, `src/handlers/admin_sync_handler.rs:46`)
- 4b. If a changed page cannot be fetched, its node keeps its earlier state until a later sync reads it (`github_sync_service.rs:2567-2571`)
- 5. An approval is shown as a claim: approval_claimed gives 'approval claimed, not verified'; approval_mismatch gives 'does not match its approval stamp' (`crates/vault-core/src/apply.rs:1013-1053`, `client/src/features/graph/components/NodeDetailPanel.tsx:402-408`)
- 5b. The stamp matches the text and binds neither file name nor identity (`apply.rs:934-953`)
- 6. A held-back page is not counted; its state is on its node under the node's visibility (`github_sync_service.rs:2540-2543`, `crates/visionclaw-domain/src/utils/visibility_filter.rs:176-185`)
- Removed table: listed features are gone and readable at BASE b40706b0b (`ontology_mutation_service.rs`, `useAutoBalanceNotifications.ts`)
- Consequence: a roster change makes the next sync read every page again without clearing the graph; a GitHub corpus supplies no roster (`github_sync_service.rs:696-756`, `src/services/corpus_source/mod.rs:155-157`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`9ec74c381`, the owner's answers.** `src/services/proposal_spine.rs` changed in the signature setting only: missing, empty or misspelt now means required (ADR-2274). Clause 2, that no unsigned proposal writer is kept in reserve, was read again: there is still none, and the change points the same way. It holds.

- **`c72761509`, after the review.** `src/services/proposal_spine.rs`: two comments and the line logged at the start speak of recorded decisions only, since proposals do not pass through this check. No code changed. The clauses hold.

- **`6de248a30`, small repairs.** `crates/vault-core/src/apply.rs` gained tests only. The approval states and the one ingest path are unchanged. The clauses hold.

  The two changes of this day, comments in `proposal_spine.rs` and tests in `apply.rs`, met in a merge. Neither touches the other; `verified_commit` names the merge.

- **`e3a1adb8e`, vault follow-ups.** `crates/vault-core/src/apply.rs`: a diff may not add or take away a review (`check_review_entries`), and one that shows the whole page may be made to a page edited by hand, after the check of ADR-2234. `check_latest_stamp` and the approval states reported by the sync are unchanged: they read no history and claim no verification. The clauses hold.

- **`4f0f2d92a`, merged with the small repairs.** The tests of the small repairs and the check of a diff's reviews met in a merge of `apply.rs`. Neither touches the approval states or the ingest path. The clauses hold.
- **`7e3f4b48e`, page names out of the higher log levels (read 2026-12-28).** `file_service.rs` logs page names and paths at debug only. What the mirror fetches and writes is unchanged, and nothing builds the graph from it. The clauses hold.
- **`19027a6b4`, proposals carry no expiry (read on 2026-12-28).** `crates/vault-core/src/apply.rs` changes only the proposals that its example and tests build. The approval states and the one ingest path are unchanged. The clauses hold.
- **`9bb6e66ef`, unreadable files in a listing (read on 2026-12-29).** `local.rs` reports a listing as incomplete when something is there and cannot be looked at. The sync is still the one way into the graph, the roster is read as before, and the approval states did not change. The clauses hold.
- **`6990f052c`, reading off the calling thread (read on 2026-12-29).** `local.rs`: the roster and a page are read as before, on the blocking pool. The one way into the graph and the approval states did not change. The clauses hold.
- **`3cf4f3c14`, what a page rests on (read on 2026-12-30).** `NodeDetailPanel.tsx` gains a section that is off by default (ADR-2283). The words for approval are unchanged, and the new section says nothing about approval. The clauses hold as before.

**Earlier wording.** This entry replaced 10 sections on 2026-12-26; 4 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2267-one-ingest-path-and-approval-states-reported.md`; a pointer elsewhere in this record to a re-verification means that text.
