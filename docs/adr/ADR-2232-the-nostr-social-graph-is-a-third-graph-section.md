---
id: ADR-2232
title: The Nostr social graph is a third graph section, served as its own process on the frozen wire
date: 2026-12-08
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
owner: jjohare
review_trigger: any `nostr-social-graph` version bump; any change to the V3 record, the V5 envelope or `initialGraphLoad`; the section gaining a published port, a default relay or a new egress target; a proposal to render mutes or reports, to serve per-viewer roots, to add a fourth XR volume, or to join social nodes to the knowledge graph
repo: visionclaw
domain: BASELINE-architecture
depends_on: [ADR-2018, ADR-2019, ADR-2022, ADR-2024, ADR-2143]
amends: []
relates: [ADR-2017, ADR-2188, ADR-2189]
evidence_class:
acceptance_boundary:
---

# ADR-2232 — The Nostr social graph is a third graph section, served as its own process on the frozen wire

> **Proposed 2026-12-08. Nothing is implemented.** The only governing-doc change made with this record is a labelled Proposed subsection in [PROTOCOL-registry](../PROTOCOL-registry.md); the rest are listed under *Amendments due on acceptance*. Plan reviewed with the advisor before drafting (ADR-2134 checkpoint 1); its objections are taken in D1, D7, D9, D10 and I4.

## Context
- Request: offer the Nostr social graph (who follows whom, seen from one root identity) as a graph option on the desktop and in the headset, the way Codescape is offered (ADR-2143).
- Engine: [`nostr-social-graph`](https://github.com/mmalmi/nostr-social-graph), MIT. On crates.io at 0.2.7 (published 2026-12-08, pre-1.0, about 14k downloads; 17 GitHub stars, main development on another git host). It consumes kind 3 (follows), 10000 (mutes), 1984 (reports) and 5 (deletion of reports only), and exposes `SocialGraph`, `set_root`, `get_follow_distance`, a `SocialGraphBackend` trait, `ranking::calculate_page_rank` and a budgeted binary snapshot (docs.rs item list, 0.2.7).
- Its default dependencies are `hex`, `indexmap`, `serde`, `thiserror` and `uuid` (crates.io API). There is no secp256k1 in that set, so **the engine does not verify event signatures**. Its optional `public-snapshot` feature pulls `nostr ^0.44.7`; the root workspace pins `nostr-sdk 0.43.0` (`Cargo.toml:140`).
- Both clients already render a second producer of the frozen V3/V5 wire with no protocol change (PROTOCOL-registry §Second producer; `xr-client/scripts/backend_caps.gd`).
- The XR ring has three fixed volume slots (knowledge, ontology, Codescape) and one frame budget shared in proportion to drawn nodes (XR-client §Volumes). A fourth volume does not fit it.
- Follow lists, mutes and reports are public, and they are still personal data about people who are not our users. `visionclaw_container` mounts `/vault` and holds the RuVector connection string (ADR-2143 A4.1).

## Decision

**D1. A separate section and process.** The social graph lives in its own Cargo workspace at `social/`, with its own lock and target directory, listed in the root `exclude` (`Cargo.toml:26`) and never in `members`. It runs as its own compose service `social` (profile `social`), never inside `visionclaw_container`. The reasons are not Codescape's serde_json one: (a) it parses untrusted public-relay input, which must not run beside `/vault` and the memory store; (b) its crawler needs a `nostr` version free of the root pin. It stays in this repository; it is not a submodule until someone else needs it (ADR-2143 A5 extracted Codescape for reuse).

**D2. Engine pinned behind our own trait.** `nostr-social-graph = "=0.2.7"`, default features only, used from one adapter crate behind a section-owned trait (`FollowGraph`: ingest, root, distance, rank, bounded export). No other crate names the engine. It is not re-ported, and the TypeScript package is not used (Godot cannot run it; Rust-first). The `public-snapshot` feature and the heed backend stay off.

**D3. Ingest verifies everything before the engine sees it.** The section's own crawler reads from an explicit `SOCIAL_RELAY_URLS`; there are no default relays, and that list is the whole egress allowlist. Before `handle_event`, every event has its id and Schnorr signature verified with the `nostr` crate (never hand-rolled). A valid signature is not enough, so the ingest also: keeps only the newest kind 0 and kind 3 per author; refuses `created_at` later than now plus 15 minutes; caps `p` tags per event at 10,000 and refuses a larger count before allocating; and enforces a per-relay rate limit and a process memory ceiling. Pre-crawled snapshots from third parties are not loaded.

**D4. Third producer of the frozen wire.** It emits the V3 record in V5 envelopes and emulates `/wss` with `initialGraphLoad`, as Codescape does. It allocates no tag byte and no flag bit. Pubkeys map to 26-bit ids through a persisted monotonic interner, never a hash (ADR-2024). Node records carry no flag bits.

| V3 field | Social-graph meaning |
|---|---|
| `sssp_distance` / `sssp_parent` | follow distance from the root (0 = root, 1 = followed) and the BFS parent |
| `centrality` | `ranking::calculate_page_rank` over the bounded graph, normalised 0..1 |
| `cluster_id` | follow-distance band (0, 1, 2) |
| `community_id` | 0 (community detection is deferred) |
| `anomaly` | 0 |

Labels are the kind 0 display name, else a shortened npub. Edges are follows only.

**D5. Negative-trust signals stay inside the server.** Mutes, reports and the engine's "overmuted" verdict are used only for its propagation filtering. They are never rendered per person, never sent on the wire and never returned by a route. Showing them is a separate decision.

**D6. One root per instance.** The root is the operator-configured `SOCIAL_ROOT_PUBKEY` (hex, ADR-2022). Changing it bumps the epoch and resends the topology. Per-viewer roots are deferred: one shared layout cannot serve them. Consequence to accept: anyone who can reach the service sees the root's follow graph.

**D7. A bounded graph with no silent cap.** The served graph is distance ≤ 2, at most 30,000 nodes and 180,000 edges (the engine's own mobile budget), highest rank first. `initialGraphLoad` metadata states how many nodes and edges were left out. The headset draws through the existing per-volume edge ceiling and reports the shortfall in the existing HUD "not drawn" count; there is no separate XR tier.

**D8. Data posture.** The store is a disposable derived projection (ADR-2017): the engine's binary snapshot on a private volume, nothing else. No write reaches Oxigraph, the vault or RuVector, and the process refuses to boot with `RUVECTOR_PG_CONNINFO` set (ADR-2143 I8). It holds no signing key. NIP-09 deletions of an author's kind 0 and kind 3 are honoured at ingest, as well as the engine's own handling for reports. An author not re-observed within 90 days is dropped on the next snapshot write. Erasure on request is deleting the author from the snapshot; erasing everything is deleting the volume. Social nodes are not joined to knowledge-graph identities in this record.

**D9. Desktop.** A "Social graph" link sits beside the Codescape link in Layers (ADR-2189), to `/social/`. Phase P0 first tests whether the Codescape web client renders this server when pointed at it (it needs `/api/health`, `/api/graph/snapshot`, `/ws/positions` and `/ws/events`). If it does, the desktop surface is that client built with a section profile; if it is too bound to code-graph features, the section ships its own bundle under the same import-isolation rule (ADR-2143 I9). No path import crosses between bundles in either case.

**D10. Headset.** `social` is a third backend mode, shown **in the Codescape slot** through the existing backend switch (`XR_BACKEND_MODE=social`, `XR_SOCIAL_WS`). It is not a fourth volume. `backend_caps.gd` gets an explicit `social` entry that grants no knowledge-server surface, because an unknown mode is treated as VisionClaw and granted everything (`backend_caps.gd:97-104`). The drag refusal and path-prefix logic keyed on the string `"codescape"` (`backend_connection.gd:84-87`) become capability checks. The palette is keyed to follow distance.

**D11. Layout and publication.** Layout is CPU force-directed, in the section's own code. `:4200` binds to loopback by default. It is not proxied on the dev nginx and not published to the LAN until NIP-98 is required on every route, or the owner records a waiver here (the ADR-2143 A2 gap 4 lesson).

## Invariants (proposed; each needs a test that runs in the default suite)

| # | Invariant |
|---|---|
| I1 | No ontology, vault, Oxigraph, RuVector, Solid or VisionClaw-server crate in the section's build graph; `visionclaw-wire` from crates.io is the only estate crate |
| I2 | An event with a wrong id or signature never reaches the engine (forged kind 3 fixture) |
| I3 | A future-dated, oversized or older-than-held list is refused before allocation |
| I4 | No mute, report or overmuted datum appears in any frame or route response |
| I5 | Records are byte-identical to the frozen fixtures; ids are interned, stable across a restart, and never wrap |
| I6 | The process exits at boot when `RUVECTOR_PG_CONNINFO` is set; outbound connections go only to `SOCIAL_RELAY_URLS` (a network-level test, not compose non-publication) |
| I7 | `BackendCaps.for_mode("social")` grants none of the knowledge-server surfaces |

## Consequences
- **Gained.** A third graph on both clients with no wire change. The engine can be bumped or replaced by editing one adapter. The canonical store holds no third-party social data.
- **Costs.** A third lock, target directory and compose service. A crawler to operate and rate-limit. A pre-1.0 single-maintainer dependency, pinned exactly, with an audit step on every bump. In the headset the social graph displaces Codescape while selected.
- **Forbidden.** Default relays; unverified ingest; third-party snapshots; rendering or exporting negative-trust signals; writing follows into Oxigraph; a new tag byte, flag bit or wire format; LAN publication before D11's gate.
- **Open, for the owner.** The root pubkey and relay list for the first instance. Whether 90 days is the right retention bound. Whether the UK data-protection position (public data, third-party subjects, legitimate-interest basis) needs a written assessment before P1 crawls beyond distance 1.

## Alternatives rejected
- **The TypeScript library in the browser.** No headset path, a second implementation of the wire, and against Rust-first.
- **Follows as RDF in Oxigraph.** It puts third-party personal data in the canonical store and under its backup and erasure duties (DATA-authority-erasure), for a view that is disposable.
- **The root workspace or `visionclaw_container`.** Untrusted relay input beside `/vault`; a `nostr` version tied to the root pin.
- **A hosted third-party graph server or snapshot.** Edges we cannot verify, and an egress target we do not control. The upstream server crate is also not on crates.io.
- **A fourth XR volume now.** The ring, its acceptance tests and the shared frame budget are built for three slots; that is its own XR decision.

## Phase plan
| Phase | Ships | Evidence that must exist |
|---|---|---|
| P0 Spine | workspace, exact pin, adapter trait, interner, wire mapping, isolation test, the Codescape-client spike of D9 | I1, I2, I3, I5 green in the default suite; the forged-event and hostile-count fixtures; the spike's written result |
| P1 Desktop | crawler, CPU layout, `:4200` routes, `/ws/positions`, Layers link | node and edge counts with the left-out totals; a screenshot; I4 and I6 green; id stability across a restart |
| P2 Headset | `/wss` emulation, `social` backend mode, capability entry, palette | I7 green; XR wire tests decode captured frames; a headset run with the frame rate recorded |

LAN publication is not a phase; it waits on D11's gate.

## Amendments due on acceptance
BASELINE-architecture (subsection and one invariant, as for Codescape); PROTOCOL-registry (promote the Proposed subsection to "Third producer"); XR-client (third backend mode); DATA-authority-erasure (the derived projection and its retention); the Codescape row style in `docs/adr/PREAMBLE.md`.

## Verification
None: `implementation_status: none`. The upstream facts in Context were read on 2026-12-08 from the crates.io API (versions, licence, dependencies, features), the docs.rs 0.2.7 item list and the upstream README. Repository citations are at `fc6ead2e0`.
