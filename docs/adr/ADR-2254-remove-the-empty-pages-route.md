---
id: ADR-2254
title: Remove the pages route and the metadata actor that nothing filled
date: 2026-12-25
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: [ADR-2097]
superseded_by: []
verified_commit: 0554853f39dcf1680dc20fe1d66938e09c4fb3ad
verified_paths: []
owner: jjohare
review_trigger: Somebody needs a list of pages from the server.
repo: visionclaw
domain: DATA-authority-erasure
evidence_class: source+test
acceptance_boundary: Shows that nothing in this repository sends or reads it. Says nothing of programs elsewhere that call the route.
---

# ADR-2254 — Remove the pages route and the metadata actor that nothing filled

## Context
`GET /api/pages` listed what the `MetadataActor` held. The actor started empty, and only
`UpdateMetadata` could fill it. No code sent that message, so the route always answered with an empty
list. Neither the desktop, the headset client, Codescape nor any script calls it.

## Decision
The route, its handler, the actor and the messages `GetMetadata` and `UpdateMetadata` are removed.
The route answers 404, and still 401 to a request without a signature. The pages somebody may see are in the graph (`/api/graph/data`), behind its
visibility filter. This ends ADR-2097, which kept the actor as a cache.

To bring it back: `git show 0554853f39dcf1680dc20fe1d66938e09c4fb3ad:src/handlers/pages_handler.rs` (the list, with its
visibility rule and tests) and `git show 0554853f39dcf1680dc20fe1d66938e09c4fb3ad:src/actors/metadata_actor.rs`. A new list should read the graph
rather than a second copy.

## Consequences
- One route less to guard, and no answer that says "no pages" where there are some.
- A program outside this repository that called it gets a 404 (unsigned, as before, a 401) instead of an empty list.

## Verification
A search for the route, the actor and both messages over the server, crates, clients, scripts and
tests. `cargo check -p visionclaw-server --all-targets` passes without them.
