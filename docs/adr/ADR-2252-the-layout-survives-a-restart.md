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
verified_commit: 6990f052c14f12f4d96bd59dbe00022bc95ac6f3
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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 16 clauses hold, 1 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- The end of the first layout does not save it; the next save is up to 30 s later (`force_compute_actor.rs:609`). (VC-LAYOUT-SAVE-AT-FREEZE) *(Settled at `1e686a662`; see "Read since".)*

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`1e686a662`, what the engine keeps.** The point under **Differs** is settled: the layout is saved in the step in which it comes to rest, marked as laid out (VC-LAYOUT-SAVE-AT-FREEZE). A layout that the divergence breaker ended is still not saved. The clauses that rest on `force_compute_actor.rs` were read again: 2b keeps its other moments of saving, and restoring, resetting and re-numbering are untouched. They hold. `physics_supervisor.rs` lost two unused delegations only.
- **`977f325bd`, one route for shortest paths.** `src/actors/graph_state_actor.rs` lost its shortest-path handler, which only read. What is saved, restored and re-numbered is untouched. The clauses hold.
- **`d244bb982`, one writer for the constraints on the card.** `force_compute_actor.rs` changed in one error text, and the physics supervisor starts one actor less. What is saved, when, and who takes it up are untouched. The clauses hold.
- **`d40acfde3`.** `force_compute_actor.rs` uploads each node's domain without a charge and compares the four new repulsion factors when settings change. Saving, restoring and forgetting the layout, and the numbering of nodes, did not change. The clauses hold.
- **`69b3c73b4`, GPU errors, contexts and reductions.** `force_compute_actor.rs` changes how speed, energy and anomalies are read. What is saved, when, and what is taken back at a start did not change. The clauses hold.
- **`7e3f4b48e`, inferred links, refused holds and test cards (2026-12-28).** `github_sync_service.rs` now removes outdated inferred links and reasons those between public pages over the anonymous view; flushing the store and adding corpus classes did not change. `force_compute_actor.rs` refuses a hold on a node in another hand and drops a flag nothing read at a divergence trip; a halted layout is still not saved, and saving, restoring, resetting and renumbering did not change. `physics_supervisor.rs` changed only a test. The clauses hold.
- **`49bc08afa`, the box of a graph and quieter logs (read 2026-12-28).** `force_compute_actor.rs`: messages that repeat while the layout runs moved from `info` to `debug`; nothing else changed. The clauses hold as before.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `force_compute_actor.rs`: each finished step also says whether anything is under way and how fast the fastest node gets away; a node let go is followed until it is home, and the layout does not rest before; changed community settings wake the layout. Forces, ranks, constraints, the saved layout and the frozen layout are untouched. The layout is saved by a timer, which goes on while it rests. The other clauses hold as before.
- **`9bb6e66ef`, erasing co-analysis candidates (read on 2026-12-29).** `github_sync_service.rs`: at its end a sync also erases from the co-analysis store, if there is one, what names a page that is private or gone (ADR-2280, proposed). Flushing the graph store, adding corpus classes and the saved layout did not change. The clauses hold.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. They touch different listed files, main `force_compute_actor.rs` and ours `github_sync_service.rs`. The erasure at the end of a sync asks nothing of the engine and sends it nothing, so it neither wakes a layout at rest nor waits for one. Nothing new for the clauses.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `github_sync_service.rs`: after its erasure a sync adds one fixed sentence to its notes if something in the co-analysis store cannot be read; it names nothing. Flushing the graph store and the saved layout did not change. The clauses hold.
- **`6990f052c`, a debug line (read on 2026-12-29).** `graph_state_actor.rs`: reading the graph is no longer logged at debug. Nothing else in the file changed. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-24, `6fd931a29`.** Clusters kept from earlier runs are used only for the graph numbering they were read from.
- **2026-12-25, `18d6610f7`.** A card test holds new positions, the last good ones and a busy card. It has not run on a card yet.
- **2026-12-25, `b00545810`.** Not run on a card yet: the two card tests of a layout that ran away.
- **2026-12-25, `24242e0bd`.** `github_sync_service.rs`: a graph store that was emptied is filled again by the next sync. The saved layout is a file of its own and not touched by it. How a sync treats positions is as before.
- **2026-12-26, `aff2c40ff`.** Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Earlier wording.** This entry replaced 77 sections on 2026-12-26; 58 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2252-the-layout-survives-a-restart.md`; a pointer elsewhere in this record to a re-verification means that text.
