---
id: ADR-2280
title: Candidates have their own store, identifier and erasure
date: 2026-12-28
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
relates: [ADR-2021, ADR-2040, ADR-2069, ADR-2113, ADR-2114, ADR-2269, ADR-2275, ADR-2276, ADR-2279, ADR-2281]
owner: jjohare
review_trigger: "A new kind of candidate, a change to page identity, private or team pages entering a run, or a backup restored over a store with erasures."
repo: visionclaw
domain: DATA-authority-erasure
evidence_class:
acceptance_boundary:
---

# ADR-2280 — Candidates have their own store, identifier and erasure

## Context
ADR-2275 fixes what a candidate record holds and when it is erased. It leaves open the exact identifier, where records
live, who writes them and how an offline run reaches the server. No existing store fits: the enrichment store
(`data/enrichment.sqlite3`) holds approvals that change shared facts and keeps quoted text as the record. Candidates
change nothing, keep no text and must vanish with their pages. The share store (ADR-2269) is the closest model.

## Decision
1. **Identifier.** `urn:visionclaw:candidate:<sha256-12>`, where the last part is the `content_address()` form,
   `sha256-12-` and 12 hex digits. One constructor, `candidate()`, sits in `crates/visionclaw-domain/src/uri.rs` beside
   `execution()`, and `src/uri/mod.rs` re-exports it with `Kind::Candidate`. Only the server mints, when it loads a run.
2. **What is hashed.** The bytes `visionclaw-candidate-v1`, then each field as a 4-byte big-endian length and its UTF-8
   bytes: kind, number of pages, pages, subject. A page is its name as `page_name_from_repo_path` gives it. "Sorted"
   means by bytes. A relation is its declared name after inverses are merged, or `unstated`.

   | Kind | Pages, in order | Subject |
   |---|---|---|
   | (a) `conflicting-evidence` | All pages that hold the claim, sorted, no repeats | The claim key |
   | (b) `missing-step` | First end, proposed step if any, other end | The recorded relation |
   | (c) `missing-link` | Both ends | The relation asked about |
   | (d) `unexpected-link` | Both ends | The recorded relation |
   | (e) `open-chain` | A, B, C | The relation asked about between A and C |

   Ends keep the relation's direction. If it is symmetric or `unstated`, the end that sorts first comes first; B stays
   in the middle. A claim key is subject, relation and object where the claim is a relation, and otherwise the SHA-256
   of the claim in NFC, lower case, with single spaces. Generation and method are never hashed.

   The number of pages is written in decimal digits. A claim key is several fields: `relation`, subject, relation,
   object; or `text` and the 64 hex digits of the digest. A claim's symmetric relation has its ends sorted too. The
   words of a claim are put into NFC, then lower case, then single spaces, and not normalised again. Page names are not
   normalised. `unstated` is allowed only for (c) and (e); a plain wikilink is `explicit_link`.
3. **Collisions.** 12 hex digits are 48 bits. The store also keeps the full SHA-256. A load in which one id stands for
   two different digests is refused.
4. **Store.** `data/candidates.sqlite3`, opened once by the server, which is its only writer
   (`src/adapters/sqlite_candidate_repository.rs`). It holds runs, candidates, pages, passages, findings, verdicts,
   notes of removed verdicts, and proposal references. What a method found is a separate table from the question, so
   that the blind reply cannot select it by accident.
5. **No text.** A passage is `(page, byte range, sha256 of those bytes)` with the digest of its page. Questions,
   counter-evidence and "what would disprove it" are template codes with page names as arguments. Titles and passages
   are read from the present corpus through `CorpusSource` when someone asks, and shown only if the digest matches.
6. **Bundle.** `coanalysis bundle` (in `crates/coanalysis`) writes one JSON file: schema version, corpus generation,
   method and version, seed, source digest, whether it is synthetic, the candidates, and a SHA-256 over the rest. An
   Admin loads it through ADR-2281. That request's NIP-98 signature covers the body, so it is signed by the person who
   loads it and no signature format of our own is needed. Loading is all or nothing, and loading it twice changes
   nothing. The file is `{"digest", "content"}`. The digest is over the text of `content` as it stands in the file, so
   the file is passed on byte for byte. One bundle holds one method.
7. **Checked again on loading.** The server refuses a wrong digest, an unknown schema or kind, or free text. It leaves
   out a candidate if one of its pages is not public now, and tells the Admin only that the load is done. Unknown
   fields are ignored and never stored.
8. **Later runs.** Verdicts carry over while every page and passage digest is the same. Otherwise they are marked `stale`,
   and stay. A candidate that nobody judged and a new run no longer finds is deleted.
9. **Erasure, page.** When a sync finds that a page is withdrawn, private or gone, every candidate naming it is deleted
   with all that hangs on it, in one transaction, with no note, count or log line about it. This runs at the end of
   the sync, beside `settle_withheld`. A page is "gone" only if the listing was complete; an empty graph erases
   nothing. Until the sync has run, the check on every read (ADR-2281) hides the candidate.
10. **Erasure, person.** Their verdicts are deleted. "A verdict was removed" stays, without author or date.
11. **On disk.** `secure_delete` is on and the write-ahead log is truncated after an erasure. A restored backup does not
    bring a page back: the check on every read hides it, and the next complete sync erases it again.
12. **Backup.** The file is an optional member (ADR-2069): copied whenever it exists, and its absence is logged, since a
    server with the feature off has none. Whoever switches it on adds it to `REQUIRED_DBS`: verdicts cannot be rebuilt.

## Consequences
- A renamed page counts as gone: its candidates and their verdicts are erased. A different relation is a new question.
- A backup keeps erased rows until it is rotated out. After a restore, erasures of persons must be repeated by hand.
- Bundle files name pages. They stay outside the repository and are deleted by whoever made them.
- `coanalysis-1` needs none of this: it scores methods and makes no candidate records.
- `IDENTIFIER-taxonomy.md` and `DATA-authority-erasure.md` change in the same pull request as the code.

## Verification
Nothing is built. Read on branch `closing/candidate`: `crates/visionclaw-domain/src/uri.rs`, `src/uri/mod.rs`,
`src/adapters/sqlite_share_repository.rs`, `src/services/github_sync_service.rs`, `scripts/backup-sqlite.sh`. The checks to
come are rows T4 to T11 of the test matrix in `crates/coanalysis/WIRING-PLAN.md`.
