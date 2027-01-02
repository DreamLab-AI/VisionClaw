---
id: ADR-2280
title: Candidates have their own store, identifier and erasure
date: 2026-12-28
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: ea6608948113996169b20340714545008cf8325d
verified_paths: [crates/visionclaw-candidate/src, src/adapters/sqlite_candidate_repository.rs, src/services/candidate_erasure.rs, src/services/candidate_sight.rs, src/services/candidate_passages.rs, src/services/github_sync_service.rs, scripts/backup-sqlite.sh]
relates: [ADR-2021, ADR-2040, ADR-2069, ADR-2113, ADR-2114, ADR-2269, ADR-2275, ADR-2276, ADR-2279, ADR-2281]
owner: jjohare
review_trigger: "A new kind of candidate, a change to page identity, private or team pages entering a run, or a backup restored over a store with erasures."
repo: visionclaw
domain: DATA-authority-erasure
evidence_class: source
acceptance_boundary: "At verified_commit the changed code was read, and the tests named for that commit under Verification and the acceptance run were run, over made-up data. Only synthetic bundles can be loaded unless the owner's trial of ADR-2275 is switched on. In that informal trial real candidates were loaded and shown to the owner; the erasure of a real one and the restore of a store that holds them were not exercised."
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

   **Which relations are symmetric: confirmed by the owner on 31 December 2026, as built.** The corpus vocabulary marks none
   (ADR-2126), so the shared crate keeps a list (`SYMMETRIC_RELATIONS`, `crates/visionclaw-candidate/src/question.rs`):
   `same-as`, `disjoint-with`, `related-to` and `contrasts-with`. The first three rest on OWL and SKOS; the last has no
   published semantics behind it and rests on the owner's decision. Neither a method nor a bundle can choose otherwise. Changing the list changes the id of
   every question about that relation whose ends are not already in byte order.

   A question that is stored says for itself whether its relation was taken as symmetric, and is read by that. The list
   decides only for what is new: a question that is made, and a bundle that is loaded. So after a change of the list the
   stored questions, their ids and the verdicts on them stay as they were, and a headset with another list than the
   server's can read them. The canonical bytes have no version of the list. One would give every question another id at
   each change, also those that the change is not about, and so lose the link to their verdicts.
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
   the file is passed on byte for byte. One bundle holds one method. A run over several kinds has one name for all that
   took part, such as `KW+conflict-rule+step-rule+unexpected-rule`. A load replaces what the same name found before, so
   a run over other kinds, which has another name, leaves those candidates in place. They stay until a run of that name is
   loaded again or they are erased. The answer to a load is 204 and has no body that could say so. Therefore `coanalysis bundle`
   prints the name it wrote and a warning that candidates under another name stay, and its help says it too.
7. **Checked again on loading.** The server refuses a wrong digest, an unknown schema or kind, or free text. It leaves
   out a candidate that names, anywhere, something that is not a known page, public by the last sync: a page that was not
   public then, or a sentence in the place of a name. Loading asks the graph that the server holds and its record of
   unpublished pages, not the corpus itself. So a candidate that names a page made private since that sync can still be
   stored; every read asks the corpus too (ADR-2281), and the next sync erases it (point 9). What is left out
   is decided before the first write, and the Admin is told only that the load is done. Unknown fields are ignored and never stored. For now only synthetic bundles are taken (ADR-2279, point 7), unless the
   owner's trial is switched on (ADR-2275), and none while a sync runs.

   **Known limit.** A web address and the short machine names (generation, method, version) are checked for their form
   only. An address may have 2,048 visible ASCII characters and a machine name 128 without a space, so either could still
   carry encoded words. The Admin who signs the load answers for them.
8. **Later runs.** A verdict keeps the digests it was given on: of each page the candidate named, and of each copied
   passage of a web page. It is shown as `stale` once one of these has another digest where it was loaded last, by
   whichever method, and stays. Other evidence chosen by another method does not make it stale. A candidate that nobody
   judged and that the latest run of none of its methods finds is deleted. One that was judged is kept, and shown only to
   those who judged it: to others its staying would tell that somebody had. Synthetic and real runs never replace, delete
   or make stale one another's candidates.
9. **Erasure, page.** When a sync finds that a page is withdrawn, private or gone, every candidate naming it is deleted
   with all that hangs on it, in one transaction, with no note, count or log line about it. This runs at the end of
   the sync (`src/services/candidate_erasure.rs`). Until then the check on every read (ADR-2281) hides the candidate.
   Nor is an address with its identifier in a log from before: requests to the candidate routes are not logged (ADR-2281,
   point 9).
   - **Gone** needs a complete listing in which every base path has a page. A file or folder that is there and cannot be
     looked at makes a listing incomplete. An empty listing erases nothing.
   - **Hidden, not erased:** a public page while a private note has the same name, and a page whose frontmatter cannot be
     read. A typing error must not cost verdicts; only a page that says it is private erases them.
   - Pages judged private are erased after an incomplete listing too, also those judged so by an earlier sync.
10. **Erasure, person.** Their verdicts are deleted. "A verdict was removed" stays, without author or date.
    **A row that cannot be read** takes away only its own candidate, and never the list. A candidate whose question,
    evidence or finding has not its form is shown to nobody; one with a verdict that has not its form, to none of those who
    have judged it. A page whose file cannot be read hides what names it, as one that is not public does. The row stays:
    the verdicts on it cannot be made again, and another version of the server may be able to read it. It goes with its
    page, its person or a newer run like any other, because erasing needs only the columns with the names and keys. Each
    sync reports that there is such a row, for an administrator, and neither which nor how many.
11. **On disk.** `secure_delete` is on. It misses copies that SQLite leaves in unused parts of the file, so an erasure
    also writes the file anew (`VACUUM`) if it, or a load before it, deleted or replaced something, and then empties the
    write-ahead log. A load empties the log at once and leaves the rewriting to the next erasure, at the latest the next
    sync. If the log is in use the erasure reports an error without names and the next sync finishes it.
    - **Backups** keep old rows until they are rotated out.
    - **After a restore** nothing is shown until a sync since the start has seen the whole corpus and finished its
      erasure; every route answers 503 (`is_checked`). That sync erases again what has turned private since the backup.
    - **What this still reveals.** Rewriting takes longer the larger the store, and everybody who asks it waits meanwhile;
      the file may be smaller afterwards. Whoever can time the answers or see the size of the file may conclude that
      something was deleted, not what.
12. **Backup.** The file is an optional member (ADR-2069): copied whenever it exists, and its absence is logged, since a
    server with the feature off has none. Whoever switches it on adds it to `REQUIRED_DBS`: verdicts cannot be rebuilt.
    As an optional member it does not stop the backup of the others if it is damaged; the run names it as failed. Its size
    and row counts are in no log or manifest, because two of them side by side would tell of an erasure.

## Consequences
- A renamed page counts as gone: its candidates and their verdicts are erased. A different relation is a new question.
- A backup keeps erased rows until it is rotated out. After a restore, erasures of persons must be repeated by hand.
- Bundle files name pages. They stay outside the repository and are deleted by whoever made them.
- `coanalysis-1` needs none of this: it scores methods and makes no candidate records.
- `IDENTIFIER-taxonomy.md` and `DATA-authority-erasure.md` change in the same pull request as the code.

## Verification
Read at `2cd120590` on 29 December 2026: the shared crate `crates/visionclaw-candidate`,
`crates/visionclaw-domain/src/uri.rs` (`candidate`), `src/adapters/sqlite_candidate_repository.rs`,
`src/services/candidate_sight.rs`, `candidate_erasure.rs` and `candidate_passages.rs`, the end of the sync in
`src/services/github_sync_service.rs` (`erase_candidates`), `scripts/backup-sqlite.sh` and `crates/visionclaw-backup`. The
tests are beside the store (`sqlite_candidate_repository/tests.rs`) and in `tests/candidate_erasure.rs`,
`crates/visionclaw-integration-tests/tests/backup_posture.rs` and `crates/visionclaw-backup/tests/restore_roundtrip.rs`.
They were read for this note, not run. Points 2, 7 to 9, 11 and 12 were brought into line with the code on that day.

Read again at `39ae4268d` on 29 December 2026, after the final review: `question.rs`, `bundle.rs` and `codes.rs` of the
shared crate, the store, `candidate_passages.rs`, the end of the sync and `scripts/backup-sqlite.sh`. Points 2 and 9
were changed with the code. The tests named above were run, with new ones for a page or row that cannot be read, a
changed list of symmetric relations and the tables of the restore check; `tests/candidate_request_log.rs` is for the
logs.

Read again at `a0cebbd7d` on 29 December 2026, with rooms built: `codes.rs` has a table of words for a room and other words for
`not-in-room`; the store can say whether a newest run found a question, asked for nobody in particular (`found_now`);
`candidate_passages.rs` reads the same pages in the same way. What is stored, the identifier and the erasure did not change. No
room or question shown is stored: of a verdict only that it was given in a room, as before.

**All five kinds, read at `d43fa6001` on 29 December 2026.** `coanalysis bundle` takes several kinds in one run and makes all five: missing
links and open chains by a simple method, and conflicting evidence, missing steps and unexpected links by a rule each
(ADR-2275, Verification). Point 6 says how such a run is named. No shared type, table or reply changed.
`tests/fixtures/candidate-bundle.json` holds four candidates of each kind, and the store's test loads it and reads each
question back.

Read again at `ccbe56b3d` on 29 December 2026, after the review of rooms: `candidate_passages.rs` makes one listing at a time for everybody
who waits, finishes and keeps it also when nobody waits any more, renews it from 15 s on for a room that asks, still uses none for longer than 30 s, and logs
nothing of it; `candidate_sight.rs` can answer for some pages only, with the same rule; `codes.rs` has one more sentence for a room.
Point 6 says what the bundle command prints now. The store, the identifier and the erasure did not change. The unit tests of these
files, `tests/candidate_routes.rs` and `crates/coanalysis/tests/bundle_command.rs` were run.

Read again at `7ed7f877a` on 29 December 2026, after a second look at rooms: `candidate_passages.rs` now logs one thing, a warning that the corpus could not be
listed, in the same words whoever asked. A room then has none made for 30 s; a request tries anew each time, as before. What the source
logs about a file it fetches for a question is silenced as the listing is. The store, the identifier and the erasure did not change. The unit
tests of this file and `tests/candidate_routes.rs` were run.

Read again at `c55b2a868` on 30 December 2026: `candidate_passages.rs` gained a comment only, on a trap where its logging is off: a line of `tracing::` that is used for the
first time there can stay silent for good, which a small program showed; one of `log::` does not. This code and the corpus sources use only `log::`. Nothing
that this record decides changed. The unit tests of this file and `tests/candidate_routes.rs` were run.

Read again at `e63fbeac3` on 30 December 2026: of the files in `verified_paths` only `scripts/backup-sqlite.sh` changed. `crates/visionclaw-backup` changed too: it now exits with 10 if an optional database is damaged, and names the runs it passes over; it still publishes the rest without that database. Point 12 holds: the file is an
optional member, a damaged one does not stop the others, and no size or row count of it is written. Point 11, that backups keep
old rows until they are rotated out, holds for every finished run that the rotation counts. It has a limit, which the guide
names: a folder that a killed run or an older version of the script left unfinished, and a run dated later than the new one, are
no longer removed by the rotation. The log names them at each run, and a copy of the candidates in them stays until someone deletes
the folder. The same holds for `visionclaw-backup`, and did before this change: it does not remove a run whose manifest cannot be
read, one with a file that is missing or of the wrong size, one dated later than the new run, nor the `.<stamp>.partial` folder of a killed run, which it does not name either. In return a run that fails now removes its folder, with any such copy, at once. The tests in `backup_posture.rs` were
run, in host mode on made-up data.

Read again at `80136be44` on 30 December 2026: no file in `verified_paths` changed. `visionclaw-backup` now names the `.<stamp>.partial` folder of a killed run at
each later run that it publishes, in one list with the others that its rotation passes over, so "which it does not name either" above was true of
`e63fbeac3` only. It still removes no such folder, and a copy of the candidates in it stays until someone deletes it. Points 11 and 12 hold as before.

Read again at `ea6608948` on 31 December 2026: of the files in `verified_paths` only `candidate_passages.rs` changed. **An incomplete listing is
kept for a moment, not for 30 s.** On the owner's workstation two checks of `scripts/co-analysis-acceptance.sh` failed in each of two runs. While
a folder is locked, a vault on disk lists nothing under the whole base path that the folder is in. A request made then had that listing kept for
30 s like any other. A page that a kept listing lacks is taken as not there without a new listing, and the end of a sync does not touch what is
kept. So after the folder was open again and a sync had seen everything, each question still answered 404 and the list was empty until the 30 s were over.
- **Why it was not seen before.** The script asks about 1 s after that sync. Where it had passed, the sync alone took 29.6 s, most of it
  spent storing the inferred axioms anew, and the script asked after 31.7 s. With the same server and the script's files in memory the
  sync took 27.6 s, and the same two checks failed. No card is involved: the script hides it from its server. So the cause was reproduced here
  on fast storage; it is inferred for the workstation, whose sync times were not reported.
- **Now** a request goes by a listing that may lack pages for 1 s, or for ten times as long as it took to make if that is longer, and never for more than 30 s. The
  second is for a corpus on GitHub, which may cut every listing short. A complete listing is kept for 30 s as before, and a room, which looks
  every second, has none made for this. Whether a listing may lack pages is told as a sync tells it, by the source's count.
- **It cannot erase anything.** Erasure goes by the listing that a sync makes itself and by no kept one (point 9), and none of that changed: **an
  incomplete listing removes nothing.** The count is shared, so a request's incomplete listing made at the same moment as a sync's can make
  that sync take its own for incomplete. That was so before, can now happen more often, and errs on the safe side: until
  the next sync, an erasure is put off, deleted pages stay in the graph, and a full sync does not clear the store.
- **Independent review, 31 December 2026.** It found no route by which an incomplete listing, or a listing made by a request, can erase anything.
  It made 40,000 listings as a sync does beside four other listers, while the folder was locked and opened: none was short but called complete.
- **What it may cost on GitHub, calculated by that review and not measured**, for listings that are always incomplete and asked for without a
  pause. The one-call tree listing takes about 1,640 calls an hour if it takes 0.2 s (before: at most 120). The folder-by-folder fallback takes
  about 3,300 at 0.1 s a call while a listing takes under 3 s. Longer listings cost what they did before this change, which for a corpus of 100
  folders or more can exceed the usual allowance of 5,000. These are examples and not a worst case.
- **Known limit, of this change:** an incomplete listing that took 3 s or more to make can still hide what it lacks for up to 30 s.
- **Known limit, older than this change:** a base path that is absent for a moment, because it is unmounted or replaced by a rename, counts as one
  that is not mounted. If another base path has pages, the listing passes for complete and hides the absent one's pages for up to 30 s after it
  is back. It erases nothing: that needs a page under every base path (point 9).

The unit tests of this file, `tests/candidate_routes.rs`, `tests/candidate_erasure.rs` and `tests/an_incomplete_listing_removes_nothing.rs` were run. The
script passed 148 of 148 in two ordinary runs and in two with its files in memory; in one of these the sync took 27.6 s, as where it had failed. A
further ordinary run was stopped part way. The change has **not** been run on the workstation.

**Owner decision of 31 December 2026.** This record stays proposed until people have reviewed candidates. The only review of
candidates so far is a screen by language models: "Directional screen by language models. No person judged anything."

**On the owner's workstation, 1 January 2027, at `424ca4c36`** (made-up data, no headset on; as reported by the session that ran it). The
change has now been run there. `scripts/co-analysis-acceptance.sh` passed 171 of 171 in each of two runs; it had 148 checks at the commit run
before and grew with pull request #255. The two checks that failed pass. The sync after the lock took 19.7 s and 20.2 s, under 30 s, so both runs
exercise the change. `tests/an_incomplete_listing_removes_nothing.rs`, `tests/candidate_erasure.rs` and `tests/candidate_routes.rs` passed 56 of 56.
In an extra run of the version before the change (`fbc163b54`), with the script changed only to ask every 2 s, the question came back 9 to 11 s
after the sync answered, 29 to 31 s after the listing made while the folder was locked; 30 s is how long a listing was kept. With that wait all
148 checks passed. So the cause is now confirmed by timing on the workstation, not inferred. Not run again: the full GPU gate (on 31 December it stopped at its lint limit, 127 warnings against 33). Still not run: the time of a frame or of a layout step with and without a question shown, and any real headset.

**Real questions loaded, 2 January 2027.** In the owner's informal trial (ADR-2275, "Owner's trial on the real corpus") questions made from the real corpus
were loaded on a development server and shown to one person, the owner. Its results are not recorded here. The erasure of a real question was not
exercised: what this record says of erasure rests on tests with made-up pages. Point 7 now says that "public" is by the last sync when a bundle is loaded, as
`load` in `src/handlers/candidate_handler.rs` and `src/services/candidate_sight.rs` have it; the code did not change.
