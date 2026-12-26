---
id: ADR-2252
title: The layout survives a restart
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
amends: [ADR-2241]
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/actors/gpu/saved_layout.rs, src/actors/gpu/force_compute_actor.rs, src/actors/gpu/physics_supervisor.rs, src/services/github_sync_service.rs, src/actors/graph_state_actor.rs, src/services/node_analytics.rs, src/actors/node_numbers.rs]
owner: jjohare
review_trigger: a layout file above about 20 MB, more than one layout per server, or a move of the positions into the graph store
repo: visionclaw
domain: DATA-authority-erasure
evidence_class: source+test
acceptance_boundary: unit and GPU tests, and restarts of a debug server with the 9,909-node corpus on a real GPU; not deployed, and no browser or headset has shown a restart
---

# ADR-2252 — The layout survives a restart

## Context

Node positions lived only in the engine. Every restart, and every corpus sync while physics ran, put
the graph back on stored seed positions and laid it out again, somewhere else. On the 9,909-node graph
with physics off, half the nodes had moved more than 46 units after a restart, and an arrangement made
by hand was lost. People find things in the graph by where they are.

The first restart after a sync took 31 to 60 s to answer, because the graph store replayed the whole of
that sync from its log. Every later one spent another 8 to 10 s reading the whole graph twice to log a
node count.

## Decision

1. **The engine saves its layout** to `saved-layout.json` in `DATA_DIR`: its own positions, not the
   display projection, by `metadata_id`. The numeric ids are renumbered at each load.
2. **When:** as the layout freezes, as the server is told to stop and as it ends, and every 30 s if a node has moved more than
   half a unit. A stop saves first and then waits about 5 s for open
   connections. Before, it waited 30 s and saved last, and with one page open it was killed before that. A frame that is not finite, or that follows a tripped divergence breaker, is not saved.
   The file is synced and then replaced by a rename, so a crash leaves the old layout or the new one.
   A step that was in flight while the graph or its layout was replaced is dropped: its positions
   belong to other nodes.
3. **The first graph after a start takes those places.** With physics on it runs on from there. With
   physics off it is laid out already if the saved layout was frozen; an unfinished one carries on.
   This replaces "a restarted GPU actor lays the graph out again" in ADR-2241 item 2.
   If the first graph is only a part of the whole, the saved places of the others wait in memory until
   their nodes come.
4. **Every later graph keeps the places of the nodes it shares** with the one before, whether physics
   is on or off. A few new nodes start beside their neighbours.
5. **A graph that is mostly new is laid out**, also when the layout was frozen. This replaces "if it
   keeps none" in ADR-2241 item 6: one kept page no longer leaves a large import on its seeds.
6. **A layout reset removes the file**, and so does a graph that has become empty. A change of forces
   does not. An empty graph before the first real one is a server still loading, and removes nothing.
7. **The file is a cache.** One that is missing, damaged, from another version or out of range is
   ignored, and the graph is laid out as before. It is not backed up.
8. **The graph store is flushed after each sync**, a failed one included, so that the next start does not
   replay the sync from the log. On 2026-12-24 this was withdrawn for some hours, because the store could
   then refuse to open; it came back with the patched Oxigraph of ADR-2253, on which it depends.
9. **Start-up does not read the whole graph** to count it or to see whether it is empty.
10. **An ordinary sync adds the corpus classes the store was never given** and clears nothing. Only a
    forced sync wrote them before, so a new install had no ontology. Each class given is recorded, not
    just that some were: a page that could not be read at the first sync gets its class later, and a
    class deleted at run time stays deleted until a forced sync, which rebuilds the graph and the record.
11. **A frozen layout reports settled**, whatever the engine's pause latch says. Clients without the
    position stream stop asking once it does (ADR-2251).
12. **A reload from the store keeps every node where it is served.** The store has the positions of the
    last import, and an unchanged graph is not uploaded to the GPU again, so with physics off nothing
    would correct them. Only new nodes take the stored ones.
13. **Pins and holds follow their node.** A node can get another number (15); a pin used to stay on the
    number, so on another page. A pin or hold ends when its page leaves the graph or is renamed, and does
    not come back with it. A page that is made private keeps its pin: the engine knows nodes by identity, not
    by who may see them. Everybody who sees the page can take the pin off. Whoever does not see it any more can
    take off the pin they set themselves, by name or by the number they used, and gets the same answer as for a
    page that is gone; a pin that somebody else has set on it stays. An unpin that frees nothing does not
    stir the layout, so nobody can tell the two apart by that either. While a hand holds a node, its client may go on using the
    number it knows; that ends when it lets go. The engine's own mask goes by index, so it is written for
    every new graph, also when the last pin has just ended. A hold that nobody refreshes ends after 5 s,
    with physics off too. The desktop keeps its pins by page, so "Unpin all" releases the right nodes
    after a change.
14. **The first graph is served once the engine has placed it.** Until then every graph route answers
    `graph_loading`, for at most 6 s: without a GPU, or with an engine slower than that, the stored
    positions are served then. Before, a page opened right after a start showed the positions of the
    last import and then jumped. A first load that fails and then succeeds answers `graph_loading`
    during that wait, no longer `graph_load_failed`.
15. **A node keeps its number when the graph is loaded again.** New nodes take the numbers of removed
    ones, then the next free ones. The numbers stay without gaps, as the engine indexes its buffers with
    them, so only a graph that shrinks renumbers nodes: those past its new end. Before, one new page gave
    every node after it another number, and a browser that had not read the new graph yet put positions,
    selections and groups on other pages. The ontology constraints are mapped before the graph is loaded
    and use the same rule and the same earlier numbers (`src/actors/node_numbers.rs`). A restart numbers
    the nodes afresh, in the order of their stored ids.
    Not closed: a client that has not read the new graph yet and grabs or pins a page whose number went
    to another page moves that other page. It takes a page removed in the same sync, a graph that
    shrank, or a restart: a page added while the server ran took the next free number, but may come first
    in the order of the ids and move the others. Refusing such numbers for a few seconds was weighed and
    left out: it would not cover a client that stays behind longer, and only a graph revision in the
    message would.
16. **Analytics follow their page.** Clusters, communities, anomaly scores and centrality are kept by number
    (`src/services/node_analytics.rs`), as are the members of the last communities
    (`StableRegistry`). When a load gives a number to another page, the graph actor moves these values with
    their pages and drops those of removed pages, all under one lock. Before, a new page showed the group of the
    page whose number it took. `GraphData::numbering` counts such loads. The engine remembers it from the upload,
    and a result is written only while it is still the number of now, checked under the same lock. A run that is
    overtaken says "The graph changed during the run" and changes nothing. A load that only adds pages does not
    count. K-means and DBSCAN now take turns with community runs, so the last one asked for is the one shown.
    A graph that arrives while the GPU starts is sent once it is ready; before, the GPU kept the older one. The
    kept PageRank result is not given out after such a load, nor are the clusters kept for the insights and for
    "focus on cluster". Both say that the graph has changed since the last run. What a caller may see of
    a run's result is decided after the run, by the graph of that moment, and only if its numbers are those from
    before the run. This holds for outliers, communities, centrality, paths, distances and components. A caller
    from whom a page was hidden during the run gets the answer over their own view.

## Consequences

- The file names every page, private ones included, as the graph store beside it does. It has the same
  protection, no route serves it, and no log line names a node. Git and the image build ignore it.
- A page that leaves the graph of a running engine leaves the file at the next save. The file keeps the
  name until then, and for longer where nothing saves: on a server without a GPU, after the divergence
  breaker has tripped, and when `sync_corpus` removes the page while the server is stopped (until the
  next start has loaded the graph and saved). To erase at once, delete `saved-layout.json` and
  `saved-layout.json.part` while the server is stopped.
- A store from before the record of decision 10 cannot tell a deleted corpus class from a new one. Its
  first ordinary sync brings deleted ones back, once, and re-creates decision records that were removed
  while their page is still in the corpus. Deletions after that stay.
- A new class brings its relations to classes that are there already, so such a class can gain one.
- A page that leaves the corpus takes its class and its entry in the record along at the next sync. If it
  comes back, so does its class.
- Decision records are created by a store's first ordinary sync and by a forced one. If that first pass
  fails, or a decision page is added later, they wait for a forced sync.
- A server stopped while only a part of the graph was loaded keeps the places of that part only.
- A crash loses at most 30 s of movement.
- A server without a GPU answers its first graph request 6 s later than it could.
- A pin set by a client that has not yet read the changed graph still lands on the node that has that
  number now (point 15). Naming the page beside the number in those messages would end this.
- "Unpin all" pressed after the server has renumbered and before the desktop has read the new graph
  sends the old numbers. A second tab does not hear of a pin released in the first.
- A page added while the server runs is served at its stored place until the engine's next frame.
- To get a fresh arrangement, reset the layout. A restart no longer gives one.

## Verification

On a debug build with the full corpus (9,909 nodes, 151,044 edges) on an RTX A6000:

- Physics off, restarted four times: every node back in its place (largest movement 0.00), settled at once.
- Physics on, restarted: the graph goes on from the saved places, with no jump beyond ordinary movement.
- Physics stored off with no saved file: one initial layout of 2,400 steps, then frozen.
- First answer after a restart: 1 to 2 s, where the same build answered in 18 to 23 s before. This was
  with the flush of point 8.
- `a_sync_leaves_nothing_that_only_the_log_holds` copies the store without its log and compares: all
  there with the flush, 0 of 804 quads without it. That the store opens again is ADR-2253's to show.
- `a_restart_in_pieces_keeps_the_layout`: a partial first graph, and a stored "physics off" that comes
  after the graph, both keep a finished layout.
- `the_servers_engine_keeps_its_layout_until_a_reset` runs the engine the supervisor starts.
- `a_restart_keeps_the_layout` and `a_graph_change_leaves_a_frozen_layout_in_place` run on the GPU.

## Re-verified 2026-12-24 (`680eb6aad`, test change)

Only tests in the engine and its supervisor changed since the last check.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c3b1e7c09`, one engine per start)

Only when and where the layout engine is built changed: the supervisor's is waited for, and an engine that replaces another gets the resident graph with its present positions (ADR-2053). The GPU gate gained the first-engine tests. What a step computes, the buffers, the constraints, the labels, the switches and what is saved are as this record says.

## Re-verified 2026-12-24 (`0ab0f13a1`, a reload keeps places)

A graph reloaded from the store now gives each node that was already there the position it had (ADR-2252, point 12). Compact ids, their order, node types, labels and what is read from the store are unchanged.

## Re-verified 2026-12-24 (`b76369f1b`, no flush after a sync)

The store is no longer flushed after a sync, because it could then refuse to open (ADR-2252, point 8). What a sync reads, writes and clears is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`acb40e6c1`, no log reuse)

The graph store is built from Oxigraph 0.4.11 with RocksDB's log reuse switched off, and flushed after each sync again (ADR-2253). What is read, written and served is unchanged.

## Re-verified 2026-12-24 (`15ef25cd6`, one engine per start, with main)

The physics actor keeps the clustering settings for whichever engine arrives, and its own engine, built only if none does, knows where to publish positions. What a step computes and what is stored are unchanged.

## Re-verified 2026-12-24 (`140610a7f`, with main)

Main's removal of the flush and this branch's reload touch different code; both notes above stand.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`33dd85962`, tests of what a reload keeps)

Tests only, from the independent review, and main taken in (headset hands, #114). No behaviour covered here has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`409ab3248`, main taken in: a reload keeps places)

The one-engine start and the reload that keeps places (#111) meet here. The merge needed no code by hand.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`6c1981b2a`, main taken in)

Main with one engine per start (#107), the reload that keeps places (#111) and the headset's voice (#115) taken in; none of them touches how the store is opened or flushed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c7a4b36ae`, pins follow their node, and the first graph waits for the engine)

Pins and holds follow their node through a renumbering, and the graph is served once the engine has placed it (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`49df75006`, a node keeps its number across a reload)

A node keeps its number when the graph is loaded again (ADR-2252, point 15), and the ontology constraints are mapped with the same numbers. Nothing this record describes has changed.

## Re-verified 2026-12-24 (`45242ca9a`, the review's findings)

A pin that ends frees its index on the device, a hold ends with physics off too, and a first load that succeeds after a failed one says it is loading (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`59841d38d`, the review's findings of #117 taken in)

Main and the fixes from the review of pins that follow their page are in: a pin that ends frees its index, holds end with physics off too. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`0be5e3dc4`, tests and texts from the review)

Tests from the independent review and corrections to ADR-2252, points 13 to 15. No behaviour described here has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

`src/services/github_sync_service.rs`: after a sync that read its source completely, outdated copies are deleted from the markdown mirror (ADR-2040). What the sync writes to the stores is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1f53ebeae`, pages that share a node are reported)

Each sync now names different pages of the corpus that share one node id. No id, node or relation changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2479c8201`, GPU tests do not skip unseen)

Tests only: a GPU test fails when a card is required and says so when it skips.

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`6a51536c7`, merge of the mirror's rule with main)

The merge joins two sides that were each verified above. In `github_sync_service.rs` they are apart: main names pages that share a node before the loop over the files, this branch deletes old copies after a complete sync.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side since `2729afd71`.

## Re-verified 2026-12-24 (`da760e474`, GPU tests that did not run do not count)

A GPU test that cannot run says so and fails instead of passing.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8980050aa`, GPU tests run on request)

The cited tests ask for the GPU through test_device; the cited code is unchanged.

## Re-verified 2026-12-24 (`2ab13a515`, analytics follow their page)

Analytics are kept with the numbering they belong to and move with their pages.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`6fd931a29`, kept clusters follow the numbering)

Clusters kept from earlier runs are used only for the graph numbering they were read from.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d6d762b00`, main with #130)

Main merged; GPU tests ask for their device through test_device.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`29dd105c5`, the layout is saved first at a stop)

## Re-verified 2026-12-24 (`aa3aea1f7`, a pin that changes nothing gives no impulse)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`85ab3f562`, the second candidate)

## Re-verified 2026-12-24 (`b93a5041b`, every whole-graph route has its test)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`099481758`, the second candidate)

The cited code holds with the five parts together.

## Re-verified 2026-12-24 (`30743e646`, sizes told by the caller's view)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4237fed0b`, ontology totals)

Totals over the whole ontology store go to those who see all of it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4c186ac6e`, The ontology routes wait for the pages)

They answer 503 while no page is loaded; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

`src/services/github_sync_service.rs`: a page that an incomplete listing leaves out stays, syncs over one database take turns, and the markdown mirror takes the texts a sync read (ADR-2040). The saved layout is neither read nor written there.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1fe57eeac`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the rules for shares, incomplete listings and the mirror.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-24 (`ed004f546`, links to hidden pages, shares judged by identity)

`src/services/github_sync_service.rs` also puts the aliases of a page on its node, and the recorded publication rule has a new name, so the next sync reads every page once. Which pages are public is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`0a2e6d2ec`, one file per node)

The cited code holds.

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`aea51631f`, One file has the node of a shared name)

What the former file leaves behind goes with it; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

`src/services/github_sync_service.rs` records the names of the pages it does not publish, and reads every page once for that (ADR-2040). Which pages are public, and what is stored of them, is as before. The sync now marks that record as open before it writes the first page and as settled at the end; pages that cannot be read are counted in the log.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f8e2f39f7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d16542da5`, Classes without a loaded page)

ADR-2040 gains the rule; elsewhere no decision changed.

## Re-verified 2026-12-24 (`69ff58e4d`, Say nothing about what nobody measures)

Unmeasured GPU, frame and network figures and the inference depth are null instead of zero or made up; the fields stay. The ontology browser no longer asks for ever when there is nothing or an error, and the inferred links stay when the server cannot answer.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`src/services/github_sync_service.rs` works out each admitted page's approval state, writes it on the node as `approval_state` and counts the published pages. Nothing is admitted, refused or hidden by it. Node numbers and the saved layout are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. In `src/services/github_sync_service.rs` this branch adds the approval states, and the roster as a part of the publication rule, so that a changed roster has every page read again without a cleared graph. The saved layout is neither read nor written there.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5576cf558`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the approval states, the roster in the publication rule and the removals of ADR-2267.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`github_sync_service.rs`: a sync reports each published page's approval state (ADR-2267), the roster is part of the publication rule, and a full sync that was stopped is done again. Positions are kept and restored as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8325de27e`, Try for an engine ever more rarely)

Without a card the attempts have a growing pause, the log stays quiet and the desktop says that the layout stands still. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`42b26ed65`, Try for an engine ever more rarely)

The pause grows to a minute also where the supervisor sends the same address again. What these records decide is unchanged.

## Re-verified 2026-12-25 (`a05f10001`, Keep a page's written domain)

A page's written domain stands and a guess needs a whole word (ADR-2255). What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`4aa169008`, Every kind of page reads its domain by one rule)

Class pages read the older key source-domain too. A domain is a plain name; anything else counts as not written.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9326305c2`, Restamp the decision records for the seventh bundle)

All seven reviewed branches are in.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`14608fccb`, An engine that stops is told, and a changed force starts it again)

After five failed steps in a row, or a layout that ran away, the settlement answer has engineFailed and the desktop says Layout stopped. A changed force now clears the failed mark; before, it gave one step and the layout stood still for good.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`5c1bbf186`, Whatever wakes a layout gives a stopped one a new attempt)

A layout that ran away or whose engine kept failing stays stopped until something is changed. Two ways to
change something did not reach it: a write of the damping alone, and parameters that reached the
orchestrator before the card. Now every wake lets it start again from its last good positions, and new
positions (a reset, an upload, another graph) are kept. The card's actor is told when the orchestrator
gives up, so there is one count, and with physics switched off the status says paused. Not run on a card.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`18d6610f7`, A layout that ran away gets its good positions back before it steps again)

When the card was busy at the moment of recovery, the halt was cleared and the layout went on from the bad
positions. The recovery now stays due until it is done.
A changed setting starts the count of failed steps and of bad frames again; a moved pin does not, or frequent
wakes would keep the breaker from tripping. The desktop says "Standing still" where nobody paused anything.
A card test holds new positions, the last good ones and a busy card. It has not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b00545810`, A start without a driver does no harm, and every changed setting gives a stopped layout its full attempts)

Where the CUDA toolkit is installed without a driver, its stub library cannot put an error into words, and
formatting one panicked: the layout actor was restarted for ever and engineMissing stayed false. The first call
now prints its error by name.
From the review: a poisoned lock is not a busy one, so a recovery cannot be put off for ever; the orchestrator
and the GPU actor share one answer to "does this setting change the layout"; a changed repulsion mode or edge
weighting starts the count of bad frames again; a step between the arrival of new positions and their upload
does not put the old ones over them.
Not run on a card yet: the two card tests of a layout that ran away.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`16cbfaa71`, Eighth bundle: reviewed parts together)

engine-breaks e59177741 and spoken-replies e20b6edd2

## Re-verified 2026-12-25 (`086b6828d`, Remove two messages to the layout engine that nobody sent)

UploadPositions had a handler and no sender; UpdateGPUPositions had neither. ADR-2238 says where to read
them. The card test of a layout that ran away sets the far positions on the engine itself, and new positions
are tested by the reset. The repulsion mode is now covered in the orchestrator's test of a new attempt.
Not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`cde58896a`, Eighth bundle: reviewed parts together)

engine-breaks 030047862 and spoken-replies e20b6edd2

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`24242e0bd`, an emptied graph store is filled again)

`github_sync_service.rs`: a graph store that was emptied is filled again by the next sync. The saved layout is a file of its own and not touched by it. How a sync treats positions is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`0304c371c`, a refill that was stopped goes on)

`github_sync_service.rs`: a sync that fills an emptied store notes it first and goes on after a stop or an error. How a sync treats positions is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`bcdccbb1d`, Eighth bundle: reviewed parts together)

engine-breaks 030047862, spoken-replies e20b6edd2, refill-an-empty-store e957b464e

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`dafad6819`, DAG and maturity layering read what the graph stores)

DAG Layering took its levels from links of type hierarchy, which no sync writes, so it moved nothing on a
real graph. It now uses the ranks the radial layout has, from the subclass links. Maturity Layering knew
three of the vocabulary's words; established, draft, stub and deprecated had no stage. Both forces are off
by default. Not run on a card.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`e867a419e`, Every class lies below all its parents, and an old switch that did nothing is turned off once)

A level is the longest way down through subclass links, with the most general classes on top. A public page
counts public parents only, in the height and in the answer of the route, so neither tells of a hidden page.
The kernel gets the nodes grouped by level. Levels that do not fit the world bounds are told in the log.
A stored "DAG Layering: on" from before is archived and turned off once, so that an update moves no layout.
Not run on a card yet: the new card test, and the goldens semantic_dag and semantic_production, which have to
be recorded anew because the force changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b741917a7`, No height tells of a hidden page, and the order of the graph decides no level)

From the review. The level at height 0 comes from the public levels only. Cycles are opened by a walk in the
order of the node ids, which no hidden page changes. Publishing or withdrawing a page, a new maturity and a
changed relation of a link give the running layout the graph again. The warning about levels that do not fit
comes only when the bounds act. The measurement runs off, on, on, off.
GET /api/semantic-forces/hierarchy-levels derives the levels for every caller from one snapshot of what they
see; GetHierarchyLevels through three actors is gone (ADR-2238 says where to read it).
Not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8b8ea8053`, The two references of the hierarchy force, recorded anew)

semantic_dag agrees with its reference on the processor. semantic_production has none: its change equals that
of semantic_dag node by node. Both approved by an independent reader by checksum.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`aff2c40ff`, fix(gpu): the pull of the levels is measured with the masses of the server)

Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b40f8c7e8`, fix(store): older databases can be opened by two at once)

Missing columns are looked for and added under the write lock, in one transaction, by one shared function. Two openers of an older KPI or decisions file collided with 'duplicate column name'.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 16 clauses hold, 1 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

57 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- The end of the first layout does not save it; the next save is up to 30 s later (`force_compute_actor.rs:609`). (VC-LAYOUT-SAVE-AT-FREEZE)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- 1. What is kept: one file in the data directory, positions by the node's lasting identity, physics positions rather than display positions (`saved_layout.rs:16`, `src/actors/gpu/force_compute_actor.rs:521-549`)
- 2b. Saved when told to stop and as the actor ends, every 30 s if a node moved more than the threshold, never non-finite or halted positions, by write, sync and rename; a step in flight across a new … (`force_compute_actor.rs:87`, `saved_layout.rs:21`)
- 3. On the first graph after a start the saved layout is restored and stays frozen (`force_compute_actor.rs:552`)
- 4. A new graph keeps places by identity; new nodes start beside their neighbours (`force_compute_actor.rs:1430`, `saved_layout.rs:156-187`)
- 5. A mostly new graph is laid out afresh (`force_compute_actor.rs:1326-1341`)
- 6. Reset and an emptied graph forget the saved layout (`force_compute_actor.rs:1293`)
- 7. An unreadable file is ignored and the file is not part of the backup (`saved_layout.rs:102-119`, `force_compute_actor.rs:556`)
- 8. The stores are flushed after a sync, successful or not; RocksDB log recycling is off (`github_sync_service.rs:452-477`, `Cargo.toml:348`)
- 9. Start-up asks whether the graph is empty rather than loading it (`main.rs:638`, `src/adapters/oxigraph_graph_repository.rs:837-850`)
- 10. An unchanged ontology is not rebuilt or written again; a forced rebuild is recorded and can be withdrawn (`github_sync_service.rs:1192-1202`, `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs:809`)
- 11. The settlement report tells the truth about a frozen or restored layout (`force_compute_actor.rs:785-803`)
- 12. Re-numbering keeps places, and only a changed graph is sent to the GPU (`graph_state_actor.rs:1106-1119`, `physics_orchestrator_actor.rs`)
- 13. Holds and pins follow the page through a new numbering; a lapsed hold ends; unpinning gives no impulse; the client keeps pins by page (`hold_registry.rs:174-208`, `force_compute_actor.rs:1794-1797`)
- 14. While the graph is loading, REST and the socket say so instead of sending an empty graph (`graph_state_actor.rs:104-107`, `api_handler/graph/mod.rs:233-264`)
- 15. Node numbers stay with the page and are not given to another; constraints follow the same rule (`node_numbers.rs:43-91`, `graph_state_actor.rs:193-198`)
- 16. Analytics results carry the numbering they were computed for and are published only if it still holds; GPU analytics take turns (`node_analytics.rs:58-95`, `clustering_actor.rs:230`)

## What the engine keeps, 2026-12-26 at `1e686a662`

The point under **Differs** is settled: the layout is saved in the step in which it comes to rest, marked as laid out (VC-LAYOUT-SAVE-AT-FREEZE). A layout that the divergence breaker ended is still not saved. The clauses that rest on `force_compute_actor.rs` were read again: 2b keeps its other moments of saving, and restoring, resetting and re-numbering are untouched. They hold. `physics_supervisor.rs` lost two unused delegations only.

## One route for shortest paths, 2026-12-26 at `977f325bd`

`src/actors/graph_state_actor.rs` lost its shortest-path handler, which only read. What is saved, restored and re-numbered is untouched. The clauses hold.

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

`force_compute_actor.rs` changed in one error text, and the physics supervisor starts one actor less. What is saved, when, and who takes it up are untouched. The clauses hold.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

`force_compute_actor.rs` uploads domains without charges and compares the new numbers; the snapshot and its restore are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`force_compute_actor.rs` uploads each node's domain without a charge and compares the four new repulsion factors when settings change. Saving, restoring and forgetting the layout, and the numbering of nodes, did not change. The clauses hold.
