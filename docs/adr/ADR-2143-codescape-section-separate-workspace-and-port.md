---
id: ADR-2143
title: Codescape is a separate section with its own Cargo workspace, its own port and a tested isolation boundary
date: 2026-10-17
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [codescape, docs/PROTOCOL-registry.md]
owner: jjohare
review_trigger: a graphicle rev bump; any change to the V3 record, the V5 envelope or 0x23; Codescape gaining a compose service, a published port or a new egress target; a proposal to merge the workspace into the root
repo: visionclaw
domain: BASELINE-architecture
depends_on: [ADR-2018, ADR-2019, ADR-2024, ADR-2141, ADR-2142]
amends: []
relates: [ADR-2135]
---

# ADR-2143: Codescape is a separate section with its own Cargo workspace, its own port and a tested isolation boundary

## Context
- Intent: humans and agents work together by voice over a near-real-time 3D view of a codebase, seeing who is touching what as it happens. Codescape is that section.
- The code-graph engine is graphicle (Apache-2.0, `graphicle@003f9360:crates/graphicle-graph/Cargo.toml:11`). It is consumed as a pinned git dependency at rev `003f93605d895ed69f0cf06690dd296474385b99` (`crates/codescape/Cargo.toml:40`) and is not re-ported.
- graphicle turns on serde_json `arbitrary_precision` and `preserve_order` (`graphicle@003f9360:crates/graphicle-graph/Cargo.toml:54`). Cargo unifies features across a workspace, so in the root workspace this would change `serde_json::Number` for every VisionClaw crate. VisionClaw has 13 `serde(untagged|flatten)` sites outside `crates/codescape` (grep, this revision). graphicle also pins `smallvec =1.16.1` and `unicode-normalization =0.1.22` (`crates/codescape/Cargo.toml:62-63`).
- Two clients already decode the frozen 52-byte V3 record and the V5 envelope (ADR-2018). The XR client connects to `/wss` (`xr-client/scripts/graph_scene.gd:72`) and takes its topology from an `initialGraphLoad` text frame (`xr-client/rust/src/binary_protocol.rs:163,239`). Wire ids are 26 bits (ADR-2024, `crates/codescape/codescape-model/src/ids.rs:16`), so hashing 100k+ symbol keys into that space would collide.
- `visionclaw_container` mounts `/vault`, the knowledge corpus (`docker-compose.unified.yml:201`), and only `agentbox/schema` of agentbox (`:182`). Code that runs there can read the corpus.

## Decision
1. **Separate workspace.** Codescape is its own Cargo workspace at `crates/codescape/`, with its own `Cargo.lock` and its own target dir (`crates/codescape/Cargo.toml:1-20`). It is never a member of the root workspace.
2. **Five crates, cut by I/O.**
   - `codescape-model` (pure types, ids, LOD, wire mapping)
   - `codescape-ingest` (the only crate that uses graphicle)
   - `codescape-layout` (CPU Barnes-Hut oracle; `cuda` feature for the GPU)
   - `codescape-collab` (pure actors, heat, floor, grammar)
   - `codescape-server` (actix: every network adapter)
   
   A sixth crate needs a Codescape wire format, which item 4 forbids.
3. **Ports.** `:4100` serves clients. `:4101` is the hook-ingest listener: bearer token, never published, reachable only on `visionclaw_network`.
4. **No new wire format.** Codescape produces the frozen V3 record inside V5 envelopes on `/ws/positions`. From P4 it also emulates `/wss`, so the XR client runs unchanged. It honours `0x34` acks for pacing (ADR-2141) and sends agent activity as `0x23` with the existing `AgentActionType` values (ADR-2019).
   - Code nodes carry no flag bits.
   - Actors carry `0x8000_0000`.
   - Bit 29 stays free.
5. **Interned ids, never hashed.** A persisted interner allocates ids monotonically and never reuses one within an epoch. A full re-extract bumps the epoch and resends the topology.
6. **Field mapping.**

   | V3 field | Code-graph meaning |
   |---|---|
   | `community_id` | Leiden community, stable-matched |
   | `cluster_id` | crate / top-level directory |
   | `centrality` | importance 0..1 |
   | `anomaly` | activity heat 0..1 |
   | `sssp_distance`/`sssp_parent` | BFS hops and parent from the focus |

   The mapping lives in `codescape-model/src/wire.rs:32-50`.
7. **GPU.** The GPU path uses visionclaw-gpu's build-compiled PTX through a thin cust 0.3.2 driver. It asserts `c_params` = 212 bytes and the kernel arities, and **refuses fallback-provenance PTX** (amended 2026-10-17, see Amendment A1) (finding F, `docs/evidence/codescape/P0/finding-F-stale-fallback-ptx.md`). CPU Barnes-Hut is the fallback and the conformance oracle (ADR-2061 pattern), with the threshold set in Amendment A1.
8. **Isolation from the knowledge-work system** is enforced as four tested layers:
   - **build graph:** no ontology, memory-cloud, vault, Oxigraph, Postgres, RuVector, Solid or VisionClaw-server crate
   - **egress:** one allowlist covering nemotron-asr, pocket-tts, the Loom door and, from P6, `/v1/voice-intent`
   - **filesystem:** its own compose service, with no `/vault`, `data/markdown` or `visionclaw-data`
   - **client:** `client/src/codescape/**` imports only three, R3F, react, its own modules and `client/src/types/binaryProtocol.ts`
   
   The process never receives `RUVECTOR_PG_CONNINFO`.
9. **Voice and dispatch.** Voice is push-to-talk with a single floor: nemotron-asr for recognition, pocket-tts for speech, and the Loom door for out-of-grammar parsing. Every action is a typed `Command` before it runs, and LLM output that fails the schema is spoken, never executed. Agent dispatch happens only as a browser-signed kind-31402 relayed to `/v1/voice-intent`. Codescape holds no signing key.

## Invariants

Citations refreshed to the working tree on 2026-10-17 (A2); the audit column is the A2 cross-vendor verdict.

| # | Invariant | Enforced by | Audit (A2) |
|---|---|---|---|
| I1 | No forbidden crate in the resolved Codescape build graph (default features; the `cuda` graph is covered from P2) | `codescape-server/tests/isolation.rs:12-33,99-112`; negative control `:114-154` | ACCEPT-WITH-GAP (A2 gap 1) |
| I2 | Records are byte-identical to the frozen fixtures: 52 B, `cluster@36`, `anomaly@40`, `community@44`, `centrality@48`, V5 = 1+8+52n | `codescape-model/src/wire.rs:141-171`; fixtures via `#[path]` `:18-19` | ACCEPT-WITH-GAP |
| I3 | Actors carry `AGENT_FLAG`; code records carry none | `wire.rs:29,40,53-57`; test `:173-178` | ACCEPT-WITH-GAP (A2 gap 2) |
| I4 | `0x34` ack bytes equal the shared fixture | `wire.rs:180-191` | ACCEPT-WITH-GAP (A2 gap 2) |
| I5 | Ids are monotonic and stable, survive a byte and a serde round trip, exhaustion errors instead of wrapping, and a hostile count is refused before allocation | `codescape-model/src/ids.rs:38,56-71,182-184`; tests `:221,237,249,274,287,304,315` | ACCEPT-WITH-GAP (fixed in A2) |
| I6 | The Codescape lock never merges with the root lock | `crates/codescape/Cargo.toml:12-20` (own `[workspace]`); root `Cargo.toml:2-18` lists members explicitly and excludes it | ACCEPT-WITH-GAP |
| I7 | PTX is refused unless `c_params` is 212 B, the launched kernels' arities match and the build manifest says `provenance=compiled` with a content tag matching the file | `codescape-layout/src/abi.rs:31,37-41,100,184-206`; tag check `cuda.rs:459-472` | ACCEPT-WITH-GAP (A2 gap 3) |
| I7a | GPU layout conforms to the CPU oracle at the A1 thresholds | **Not an invariant (A2.1).** The opt-in test `codescape-layout/src/cuda.rs:1077-1078` `gpu_conforms_to_cpu_oracle` (env gate `:985,987`) is a required P2 gate step | REJECT |
| I8 | `RUVECTOR_PG_CONNINFO` set → the server exits 2 at boot | `codescape-server/src/config.rs:15,212`, `main.rs:47,52`; test spawns the binary `tests/isolation.rs:156-187` | ACCEPT-WITH-GAP |
| I8a | Egress allowlist; no `/vault` mount | Not enforced (A2.2). Compose non-publication is not an egress boundary | REJECT |
| I9 | `client/src/codescape/**` reaches no file outside itself except `client/src/types/binaryProtocol.ts`, and only allowlisted packages | `client/src/codescape/src/__tests__/isolation.test.ts:18-21` (roots, allowlists), `:73-112` (graph walk), `:114-117` (the shared file is used only from tests) | enforced since A2 |
| I10 | No git dependency on the VisionClaw repository from any Codescape crate (its history is 72 GB) | **Not enforced yet (A5).** Holds trivially at `098d3ff98`, where the only links are path dependencies. Planned check: `cargo metadata` in the Codescape workspace lists no `git+` source pointing at the VisionClaw repository | added by A5 |

## Consequences
- **Gained.** Both existing clients render Codescape without a protocol change. Codescape can bump graphicle, tree-sitter or tokio without touching the lock VisionClaw ships from. The model tests run with no GPU, no network and no graphicle compile (`cargo tree -p codescape-model` shows no graphicle). Collab and the CPU layout are built to the same rule (`cargo tree -p codescape-collab` also shows none).
- **Costs.** A second lock, a second target dir with its own cold compile, and a compose service to maintain. graphicle's non-optional neo4rs and redis (`graphicle@003f9360:crates/graphicle-graph/Cargo.toml:134-135`) compile in as dead code. This is a supply-chain cost (ADR-2137) rather than a breach, and it is the reason the build-graph ban targets estate crates and not those two.
- **Forbidden.** Codescape must not:
  - serve any knowledge route; `/api/memory-cloud/*`, `/api/analytics/*`, `/api/graph/fold` and `/api/canary/*` return 404
  - claim a tag byte or a flag bit
  - hash ids
  - adopt the ADR-2135 agents-at-centroid layout; agents sit at the node they are touching
- **Revisit if:**
  - a supply-chain audit requires graphicle's dead dependencies gone (that triggers a fork with them made optional)
  - XR measurements miss the headset budget (`xr-client/rust/src/frame_budget.rs:43`, 100k triangles) even at file tier
  - VisionClaw changes the V3 record

## Alternatives rejected
- **Root workspace, permanently inside `visionclaw_container`.** `arbitrary_precision` would unify into every root build. That container mounts `/vault`, so isolation would be a convention rather than a property. Every Codescape bump would also churn the shipped lock.
- **A new wire format.** It would fork three decoders, which ADR-2018 and ADR-2019 exist to prevent, in exchange for desktop-only richness that JSON on `/ws/events` already carries.
- **Force-directed edge bundling.** It costs O(E²·iterations) and is unstable under live edits. Tiered aggregated edges give the decluttering without that cost.
- **Stress majorisation.** It needs APSP. The landmark-APSP host path was removed deliberately and is refused under NFR-7 (`crates/visionclaw-gpu/src/cuda_sources/gpu_landmark_apsp.cu:20-25`); it must not come back. Edge weights, cluster cohesion and a hierarchical seed give the structure instead.

## Phase plan
Evidence lives under `docs/evidence/codescape/<phase>/`.

| Phase | Ships | Evidence that must exist |
|---|---|---|
| P0 Spine | workspace, lock, model types, isolation test, this record | `cargo test -p codescape-model` green; the isolation test passes and catches an injected dependency; no graphicle in the model tree |
| P1 Pixels | ingest, CPU layout, `:4100` REST, `/ws/positions`, `/ws/events`, desktop bundle, 404 list, RuVector boot refusal | snapshot counts; a screenshot; p50/p95 frame time; zero interner collisions; id stability across a restart |
| P2 GPU + live + own service | cust engine, PTX ABI and provenance tests, `codescape` compose service, live patching, partial V5 | the PTX test fails on the stale fallback; GPU-vs-CPU k-NN overlap at the A1 thresholds, shown by the committed output of `CODESCAPE_GPU_TESTS=1 cargo test -p codescape-layout --features cuda -- --ignored gpu_conforms_to_cpu_oracle` (required step, A2.1); an egress test (A2.2); `docker inspect` shows no `/vault`; edit-to-visible ≤ 1 s |
| P3 Presence + scale | agentbox activity hook (its own agentbox ADR), `:4101` ingest, halos, LOD L0-L2, picking, timeline | a live session lights nodes; `:4101` returns 401 without a token and is unreachable from the LAN; 100k-node frame trace |
| P4 XR | `/wss` emulation, `initialGraphLoad` at file tier, `0x23`, ack pacing | **Partly landed in P1:** `xr-client/rust/tests/codescape_wire.rs` decodes frames captured from the running server with the Godot client's own parsers (`parse_initial_graph`, `decode_position_frame_with_sequence`, `decode_agent_action_frame`): 3 passed, raw output in `docs/evidence/codescape/P1/gate-xr-wire-raw.txt`. `docs/XR-client.md` documents Codescape as a second server (`XR_BACKEND_WS`). Headset run done 2026-10-17 21:48Z (`docs/evidence/codescape/P1/xr-headset-run.txt`): the Godot client on SteamVR received the file-tier topology, applied positions and rendered at 90 FPS. A4 added the `/ws/presence` shim (`codescape-server/src/routes/presence.rs`, `xr_presence.rs`); the headset in Codescape mode on `:3001` joined it on 2026-10-18 with no retries. Still open: the empty agent hover label. |
| P5 Voice | `/ws/voice`, floor, grammar, Loom fallback, TTS, captions | ≥ 60 grammar goldens; WAV → Command end to end; floor contention; an invalid LLM output is never executed |
| P6 Publish + dispatch | TLS and NIP-98 on every route, pubkey allowlist, published `:4100`, 31402 relay | unsigned request → 401; `crossOriginIsolated` over LAN HTTPS; a dispatched aoe session flows back into the graph |

## Amendment A1 (2026-10-17): layout conformance threshold and ABI guard
Amended before first commit, on measured P1/P2 evidence (`docs/evidence/codescape/P1/README.md`, reported by the layout and server workers).
1. **Conformance threshold.**
   - **Files:** k-NN overlap ≥ 0.9.
   - **Symbols:** overlap ≥ (CPU self-baseline) − 0.1, where the self-baseline is the CPU engine run against itself with a 10% smaller `dt`.
   
   The original single threshold of 0.9 at symbol level is not a property any engine can satisfy. On a 2k-symbol graph, CPU against CPU scores only 0.749 on symbols and 0.982 on files, because a different integrator reshuffles symbols inside a file without moving the file. Measured GPU against CPU: 0.752 on symbols and 0.975 on files. Enforced by I7a.
2. **ABI guard.** PTX is refused unless all three hold:
   - `c_params` is 212 bytes
   - the five kernel arities match: `force_pass_kernel` 30, `integrate_pass_kernel` 24, `build_grid_kernel` 9, `compute_cell_bounds_kernel` 5, `cluster_cohesion_kernel` 13
   - the build manifest records `provenance=compiled` with a matching tag
   
   Enforced by I7.
3. **Boot refusal test.** The `RUVECTOR_PG_CONNINFO` check spawns the server binary and expects exit 2. It no longer asserts on the test runner's own environment, which agentbox sets everywhere. Enforced by I8.
4. **Open items against the scale targets** (design review §10), from the reported P1 numbers:
   - **GPU step ≤ 5 ms at 100k: missed.** Measured 7.8 ms, of which the kernels take 1.7 ms.
   - **Cold settle ≤ 10 s at 100k: missed.** Measured 13.7 s on the GPU over 1475 steps; the CPU takes 56.6 s.
   
   The identified cause of both is host-side work per step, not the kernels. They stay open until that is removed and re-measured.

## Amendment A2 (2026-10-17): cross-vendor evidence audit
The audit was run by Codex gpt-6-astra and returned at 2026-10-17T20:30Z, anti-fox verified. The verdicts are recorded per invariant in the table above. The full verdicts and the raw gate output are in `docs/evidence/codescape/P1/README.md` §Cross-vendor audit and `docs/evidence/codescape/P1/gate-raw.txt`.
1. **I7a is not an invariant.** An opt-in `#[ignore]` test proves nothing unless someone runs it, and the default `cargo test --workspace` in `gate-raw.txt` does not build the `cuda` feature. The P2 gate therefore requires this command, with its output committed:
   ```
   CODESCAPE_GPU_TESTS=1 cargo test -p codescape-layout --features cuda -- --ignored gpu_conforms_to_cpu_oracle
   ```
2. **I8a is rejected because nothing enforces it.** Compose non-publication is not an egress boundary. A container that is not published can still open outbound connections. I8a stays open until P2 ships an egress test.
3. **I9 is now enforced.** The vitest suite `client/src/codescape/src/__tests__/isolation.test.ts` walks the import graph from every source file under `client/src/codescape` and fails on two things:
   - any import that resolves outside that directory, except `client/src/types/binaryProtocol.ts` (`:20,96-97`)
   - any package that is not on `ALLOWED_PACKAGES` (`:21,106-108`)

   The allowlist is wider than decision 8 states. It also admits `react-dom/client`, `@react-three/drei`, `three/examples/jsm/*`, `vitest`, `vite`, `@vitejs/plugin-react` and `node:*`. The gate run passed 3 of 3 tests (`gate-raw.txt`, vitest section).
4. **A1.2 narrowed (correction).** The code checks three kernel arities, not five: `force_pass_kernel` 30, `cluster_cohesion_kernel` 13 and `integrate_pass_kernel` 24 (`codescape-layout/src/abi.rs:33-41`). `build_grid_kernel` and `compute_cell_bounds_kernel` are no longer launched because the spatial grid is built on the host (`:35-36`). I7 is reworded to "the launched kernels".
5. **Open gaps, recorded verbatim from the audit:**
   1. I1 scans package names only; a vendored or renamed implementation passes.
   2. I3/I4 are helper-level tests, a second encoding path could bypass.
   3. I7 accepts a hand-authored manifest saying provenance=compiled.
   4. OpenAccess on :4100 is honestly reported as "auth":"open" but publishing 4100 to the LAN exposes all open capabilities until P6 NIP-98.
   5. Bearer scheme match is case-sensitive for "Bearer"/"bearer" only (RFC says case-insensitive) and trims whitespace.
   6. RateLimiter is one shared bucket per instance, no constructor validation.

   Where each gap sits in the code:
   - gap 1: `isolation.rs:79-97`
   - gap 3: the tag at `cuda.rs:462` is a content hash any author can compute
   - gap 4: `auth.rs:120-132`, `routes/mod.rs:67`
   - gap 5: `auth.rs:78-82`
   - gap 6: `auth.rs:147-161`

   **Gap 4 mitigation.** `docker-compose.unified.yml:477-482` binds `:4100` to `127.0.0.1` by default. Setting `CODESCAPE_PUBLISH_ADDR=0.0.0.0` exposes it on the LAN, and that must not be done before P6.
6. **Fixed in response to the audit.** At the time of A2 `crates/codescape/` was not yet committed, so these fixes were cited at their working-tree lines (the tree has since been committed in `b63068e3d` and later):
   - `IdInterner::from_bytes` refuses a count larger than the remaining bytes can hold, before it reserves memory (`ids.rs:178-186`). Test: `:273-284`.
   - `Deserialize` rebuilds the index through `#[serde(from = "RawInterner")]` (`ids.rs:38,47-71`). Test: `:286-301`.
   - The isolation negative control now fails when its fixture is missing, where it used to skip (`isolation.rs:122-128`).
   - The offline-to-online `cargo metadata` retry now prints the offline diagnostic (`isolation.rs:53-59`).

## Amendment A3 (2026-10-18): token readability; default-on reverted

The compose-managed service could not read its ingest token on first start: a compose file
secret is a bind mount keeping the host's uid 1000 / 0600, and the server runs as root with
`cap_drop: ALL`. The service now adds `DAC_READ_SEARCH` only. A change to make Codescape part
of the dev profile and publish `:4100` on all interfaces was prepared and then reverted at the
operator's request; the opt-in `CODESCAPE=1` path and the loopback default (A2 gap 4) stand.

## Amendment A4 (2026-10-18): shared-port access through the dev nginx

The operator asked for Codescape to be reachable from a laptop as `http://<host>:3001/codescape/`
and for a mode switch in both clients, keeping the earlier ports (A3's default-on change stays
reverted). Decisions, taken with the advisor:

1. **Network peer, never a co-tenant.** The dev nginx inside `visionclaw_container` reaches
   Codescape only as the compose service `codescape:4100`, resolved lazily through Docker DNS
   (`nginx.dev.conf`, `resolver 127.0.0.11`), so nginx starts and answers 502 when the service is
   down. No Codescape process, binary or build target exists in `visionclaw_container`; running it
   there under supervisord was rejected because that container mounts `/vault` and carries the
   RuVector connection string, which would make §8's isolation a convention rather than a property.
   The release binary runs inside `visionclaw_container` only for the P1 evidence sessions.
2. **Owner decision: dev-LAN publication.** `:3001` is already published on every interface in dev,
   so `/codescape/` on it is a deliberate LAN exposure of an open-auth service, requested by the
   owner on 2026-10-18 and recorded here as the A2 gap-4 waiver for dev only. Prod nginx is
   untouched; note that prod's SPA fallback answers `200` with the VisionClaw page at `/codescape/`,
   not `404`. P6 (NIP-98) remains the gate for prod.
3. **Proxy mechanics.** One `^~ /codescape/` location with a `rewrite ... break` strips the prefix
   (a variable upstream with a trailing-slash `proxy_pass` would replace the whole URI), forwards
   `Host`, `X-Forwarded-Host/Proto/For/Prefix`, keeps WebSockets open (3600 s), and hides the
   upstream's COOP/COEP/CORP so the browser sees exactly one copy of each (a duplicate parses as
   `unsafe-none` and defeats cross-origin isolation). `/codescape` without a trailing slash
   redirects, because the bundle's relative asset paths otherwise resolve outside the prefix.
4. **Server trust.** `--trust-proxy` makes the server read the forwarded host for the same-origin
   check, the forwarded proto/host/prefix for its public URL, and the last forwarded-for hop (the one nginx appends; the first is client-supplied and
   rotatable) for rate limiting; off by default. `--trust-proxy-from` (env `CODESCAPE_TRUST_PROXY_FROM`; IPs, CIDRs or
   hostnames re-resolved every 60 s) narrows trust to the nginx peer, so a sibling container on the
   compose network sending the same headers is treated exactly as trust off (tests in
   `codescape-server/src/proxy.rs`). Listing peers never switches trust on by itself; the list
   without `--trust-proxy` is a boot error. The compose service sets both, naming the VisionClaw
   container. `X-Forwarded-Prefix` from a trusted peer takes precedence over
   `--public-path-prefix`; a malformed value falls back to the flag.
5. **Mode switches.** The desktop client derives its base from a `/codescape` first path segment
   and shows a VisionClaw link only when served under the prefix; the VisionClaw control bar gains
   a Codescape button (`codescape/`). The XR HUD gains a Backend toggle that appends `/codescape`
   to the configured `ws` base, and the server adds a `/ws/presence` shim speaking the XR
   handshake so the headset stops retrying.

## Amendment A5 (2026-10-18): Extraction to a standalone repository (in progress)

Status: **in progress**. Plan approved with the advisor on 2026-10-18. Citations in this amendment
are at `098d3ff98`; the I1-I9 citations above are as of A2, and the `abi.rs` ones have since shifted
by one line. They are refreshed with the next `verified_commit` bump.

**Context.** Codescape is reusable outside VisionClaw, but two couplings tie it to this tree:
- `codescape-layout/Cargo.toml:25` takes `visionclaw-gpu` as an optional path dependency (the
  `cuda` feature) for its build-compiled PTX.
- `codescape-model/src/wire.rs:18-19` reads the frozen wire fixtures from
  `visionclaw-protocol/src/wire_fixtures.rs` through `#[path]`.

A git dependency on VisionClaw instead would pull a 72 GB history into every Codescape build.
Licences are uniform today (`license.workspace`, `crates/codescape/Cargo.toml:26`, AGPL-3.0-only).
`codescape-model` depends only on serde, serde_json and thiserror, and `codescape-collab` adds only
`codescape-model`, so the split below needs no code move.

**Decision.**
1. **Repository.** Codescape moves to `DreamLab-AI/codescape`, mounted in VisionClaw as a git
   submodule at `codescape/`. History is a fresh import whose first commit cites the VisionClaw
   range `b63068e3d^..098d3ff98`.
2. **Licence split.** `codescape-model` and `codescape-collab` become MIT OR Apache-2.0;
   `codescape-ingest`, `codescape-layout`, `codescape-server` and the client stay AGPL-3.0-only.
   No permissive crate depends on an AGPL crate.
3. **One wire source.** The frozen record and its fixtures move to a new MIT OR Apache-2.0 crate,
   `visionclaw-wire`. `visionclaw-protocol` re-exports it, so there is still exactly one source,
   and `codescape-model` depends on it from crates.io in place of the `#[path]` include.
4. **PTX at runtime.** The CUDA PTX becomes a runtime artefact loaded from `CODESCAPE_PTX_DIR`, and
   the path dependency on `visionclaw-gpu` goes. The ABI checks carry over unchanged: `c_params`
   212 B (`abi.rs:32`), the launched-kernel arities (`:37-41`) and `check_ptx_abi` (`:101`). The
   provenance check changes mechanism: today it proves the PTX is the artefact `visionclaw-gpu`
   baked in at build time and errors without that path (`cuda.rs:461-483`); after extraction
   `check_provenance` (`abi.rs:185`) must bind the file in the directory to a manifest written by
   the `visionclaw-gpu` compile. A directory-loaded manifest widens A2 gap 3 (a hand-authored
   manifest is accepted), so the directory must be read-only and owned by the build.
5. **Deployment stays here.** The `codescape` compose service and the nginx `/codescape/` location
   remain in VisionClaw and repoint their mounts at the submodule. The build currently reads
   `/app/crates/codescape` (`docker-compose.unified.yml:477`, `scripts/codescape-entrypoint.sh:10,41`).
   The dogfood view (`docker-compose.unified.yml:489`) then no longer contains the Codescape sources
   unless `codescape/` is added to it.
6. **Publish order:** `visionclaw-wire`, then `codescape-model`, then `codescape-collab`.
   `codescape-ingest` cannot go to crates.io while graphicle is a git dependency
   (`crates/codescape/Cargo.toml:40`); it waits until graphicle is published.

**Alternatives rejected.** A git dependency on VisionClaw, for its 72 GB history. Copying the
fixtures into `codescape-model`, because two copies drift, which ADR-2018 exists to prevent.

**Amends on completion.** Decision 1 (path `crates/codescape/` becomes the `codescape/` submodule),
Decision 7 (build-compiled PTX becomes PTX loaded from `CODESCAPE_PTX_DIR`) and I2 (fixture source
becomes `visionclaw-wire`). Those texts are not edited until the steps below land.

**Invariant added:** I10, recorded as not yet enforced.

**Steps** (ticked by the queen as they land):
- [x] `DreamLab-AI/codescape` created; fresh import citing the VisionClaw range (2026-10-19: submodule `codescape/` at `9b8d5de`, first commit `235d9a5` "import Codescape from VisionClaw cac36a028")
- [x] licence fields split; check that no permissive crate depends on an AGPL crate (2026-10-19: `codescape-model` depends only on crates.io `visionclaw-wire`, `codescape-collab` only on `codescape-model`; both ship `LICENSE-MIT` and `LICENSE-APACHE`; no permissive crate depends on an AGPL one; reviewer pass over the branch)
- [x] `visionclaw-wire` extracted and re-exported by `visionclaw-protocol`; fixtures byte-identical (2026-10-18: `-p visionclaw-wire` 8 + 2 doctests, also `--no-default-features`; `visionclaw-protocol` 25; XR wire tests 25; `codescape-model` `#[path]` include replaced by the crate)
- [x] PTX loaded from `CODESCAPE_PTX_DIR`; I7 tests pass against the loaded artefact (2026-10-18: `codescape-layout/src/ptx_source.rs`; the compose entrypoint stages the pair from visionclaw-gpu's own build script into the fixed `/codescape-target/ptx`, `provenance=compiled`, tag `7b41d3561a264b78`; device run in `docs/evidence/codescape/P1/gate-gpu-A5-runtime-ptx.txt`)
- [x] submodule mounted at `codescape/`; `crates/codescape/` removed (2026-10-19, `22b471282`: the five files that differed were all older in-tree; the rest byte-identical at the `crates/` layout; `scripts/codescape-entrypoint.sh` dead copy removed with it)
- [x] compose mounts and nginx location repointed; `:3001/codescape/` and `:4100` re-checked (2026-10-19 after the host restart: both answer 200; `visionclaw_container` and `codescape` healthy; the service runs `/app/codescape/deploy/codescape-entrypoint.sh`)
- [x] I10 check implemented and run (`codescape-server/tests/isolation.rs` `visionclaw_wire_is_the_only_visionclaw_crate`, both feature sets; the cuda graph test now asserts `visionclaw-gpu` is absent)
- [x] `visionclaw-wire`, `codescape-model`, `codescape-collab` published to crates.io (2026-10-19: each at 0.1.0, MIT OR Apache-2.0, per the crates.io API)
- [ ] Decision 1, Decision 7 and I2 amended; governing docs updated

## Verification
- **Revision.** Verified at `458b0ded5da35b968ebd7ad056eba8bc06da38a5` against the uncommitted working tree of branch `feat/codescape`. `crates/codescape/` is untracked at that commit.
- **Results.** Commands and outputs are in `docs/evidence/codescape/P0/README.md`:
  - `cargo test -p codescape-model`: 27 passed
  - isolation test: 2 passed, 1 failed; an injected `visionclaw-ontology` is flagged (`forbidden: [horned-owl, oxigraph, visionclaw-ontology, whelk]`). The failure was environmental (the test runner itself inherited `RUVECTOR_PG_CONNINFO`) and is replaced by the binary-spawning test of A1.3.
  - `cargo metadata --locked`: 515 packages, none forbidden
- **P1 gate.** Raw output is committed in `docs/evidence/codescape/P1/gate-raw.txt`, with HEAD, rustc, the graphicle rev and the `Cargo.lock` sha in its header, and an exit status for each command:
  - Rust tests: 197 passed, 0 failed, 6 ignored, `exit=0`
  - clippy `-D warnings`: `exit=0`
  - fmt check: `exit=0`
  - rustdoc `-Dwarnings`: `exit=0`
  - vitest: 60 passed, `exit=0`
- **Implementation status is `partial`.** P0 is done. The P1 performance and conformance numbers are still reported by workers, not re-run (`docs/evidence/codescape/P1/README.md`). P2-P6 are not done.

## Re-verification — 2026-10-19 (submodule pointer)

The governed path `codescape` is the submodule gitlink. It moved from `9b8d5de` to `cb250b4`, the first commit
of which is a README, `docs/README.md` and `AGENTS.md` restyle that adds the estate cross-links and changes no
source. The submodule's CI run on `cb250b4` passed (rust, client, CUDA compile-and-link), and `cargo test
--workspace` including `tests/isolation.rs` and the client vitest suite pass at the pointer. Nothing in the
decision or the A5 steps changed.

## Re-checked at 8e380aad3 (2026-10-20)

Governed change since 2107637d6: `codescape` submodule cb250b4 → e300451 (6b116bc39, README screenshots); the isolation rule and build graph are unchanged. Decision intact.

## Amendment A6 (2026-10-21): the XR client's Codescape mode is a capability table, not a hope

Status: **implemented** in `xr-client/` at this amendment's commit; the server is untouched. Plan reviewed
with the advisor (three objections, all taken: gates inside the request helpers, the pin frames, and
abandoning in-flight requests on a switch).

**Context.** A4.5 gave the XR HUD a Backend toggle, and the 17 and 21 October headset runs rendered
Codescape at 90 FPS. But the client was only adapted at the transport layer: every HUD control still fired
its VisionClaw request at whichever base was active. Against Codescape that meant a physics `PUT` answered
405, fold, cycles, canary and memory-cloud `GET`s answered 404 by design (I-forbidden routes), the Swarm tab
polled `/api/agents/demo` every few seconds for a 404, memory search kept posting to the boot-time origin
after a switch, pins went out as `nodePin` text frames that Codescape logs and drops so Unpin All could
never clear them, and a physics write still in flight at the switch could commit its staged values into
the new session. Nodes were also coloured by the golden-ratio community walk with a per-node fallback, so
the headset and the desktop client disagreed on every swatch.

**Decision.**
1. **One capability table.** `xr-client/scripts/backend_caps.gd` names each server surface the HUD
   depends on (physics write, layout mode, radial, fold, cycles, demo, memory cloud, pattern query,
   canary, node relations, intervention, pin) and maps every server-bound control action and tab to the
   surface it needs. `for_mode("codescape")` grants none of them, derived from the server's route table
   (`codescape-server/src/routes/mod.rs`) and its `/wss` inbound set (authenticate, requestInitialData,
   ping). An unknown mode is treated as VisionClaw, so a future backend hides nothing by accident.
2. **Gates at the request, not the button.** `GraphScene._gate(cap, label)` sits inside every request
   helper (`_put_physics_body`, `_post_physics_reset`, `_post_layout_mode`, `_post_radial`,
   `_request_fold`, `_fetch_cycles`, `_fire_m4_ray_canary`, `_request_node_relations`, `_expand_node`,
   `_post_demo`, the pattern-query count and execute, `_unpin_all` and the drag-end pin record), and
   `graph_parity.gd` consults `backend_supports()` before its forces write and its demo poll. A refused
   control tells the operator in the HUD strip ("Not on Codescape: ..."); background probes refuse
   quietly. The UI and the network can therefore never drift apart: hiding a tab is cosmetic, the gate is
   the property.
3. **Grey, do not reflow.** `HUD.set_backend_capabilities(caps)` disables each affected button and swaps
   its hint for the reason, keeping the 532 px page layout and the operator's muscle memory. Only tabs
   with nothing left to press (Forces, Swarm, Pins on Codescape) leave the tab bar; an active hidden tab
   falls back to Graph. The Query tab's memory box and pattern Execute, and the intervention decide
   `POST`, are gated the same way. Switching back restores everything.
4. **A switch abandons the old server, and what it already put on screen.** `_switch_backend` cancels
   every `HTTPRequest`, clears the pending and staged physics, fold, cycles, query and demo state, drops
   the applied fold plan, the cycle overlay and the query-result planes (all bound to the old epoch's
   ids), sends an unpin for every pinned node while the old socket is still open and then clears the
   set (VisionClaw pins persistently, so an emptied client set would strand them), and has parity drop
   its polls and re-read physics from the new server. The once-per-session canary latch is left alone.
   The memory cloud and memory search follow the live HTTP base on every sync and the cloud is folded
   away where its route does not exist.
5. **Codescape's own palette.** `ColorMode::Codescape` (wire code 2) ports the desktop client's
   `communityRgb` exactly: hue `(community * 83) mod 360`, HSL 0.68 / 0.56, no per-node fallback, so
   the headset and the browser agree on every swatch; activity heat keeps the warm blend. The HUD
   Colour button cycles Domain, Community, Codescape, and `apply_backend_palette` selects the backend's
   default (Codescape: 2; VisionClaw: 0) at boot and on every switch.

**What this does not do.** It does not map Codescape's free-text `POST /api/graph/query` or
`GET /api/graph/search` onto the XR pattern-query builder (different grammars); it does not add pins,
drag or physics writes to Codescape (that is a Codescape decision, not an XR one); and it does not
change the wire. Drag still sends `nodeDrag` frames that Codescape ignores, so a dragged node springs
back; recording that as a gated capability is left until Codescape decides whether to honour them.

**Verification.** `cargo test` in `xr-client/rust` (domain palette round trip, backend default,
Codescape swatches against the web client's formula, mode-by-wire-community), GUT `test_backend_caps`,
`test_hud_tabs` (greying, hidden tabs, fallback, restore), `test_graph_parity` (colour cycle, backend
palette, switch drops polls) and `test_backend_switch` (fold, pins, latches) run headless on the HP host;
results in the commit message. The advisor's pre-commit review found the fold plan and the stranded pins;
both are fixed above. The headset
run that motivated this is recorded in project-state memory as `codescape-headset-run-2026-10-21`.

Re-verified 2026-10-30 at c75004696: the `codescape` submodule pin moved from `e300451cf` to `c742770ce` (repository panel and estate scenes, XR mode record A6, and an opt-in Jev command Choice in `crates/codescape-server/src/voice/jev.rs`). Isolation holds: `crates/codescape-server/Cargo.toml` and `tests/isolation.rs` are unchanged, so no path dependency was added and the build graph is as before. The new Jev client is a Codescape-owned module, not the root `visionclaw-jev` crate. Egress review trigger ('a new egress target') is met and found compliant: the Jev endpoint is added to the runtime allowlist only when enabled and resolving (`config.rs` extends `egress_urls` with `voice::jev::egress_url`), so Decision item 6's allowlist still governs it. Drift notes: (1) Compose now enables `CODESCAPE_JEV` with cloud allowed by default and the shared proxy as endpoint (ADR-2148 amendment); (2) the Amendment text that the opt-in `CODESCAPE=1` path stands is out of date: `scripts/launch.sh` now treats `CODESCAPE` as an internal hand-off set by `select_sidecars` (`--sidecars=`, the menu or the saved choice, `launch.sh:1508`) and ignores an operator-set value, and `docs/README.md:27` still shows the old invocation; (3) the Compose `codescape` service now mounts the wider VisionFlow estate read-only under `/repos/estate`. The decision holds.

Re-verified 2026-10-30 at 17e3cdda0: `docs/PROTOCOL-registry.md` gained the proposed spatial-rooms/federation section (ADR-2157, ADR-2161); the Codescape section is untouched, claim holds.

Re-verified 2026-10-30 at 91fd83ced: `docs/PROTOCOL-registry.md` gained the `ontology_refs` bullet under the Codescape producer (ADR-2164 D3): an optional string key in the existing `initialGraphLoad` node `metadata` object, so no tag byte, no flag bit and no new wire format (Decision item 4 holds). The Codescape side is codescape `e3b76f6` (`codescape-ingest/src/annotations.rs`, a side table inside `Published`, `GET /api/graph/ontology-refs`), which adds no dependency: `Cargo.lock` and `crates/codescape-server/tests/isolation.rs` are unchanged, and the isolation suite passes (8 tests). Codescape still checks an IRI's shape only and never reads the KG, and the join happens in the XR client, so I1 and I10 hold with no new egress. The `codescape` submodule pin is still `c742770ce` at this commit; the pin bump to `e3b76f6` touches a governed path and needs its own re-verify. The claim holds.

Re-verified 2026-10-30 at 2c8e39d83: the `codescape` submodule pin moves c742770 → e3b76f63e (ADR-2164: `codescape-ingest` reads `@ontology <iri>` annotations and `codescape-server` carries them in XR node metadata). The isolation rule holds: no root↔codescape crate or path dependency, `codescape-server/tests/isolation.rs` passes 8/8, Codescape `Cargo.lock` unchanged.

## Close-out 2026-10-31

The park trigger "P2 gate output committed" is met in the Codescape repository (ADR-0001 follow-on), on branch `adr-sprint/w5`, commit `0438f96e3` (source `0256a85`, formatting fix `865bb26`). The gates ran at Codescape `0256a85`/`865bb26`, two doc/ignore-only commits after the `e3b76f6` pinned by the gitlink at `verified_commit`; the P1 client gate and the P2 runs were at `865bb26`. The raw output, each with a header (date, host, rustc, source sha, lock sha256) and an `exit=` per command, is under `docs/evidence/{P0,P1,P2}/` there, indexed in `docs/evidence/README.md`:

| Gate | Command | Result |
|---|---|---|
| P0 | `cargo test --locked -p codescape-model`; `-p codescape-server --test isolation` | 22 + 2 passed; isolation 8 passed (negative control, I1a, I10, I11); no graphicle in model or collab tree |
| P1 Rust | `cargo fmt --all --check` | **exit=1** at `0256a85` (`voice/jev.rs`), kept as evidence; fixed in `865bb26`, re-run exit=0 |
| P1 Rust | `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked`; `RUSTDOCFLAGS=-Dwarnings cargo doc --workspace --no-deps --locked` (command line recorded in the evidence, re-run at `0438f96`) | exit=0; 0 failed, 6 ignored (CUDA device tests) |
| P1 client | `vitest run`; `vite build` | 86 passed (8 files, including the I9 isolation test); build exit=0 |
| P2 | `CODESCAPE_GPU_TESTS=1 cargo test -p codescape-layout --features cuda -- --ignored gpu_conforms_to_cpu_oracle` (A2.1) | passed on an RTX 6000 Ada: GPU vs CPU k-NN overlap symbols 0.868 (floor 0.734 − 0.1), files 1.000 (floor 0.9) |
| P2 | PTX refusal tests, egress unit tests | 15 and 4 passed (stale 172 B layout, fallback provenance, tag mismatch, arity drift refused) |

`CARGO_TARGET_DIR` was the existing Codescape target, never the root `target/`. The P2 run used the 2026-10-17 `visionclaw-gpu` PTX (compiled, tag-matched), not the PTX the running service loads.

**Status unchanged: `implementation_status: partial`, `activation_status: inactive`.** The decision is not wholly true. These remain open:
- P2: no network-level egress test (A2.2, I8a stays rejected), the `docker inspect` no-`/vault` check is host-side, edit-to-visible ≤ 1 s is unmeasured, and the 100k step (≤ 5 ms) and cold-settle (≤ 10 s) targets were missed in A1.4 and not re-measured.
- P3 (partly), P5 and P6 (TLS/NIP-98 on every route, published `:4100`) are not shown done.

Activation is not promoted: this is a desk run in the container, not a receipt of the published deployment. The Codescape repository's own ADR-0001 records its activation separately. The submodule gitlink is deliberately not moved here; it should go to the Codescape commit above at merge time.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

## Re-verification — 2026-10-31 (`ff849f2ba`)

Re-stamped at the merge of `phys/integrate` and `viz/edge-tracking` (`ff849f2ba`). The governed-path delta since `f1fa1862c` is the ADR-sprint work recorded in ADR-2169, 2172, 2173, 2174 and the 2026-11-01 consolidation commits. The delta was read from the diff, not re-run against this record's acceptance tests. Re-run: `git diff f1fa1862c..ff849f2ba -- $(verified_paths)`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `ff849f2ba`: `docs/PROTOCOL-registry.md` 0.1.14 → 0.1.23. It adds changelog rows 0.1.15–0.1.23 (visibility sweep, gated analytics shapes, temporal keys, ontology per-caller reads and `inference_loaded`) and two sections, "Settings wire removals (ADR-2189)" and "Desktop node table: no new read path (ADR-2184)". The Codescape section ("Second producer: Codescape (`:4100`, ADR-2143)", `:221` on) is untouched. No tag byte or flag bit is allocated in the diff. **Decision unaffected.** Re-run: `git diff ff849f2ba..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 7bd25427e..b188b0397 -- docs/PROTOCOL-registry.md` (0.1.23 to 0.1.24). It adds `GET /api/analytics/communities/labels` (ADR-2206) and a "Graph payload edge fields" note: an optional `provenance` on edges in `/api/graph/data` and `initialGraphLoad`, `edgeType: "explicit_link"` on `file_service` edges. The Codescape section and the frozen position wire are untouched (the registry states `community_id` at offset 44 keeps the run's own numbering). The edge `provenance` key is additive in a payload Codescape reads; that Codescape's decoder ignores unknown edge keys was not verified here. Decision holds.

## Re-verification — 2026-12-08 (`cbb50b941`)

Governed-path change since `b188b0397`: `docs/PROTOCOL-registry.md` 0.1.24 → 0.1.25. It adds a changelog row and one Proposed subsection, "Third producer: Nostr social graph (`:4200`, ADR-2232, proposed)". The Codescape section and the frozen position wire are untouched, and no tag byte or flag bit is allocated. The `codescape` gitlink is unchanged. **Decision unaffected.** Re-run: `git diff b188b0397..cbb50b941 -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `cbb50b941..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `docs/PROTOCOL-registry.md` 0.1.26 records who receives each broadcast (ADR-2136).

The Codescape section, its port and its workspace are untouched. The decision holds.

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `docs/PROTOCOL-registry.md` changes only its `/ws/presence` row (room admission, member cap, close codes 4403 and 4409). The Codescape section and submodule are untouched. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `docs/PROTOCOL-registry.md`: versions 0.1.26 and 0.1.27: who receives four text frames, and the presence room close codes. The Codescape rows are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`docs/PROTOCOL-registry.md`: the rows for the sockets, the relay and `/api/client-logs` describe the shared check. The Codescape rows are unchanged. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `docs/PROTOCOL-registry.md`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`f6ab36f32`)

`docs/PROTOCOL-registry.md`: line citations into `src/` point at the current lines. The Codescape rows are unchanged. **The decision holds.** Checked by reading the change; no test was run for this stamp.

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `fc5075037`:

- `docs/PROTOCOL-registry.md` 0.1.29: `topologyRevision`, `lastRun`, the linked-page scope, and corrections to `0x44` and slots 28 and 32. The Codescape rows are unchanged, and no frame layout or tag changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `docs/PROTOCOL-registry.md` 0.1.30: line citations only, on top of 0.1.29 noted above. The Codescape rows are unchanged. The kernel arities it depends on are too (30 and 29).

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

Re-verified 2026-12-23 at eddba8f33. `docs/PROTOCOL-registry.md`: one client line citation moved by one line (the acknowledgement send). The Codescape rows and the frozen wire are unchanged. **The decision holds.** Checked by reading the diff; no test was run for this stamp.

## Re-verification — 2026-12-23 (`d40cb1afe`, presence)

Governed change on branch `revamp/presence`: `docs/PROTOCOL-registry.md`: who may enter a presence room, close code 4410 and how the `0x43` fan-out is timed (ADR-2236, ADR-2237). The frame layouts, the frozen position wire and everything said of Codescape are unchanged. Codescape is not touched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no test was run for this stamp.

## Re-verified 2026-12-23 (node holds while physics is off)

`docs/PROTOCOL-registry.md` gains one rule on node holds while physics is off. The frozen position wire and everything said of Codescape are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (initial layout while physics is off)

`docs/PROTOCOL-registry.md` 0.1.32: one clause on the initial layout when physics is off (ADR-2241). The frozen position wire and everything said of Codescape are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

`docs/PROTOCOL-registry.md` carries the initial-layout entry as 0.1.32 and presence as 0.1.33. The Codescape rows and the frozen wire are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-24 (`6249f8653`, ADR-2260)

`docs/PROTOCOL-registry.md` gains the text frames of a seat in a room. The Codescape section and the shared position wire are unchanged. Codescape sends no `participants`, so a headset in one of its rooms sends no `participant_state` there.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`72e9c4578`, review of ADR-2260)

`docs/PROTOCOL-registry.md` changes two rows of the desk seat's frames: how often a desk's state is passed on, and that a refused join gives up an earlier seat. The Codescape section and the position wire are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`fcded15e1`, the Codescape pin)

The `codescape` submodule moved from `e3b76f63e` to `631d2aace` (Codescape pull requests 1 to 7): the desktop map of all repositories, live edits, who is here, agents reported by a hook, and configuration files counted instead of named unless `CODESCAPE_SHOW_CONFIG_FILES` is set. `codescape-hook` is a new crate that depends on no other member. The cache format went up, so a data directory is read once more on the first start.

**Not checked clause by clause** (corrected 2026-12-26). Checked by running the pinned `codescape-server` (CPU engine) over this repository and passing the frames it sent to the headset's reader: the four captures (topology, keyframe, agent action, the frame after it) pass `xr-client/rust/tests/codescape_wire.rs` in place of the stored fixtures, 3 of 3. No headset was used and nothing is deployed.

## Re-verified 2026-12-24 (`58f052b09`, merge of the shared room with main)

The merge joins two sides that were each verified above. The only file outside the records that both changed is `GraphManager.tsx`, in separate places: main moved the layout request into a hook, this branch mounts the room marks.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the files each side changed since `82e88b6c4`.

## Re-verified 2026-12-24 (`dfe091728`, ADR-2264)

`docs/PROTOCOL-registry.md`: the text frames `challenge` and `auth` of `/ws/presence` change. The position wire, and everything Codescape reads or sends, do not.

## Re-verified 2026-12-24 (`0f716a7e3`, ADR-2262)

`docs/PROTOCOL-registry.md` gains the held-speech frames of `/ws/speech`, on VisionClaw's side only. Codescape's section, its voice and its submodule are untouched. An operator may point both servers at one recogniser; it serves one stream at a time, so they may have to wait for each other.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1cec30460`, review of ADR-2262)

`docs/PROTOCOL-registry.md` says more about the held-speech socket on VisionClaw's side: the frame allowance, and what a malformed utterance frame does. Codescape is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

`docs/PROTOCOL-registry.md` now carries both changes of version 0.1.35, the room sign-in (now 0.1.36) and held speech. Both are on VisionClaw's sockets; Codescape's section and the position wire are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`docs/PROTOCOL-registry.md` describes the shared `0x43` codec and closes the item on web wire parity. Codescape's section and the position wire are unchanged. Codescape can copy the committed golden file; it gains no dependency.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`b7daef001`, communities found on the host)

Louvain and Leiden run on the host (ADR-2061, amendment of 2026-12-24); their kernel and its buffer are gone. Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`27aab6e1c`, groups that stay when little changes)

Community searches start from the previous groups, and a community goes on the wire under its stable id (ADR-2061 and ADR-2206, amendments of 2026-12-24). No frame, force or stored setting changes; what this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`1d90ae013`, community numbers stay small)

The number of a community that is gone is given again after ten runs (ADR-2206, amendment of 2026-12-24). What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7427bc7c9`, merge of the headset tidy-up with main)

The merge joins two sides that were each verified above. The only file outside the records that both changed is `docs/PROTOCOL-registry.md`, in separate rows; both sides' text is kept.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the files each side changed since `b40706b0b`.

## Re-verified 2026-12-24 (`3a0653c62`, the Codescape pin)

The `codescape` submodule moved from `631d2aace` to `0b6819542` (Codescape pull requests 8 and 9): the server decides whether an actor is a person or an agent, and each kind has its own sign and shape; a name that fits several is asked back; map labels are placed by their size. An actor id is never given to a second actor while the server runs: people count up through the upper half of the 26 bits, agents through the million below. The binary wire formats, the headset's room frames, the ports and the egress targets are unchanged; the browser's JSON messages gained fields. Pages opened before the update need one reload. Codescape's own record is its ADR-0004.

**Not checked clause by clause** (corrected 2026-12-26). Checked as for the last pin: the pinned `codescape-server` (CPU engine) read this repository, and the four frames it sent (topology, keyframe, agent action, the frame after it) pass `xr-client/rust/tests/codescape_wire.rs` in place of the stored fixtures, 3 of 3. No headset was used and nothing is deployed.

## Re-verified 2026-12-24 (`2aba5fabe`, a round that gains nothing is not used)

The community search keeps the grouping it had when a round gains nothing, and stops after a fixed number of looks. Main taken in.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`a1f28619c`, review of the headset tidy-up)

`agent_roster_feed.rs` (`fb67c6e86`): the keep-alives of agents known only by their actions carry state, name and silence, never the intent (ADR-2266, decision 6). Main with the Codescape pin is merged in.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`261b92922`, re-verified after #122, #125 and #127)

Main taken in after #122, #125 and #127; no code of this record changed on both sides.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b00727da4`, the desktop after a reconnect)

`docs/PROTOCOL-registry.md`: one sentence on what the desktop does after a reconnect when it does not hold the graph that `topologyRevision` names. No tag, field or Codescape section is touched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`b269d7710`, messages name the page)

Drag, pin and unpin messages may name the page; it decides over the number (ADR-2169, item 13).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`3bdb7a866`, one header in the protocol list)

Text only.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`65870c13f`, ended grabs and own pins)

A grab the server ended keeps its page; own pins can be taken off when the page is hidden.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`3ad9e187a`, sign-out and withdrawn pages)

`docs/PROTOCOL-registry.md`: the sentence on what the desktop does after a reconnect and the entries on messages that name the page now stand together. No tag, field or Codescape section is touched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

`PROTOCOL-registry.md` 0.1.40 writes down the payload keys of `0x23` state frames. Codescape's part is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`396be81c4`, script time and main with the desktop)

`PROTOCOL-registry.md` 0.1.40 joins the payload keys of `0x23` state frames with main's changes. Codescape's part is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`aa042c04b`, the check waits for the hulls)

`PROTOCOL-registry.md` 0.1.40 joins the payload keys of `0x23` state frames with main's 0.1.39, the page in hold and pin messages. Codescape's part is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5c5f84165`, the reconnect branch with main)

`docs/PROTOCOL-registry.md` joins main's 0.1.40 with the sentence on what the desktop does after a reconnect. Codescape's part is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`73cf094e5`, ADR-2267)

`docs/PROTOCOL-registry.md`: the entry on temporal columns drops a removed writer, and an entry on the optional `approval_state` key is added. The frozen position wire that this record governs is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

`docs/PROTOCOL-registry.md` gains the node key `approval_state` (ADR-2267). Codescape's tags and wire are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5576cf558`, merge with main after #130)

The merge joins two sides that were each verified above. In `docs/PROTOCOL-registry.md` main describes the stable community id at `@44`, and this branch adds the node key `approval_state`. Codescape's tags and wire are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

The registry gains the approval state (ADR-2267). Nothing about Codescape changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

The registry gains three frames on `/ws/speech` for spoken replies (ADR-2262). Nothing about Codescape changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2f195c030`, fixes to spoken replies)

The registry says that sound on `/ws/speech` is followed by pings (ADR-2262). Nothing about Codescape changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cdfb4abcd`, voice on a local network)

`PROTOCOL-registry.md` gains the `challenge` frame of `/ws/speech`. Nothing of Codescape changes. `PROTOCOL-registry.md` says that a socket signed in with one takes held speech only.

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

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`1f4fa7b12`, Ninth bundle: reviewed parts together)

names-in-every-spelling c1857c582, headset-eight 5b63fba11

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 24 clauses hold, 9 differ, 4 cannot be shown from the source, 4 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

43 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- There are six crates, not five; the sixth, `codescape-hook`, brought no wire format. (CODESCAPE-RECORD-DRIFT)
- The hook opens a connection of its own, outside `codescape-server`. (CODESCAPE-RECORD-DRIFT)
- The list of outgoing addresses also admits one for Jev. (CODESCAPE-RECORD-DRIFT)
- With Jev switched on, it is asked before the Loom. (CODESCAPE-RECORD-DRIFT)
- `CODESCAPE=1` set by hand is ignored by `launch.sh`. (CODESCAPE-RECORD-DRIFT)
- Tabs with nothing to press are disabled, not taken away. (CODESCAPE-RECORD-DRIFT)
- Headset and browser colour community 0 and foreign nodes differently. (CODESCAPE-RECORD-DRIFT)
- The headset never puts the Codescape connection into the Codescape colours. (CODESCAPE-RECORD-DRIFT)
- Only the kernel files are read-only; their directory can be written. (CODESCAPE-RECORD-DRIFT)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- D3: :4101 reachable only on visionclaw_network
- A1.4: open scale targets (GPU step 5 ms, cold settle 10 s at 100k)
- D9: dispatch only as a browser-signed kind-31402 relayed to /v1/voice-intent; Codescape holds no signing key
- A5.6: visionclaw-wire, codescape-model and codescape-collab published to crates.io

**Holds**

- D1/I6: Codescape is its own Cargo workspace with its own lock, never a member of the root workspace (`Cargo.toml`)
- D2: only codescape-ingest uses graphicle; model and collab are pure (by search)
- D3: :4100 serves clients; :4101 is a bearer-token hook-ingest listener, never published (`crates/codescape-server/src/config.rs:75`, `ingest_api.rs:201`)
- D4: no new wire format; V3 in V5 on /ws/positions, /wss emulation, 0x34 pacing, 0x23 with existing AgentActionType values (`crates/codescape-server/src/routes/mod.rs`, `frames.rs:150`)
- D4/I3: code nodes carry no flag bits, actors carry 0x8000_0000, bit 29 stays free (`crates/codescape-model/src/wire.rs`)
- D5/I5: persisted monotonic interner, exhaustion errors, hostile count refused, epoch bump on full re-extract with topology resend (`codescape-model/src/ids.rs`, `codescape-server/src/engine.rs:314-323`)
- D6: V3 field mapping (community, cluster, importance, heat, BFS hops and parent) (`codescape-model/src/wire.rs`, `codescape-server/src/frames.rs`)
- D7/I7/A5.4: PTX refused unless c_params is 212 B, launched arities are 30/13/24, and provenance=compiled with matching tag; CPU Barnes-Hut fallback (`codescape-layout/src/abi.rs`, `ptx_source.rs`)
- A1.1/A2.1: GPU conforms to the CPU oracle at the thresholds; required gate output committed (`codescape-layout/src/cuda.rs:1132`)
- D8/I1/I10: no forbidden crate in the build graph; no VisionClaw git dependency (`isolation.rs`)
- D8 filesystem: own compose service without /vault, data/markdown or visionclaw-data (`docker-compose.unified.yml`)
- D8/I9 client: imports only its own modules and allowlisted packages (`client/src/__tests__/isolation.test.ts`, `binaryProtocol.ts`)
- D8/I8: server exits 2 when RUVECTOR_PG_CONNINFO is set (`codescape-server/src/config.rs:15`, `main.rs`)
- I2/I4: records and ack bytes equal the frozen fixtures, now from visionclaw-wire (`codescape-model/src/wire.rs`, `tests/wire_fixture.rs`)
- D9: push-to-talk, single floor, typed Command before execution, invalid LLM output spoken and never executed (`client/src/audio/voice.ts`, `codescape-collab/src/floor.rs`)
- Forbidden: knowledge routes return 404; no hashed ids; actors sit at the node they touch (`codescape-server/src/http.rs:123-136`, `ids.rs`)
- A3: DAC_READ_SEARCH only; loopback default (`docker-compose.unified.yml`)
- A4.1-A4.3: dev nginx proxies lazily to codescape:4100 with prefix strip, forwarded headers, 3600 s and hidden COOP/COEP/CORP; prod untouched (`nginx.dev.conf:66`)
- A4.4: trust-proxy off by default; trust-proxy-from without trust is a boot error (`codescape-server/src/config.rs`, `proxy.rs`)
- A4.5: desktop Codescape button and /ws/presence shim (`client/src/features/control-center/ControlCenter.tsx:165`, `codescape-server/src/routes/mod.rs`)
- A5: submodule, licence split, visionclaw-wire as single source, deployment stays here (`deploy/codescape-entrypoint.sh`)
- A6.1: one capability table, granting Codescape none of the listed surfaces; unknown mode treated as VisionClaw (`xr-client/scripts/backend_caps.gd`)
- A6.2: gates sit inside the request helpers (`xr-client/scripts/graph_scene.gd:2852`, `backend_connection.gd`)
- A6.3: affected buttons are greyed with the reason (`xr-client/scripts/hud_widgets.gd`, `hud.gd:727`)

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

The registry gains the frames of a spoken task on `/ws/speech` and two routes under `/api/broker/results` (ADR-2262). Nothing about Codescape changed.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`912707256`, spoken work needs a confirmation)

The registry says that a `voice_command` is answered and not sent (ADR-2262, decision 15). Nothing about Codescape changed; its own voice is not covered by that rule.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

The registry gains `warning` in a proposed `task` and two codes for `task_cancel` (ADR-2262). Nothing about Codescape changed.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`e735fb4ac`, unused voice modules deleted)

The registry has both changes of today: older voice ways send nothing, and a proposed `task` says what is odd about a name. Nothing about Codescape changed; its own `jev.rs` stays.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

Of what this record covers only `docs/PROTOCOL-registry.md` changed (0.1.44 to 0.1.46: task frames, routes for results, `voice_command` no longer sends). The `codescape` submodule and the position wire are unchanged. The clauses hold, with the differences listed earlier.
