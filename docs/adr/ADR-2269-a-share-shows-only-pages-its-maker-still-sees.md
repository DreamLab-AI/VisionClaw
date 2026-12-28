---
id: ADR-2269
title: A share shows only the pages its maker still sees
date: 2026-12-24
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 7e3f4b48eb2754f1f1d01fb30622f603f84175a9
verified_paths: [src/services/share_contents.rs, src/handlers/graph_export_handler.rs, src/services/graph_serialization.rs, crates/visionclaw-domain/src/utils/visibility_filter.rs]
owner: jjohare
review_trigger: the owner wants shares frozen again; a new export format; a change to what identifies a page in the graph; a change to who may see a node
repo: visionclaw
domain: DATA-authority-erasure
relates: [ADR-2003, ADR-2040, ADR-2245]
---

# ADR-2269 — A share shows only the pages its maker still sees

> **Accepted, 2026-12-24.** Under the owner's leave to change whatever makes sense, as the coordinator of this work passed it on. It reverses the sentence of 2026-11-06 in `docs/DATA-authority-erasure.md` that a share is its creator's view, frozen. By the coordinator's account the owner has been told of this.

## Context
- A share is a file of its maker's view on the day it was made (ADR-060). `docs/DATA-authority-erasure.md` accepted on 2026-11-06 that the view is frozen and may hold the maker's private pages: sharing is the maker's choice.
- Frozen also meant that a page withdrawn or deleted later stayed readable through every older share, with its text and links, by default without an end.
- The graph and the markdown mirror already follow the corpus (ADR-2040).

## Decision
1. **A share is judged when it is opened**, against the graph loaded then. A page that is not in it, or that the maker could not see in it, is left out with its links, its text and the links in the text of other nodes that lead to it, however they are written (wikilink, embed, Markdown, reference, HTML, `obsidian://` address) and whichever of its names they use: title, file name, path, slug or alias, in any case or encoding. A link of which nobody can tell where it leads goes too. In a GEXF or DOT file that is the title of a node. A title in a DOT file can be read in two ways, as the first files did not quote: if it names a hidden page in either, the name of the node's own page stands for the whole title, or its number. A slug that is not of the title beside it goes from a JSON file, because it can be of a title that was cut, unless the author gave the page this slug today. The code is the one that withholds names in the graph itself (`visibility_filter.rs`), so the graph's own views follow it too. The stored file, its record and the formats do not change, so a page that returns is shown again.
2. **The maker's view decides, not the reader's.** A share of the maker's own private pages works for as long as the maker sees them. A share without a recorded maker shows public pages only.
3. **A node that never was a page stays** (an agent, a class added at runtime), unless it is in the graph and hidden from the maker.
4. **No graph, no share.** If the graph or the file cannot be read, the answer is an error, and no access is counted.
5. **Only the maker is told how many nodes were left out** (`X-Nodes-Left-Out`). It is not a secret: the nodes that stay keep their numbers, and gaps in these show any reader that nodes are missing, as in every partial view of the graph. The edges of a GEXF file are numbered anew.
6. **The 24-hour exports follow the same rule**, by the same code.
7. **What a format can tell.** A DOT file has its titles quoted; the first files had them as they were, and both are read. JSON holds whole nodes and is judged by page identity, and by the token of the page's file (`file_token`). If today's page has another token, or one of the two has none, the page is shown only if it says nothing that today's page does not say, and its links only if they are there today. That is so when another file has the identity, when the file was renamed, for shares from before the tokens, and after the settings database was lost or restored from an older copy. GEXF and DOT hold only a title, and so only that is compared. With a new file of these formats the server therefore records which page each node was, beside the file and never given out (`<file>.pages.json`), and judges by identity too. A record from before the tokens is read as one without them. For an older file every node goes whose title the maker does not see today, and every link unless the maker sees one today between two nodes of these titles. GraphML and CSV hold node numbers and weights, no name or text, and are given as stored.

## Consequences
- From a GEXF or DOT share without a record a renamed page and an agent that has left are missing too: the file cannot tell them from a withdrawn page. If a file has more nodes of one title than the maker sees today, all of them go. If another page has the title of a withdrawn one, the node stays, without the links that are not there today.
- Plain words are not links: a page's name written out in another page's text stays, and so does an address on another host. In code such as `[[Name]]` a link goes too.
- The same function serves the graph views, and since 2026-12-25 the ontology reads, the page mirror and the excerpts of the broker inbox (ADR-2040). SPARQL answers do not pass through it, as before. A link to a page that was never published goes too, also from a share made before the page was deleted.
- A page's aliases are recorded on its node since this change. The first sync after the update reads every page again by itself, because the recorded rule has a new name (`PUBLICATION_RULE`); until that sync has run, a link by an alias stays.
- A GraphML or CSV share still shows that an unnamed node was linked. To leave those out, the record would have to be made for these formats too.
- A page that is still public but was edited keeps the text of the day it was shared. After a rename or a loss of the settings database an edited page is missing from older shares, since nobody can tell any more that it is the same.
- The token belongs to the path of a file, not to its text. Another text put at the same path counts as an edit of the page: a JSON share then goes on showing the text and the tags of the day it was made. To take them back, delete the share.
- Of a link, only its ends, its type and its property are compared, not its weight or its other metadata. If a link of a page with another token is there today too, the share shows what it said then; that can include hashed ids of link targets that no longer exist.
- The text remains in the file under `data/shared/`, and the names in its record, until the share expires or is deleted. Erasing it still means deleting the share.
- Opening a share waits for the graph after a restart, and reads the whole file once.
- `PUBKEY_VISIBILITY_FILTER=0` hides nothing from a maker, so then only pages that are gone are left out.

## Verification
Unit tests in `src/services/share_contents.rs` (each format, with and without a record, private pages, nodes that are no pages, one title twice, a title that differs from the file name, unreadable files, another file with the page's identity, with and without a token), `crates/visionclaw-domain/src/utils/visibility_filter.rs` (every form of a name) and `src/handlers/graph_export_handler.rs` (no graph, the count of accesses, who is told the number, the stored file unchanged).

**Partial**: no running server has opened a share for this record.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 10 clauses hold, 1 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- The file of an expired share is removed within an hour of expiring, or at the next start of the server if that comes first (changed 2026-12-28). Opening it is refused at once. (VC-SHARE-EXPIRY-SWEEP) **Settled at `5bd148098`:** it no longer stays until the next start.
- Deleting a share expires it first, then removes its file, then its record. A file that cannot be removed keeps the record for the hourly sweep, and the caller is told the share was not deleted (changed 2026-12-28).

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- 1. A share is judged when it is opened, against the present graph; the stored file is only read. (`src/handlers/graph_export_handler.rs:429`, `src/services/share_contents.rs:100`)
- 1. Links to, and names of, hidden pages are cut from what stays, in every link form; what cannot be decided is cut. (`crates/visionclaw-domain/src/utils/visibility_filter.rs`, `page_links.rs:153`)
- 2. The maker's rights decide; a share without a maker shows public pages only. (`graph_export_handler.rs`, `visibility_filter.rs`)
- 3. A node that never was a page stays unless it is present and hidden. (`share_contents.rs:237`)
- 4. Without a graph there is no share, and no access is counted. (`src/handlers/api_handler/graph/mod.rs:235-263`, `graph_export_handler.rs:496`)
- 5. Only the maker is told that nodes were left out. (`graph_export_handler.rs:344-345`, `share_contents.rs:581-618`)
- 6. The 24-hour export downloads follow the same rule. (`graph_export_handler.rs:252`)
- 7. Pages are recognised by a stored record of identity and token; doubtful ones are left out; the record is never served. (`share_contents.rs:39`, `src/services/graph_serialization.rs:59`)
- 7. Names in DOT are quoted safely; GraphML and CSV carry ids and weights only and are returned as stored. (`graph_serialization.rs:25`, `share_contents.rs:109`)
- Consequences: corpus re-read through a new publication rule, and the record file is deleted with its export. (`src/services/github_sync_service.rs:92`, `share_contents.rs:81`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `crates/visionclaw-domain/src/utils/visibility_filter.rs`: the rule for the slug of a class (`hides_slug`) changed, and a list of hidden names was added. The first is asked only by the ontology reads (`src/services/ontology_visibility.rs:541`) and the second only by the elevation actor. The code that cuts links and names out of a share did not change. The difference on the files of expired shares, recorded on 2026-12-26, stands. The other clauses hold.
- **`7e3f4b48e`, expiry sweep, delete order and the share request (read 2026-12-28).** `share_contents.rs` removes a share's files before its record and sweeps expired shares hourly; `graph_export_handler.rs` withdraws a share before removing it and does not quote a refused share request. The judging of a share when it is opened, and the 24-hour exports, are unchanged. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-25, `61d9caeb2`.** `src/services/share_contents.rs` also goes by the names of unpublished pages, deleted ones included; the consequence above is brought up to date. The filter it uses now goes through every text of a node.
- **2026-12-25, `2698f43e2`.** Decision 1 is extended: titles in GEXF and DOT files lose their links too, and a slug of a former title goes from a JSON file.
- **2026-12-25, `7969cf708`.** The titles and values in a share are checked like text, whatever they start with. Lists and maps come out as before.
- **2026-12-25, `4761828d6`.** A slug that its author gave stays in a JSON file also when the title has changed since. In a DOT file a page name that stands in for a title is quoted.
- **2026-12-25, `1fadba4fe`.** Decision 1 is extended: a title in a DOT file is judged with and without quoting, and the name of the node's page stands for one that may not be shown in either.

**Earlier wording.** This entry replaced 19 sections on 2026-12-26; 16 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2269-a-share-shows-only-pages-its-maker-still-sees.md`; a pointer elsewhere in this record to a re-verification means that text.
