---
id: ADR-2019
title: Tag byte 0 is registry-governed — it selects the codec, rejects unknown tags, and is allocated across disjoint per-socket spaces
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [src/utils/binary_protocol.rs, xr-client/rust/src/binary_protocol.rs, crates/visionclaw-xr-presence/src/wire.rs, crates/visionclaw-xr-presence/src/agent_presence.rs, crates/visionclaw-protocol/src/protocols/binary_settings_protocol.rs]
owner: jjohare
review_trigger: allocation of a new opcode/version tag on any binary socket, or a proposal to share one demultiplexer across sockets
repo: visionclaw
domain: PROTOCOL-registry
lineage: "Reverses legacy ADR-061 D4 (versioning-vocabulary-removed); distils ADR-059 (0x23 agent channel) + ADR-102 (presence handshake) tag fragmentation into a single allocation authority."
---

# ADR-2019 — Tag byte 0 is registry-governed — it selects the codec, rejects unknown tags, and is allocated across disjoint per-socket spaces

## Context

Every binary frame leads with a tag byte. ADR-061 D4 had removed the versioning
vocabulary, leaving no authority over what the leading byte means or who may
allocate one; tags accreted ad hoc across channels (ADR-059 0x23 agent,
ADR-102 presence handshake). Without a rule, a receiver could reinterpret an
unknown tag as a known one and silently misparse, and there was no defined
relationship between the graph socket's tag space and the settings/presence
sockets' tag spaces, which happen to reuse the same numeric values.

## Decision

The leading tag byte **selects the codec** and receivers MUST branch on it:
graph `0x03` decodes a bare V3 body, `0x05` a V5 envelope. Removed versions
(V1/V2) **fail loud** with an explicit upgrade error, and any unknown tag is
**rejected, never reinterpreted**. Tag allocation happens only in the
PROTOCOL-registry and is **scoped per socket**: the graph space, the settings
space, and the presence space are independent, so numeric overlap between them
(e.g. graph `0x05` vs settings `0x05`) is legitimate because each socket is
demultiplexed on its own. This forecloses cross-socket tag collisions being
treated as errors and forecloses lenient reinterpretation of unknown bytes.

## Consequences

- A corrupt or downgraded frame surfaces as a named error at the boundary
  rather than a misparsed record; clients on retired versions get a clear
  upgrade signal instead of garbage.
- The same byte value carries different meanings on different sockets by
  design; anyone reading the registry must read the socket column too — reuse
  is a feature, not a clash.
- Every new tag is a registry transaction: adding one out-of-band (a raw magic
  byte in a codec) is now a defect, which is the intended governance cost.

## Verification

At e0f8cd896: `src/utils/binary_protocol.rs` `match protocol_version` returns
explicit "no longer supported / please upgrade" errors for `1` and `2`, routes
`0x03`/`5`, and ends `v => Err(format!("Unknown protocol version: {}", v))`.
Client `xr-client/rust/src/binary_protocol.rs` carries a typed
`DecodeError::BadVersion`. Disjoint reuse confirmed: graph `0x05` (the V5
branch) coexists with settings `0x05` in
`src/protocols/binary_settings_protocol.rs`, and presence uses `0x43`
(`crates/visionclaw-xr-presence/src/wire.rs`) and `0x44`
(`.../agent_presence.rs`).

## Closeout extension — 2026-09-04

Work package: **CP-01/06**. Owner remains `jjohare`, with protocol, identity and XR maintainers responsible for their respective boundaries.

Position frames reject unknown versions and misalignment. The separately dispatched 0x23 visual batch accepts complete events before truncation, so rejection guarantees must be scoped by codec.

**Acceptance condition:** Document and test each opcode's malformed/truncated-frame policy; use fixtures from the real server encoder in both browser and XR decoders and verify unknown-tag handling at each demultiplexer.

Dependencies: CP-01 release identity and CP-04 authority where authenticated actions cross the wire. Reopen on the existing review trigger, a changed opcode or a failing freshness/visibility probe. Existing verification and activation fields retain their historical scope; this annex records source/local tests at `b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`, not a new live certification.

See [rendered-state review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/xr-render-snapshot.json).

## Acceptance progress — 2026-09-05

**Policy documented.** The per-opcode malformed/truncated policy is now written
down where each decoder lives, and — importantly — the policy is *not uniform*,
which was the substance of the closeout finding. Recorded matrix:

| Opcode | Consumer | Malformed / truncated policy |
|---|---|---|
| `0x03`/`0x05` position | XR (Rust) | all-or-nothing: unknown version, misaligned body and truncated V5 sequence all reject the whole frame |
| `0x03`/`0x05` position | server decoder | all-or-nothing |
| `0x03`/`0x05` position | browser | tolerant: complete records kept, torn tail dropped (a partial record must not blank the view) |
| `0x23` agent action | XR (Rust) | tolerant prefix parse: complete events before a truncation are accepted |
| `0x23` agent action | server decoder | strict: a truncated or over-counted batch is refused whole |
| `0x23`/`0x43`/`0x44` | browser position decoder | declined outright, never size-auto-detected |

The XR/server asymmetry on `0x23` is deliberate and now stated as such: the
ingest side must not accept a partial batch into the event stream, while the
render side should not discard a whole burst of visual activity over one torn
event.

**Implemented.** One behavioural change, in the browser demultiplexer. Its
`default:` branch previously fell through to size-based auto-detection for *any*
unrecognised first byte, so a `0x23`/`0x43`/`0x44` frame whose length happened to
be a multiple of the 36-byte V2 stride would be reinterpreted as node records —
fabricating nodes at arbitrary positions from another codec's payload. A
`SIBLING_OPCODES` guard now declines known sibling opcodes before auto-detection;
genuinely unknown, non-sibling versions still auto-detect as before.

**Fixtures from the real encoder.** `crates/visionclaw-protocol/src/wire_fixtures.rs`
supplies both well-formed and malformed frames, and is pinned byte for byte to
`encode_node_data_extended_with_sssp` and `encode_agent_actions` by
`adr_2019_shared_fixture_equivalence`. The XR decoder consumes that same source
file via `#[path]`; the browser test mirrors its layout with a comment binding it
to the Rust module.

**Tests run.**

- `xr-client/rust`: `cargo test` — 227 lib + 75 integration pass. Frame-policy
  cases cover unknown versions (9 values), misaligned bodies, truncated V5
  sequence (8 lengths), empty frames, the `0x23` tolerant prefix parse,
  overstated batch counts and mutual opcode refusal between the two codecs.
- Server: `cargo test --lib --no-default-features adr_20` — 34 pass, including
  strict server-side batch rejection and unknown-version refusal.
- Browser: `./node_modules/.bin/vitest run
  src/types/__tests__/binaryProtocol.framePolicy.test.ts` — 15 pass, covering a
  256-value version sweep, exhaustive truncation sweeps asserting the decoder
  never throws, sibling-opcode refusal and V5 envelope additivity.

**Governed paths changed.** `client/src/types/binaryProtocol.ts`,
`client/src/types/__tests__/binaryProtocol.framePolicy.test.ts`,
`xr-client/rust/tests/wire_freshness_and_frame_policy.rs`,
`crates/visionclaw-protocol/src/wire_fixtures.rs`, `src/utils/binary_protocol.rs`
(tests).

**Open.** Fixtures are byte-equal to the encoder's output, but no frame was
carried over a live socket in this pass, and the browser decoder's behaviour is
verified in jsdom rather than in a running client.

## Re-verification — 2026-09-05 at b0bc275f6501aae7751b85a72ce15fe1e730e7e8


**Range note.** `bed6b617d..b0bc275f6` is `cargo fmt --all` plus the test-side
fixes that made `--all-targets` build; **no production logic changed**. Verified,
not assumed: comparing every changed file with all whitespace stripped leaves
only rustfmt artefacts — struct-literal reflow, import/module reordering and
added trailing commas. The largest single case,
`src/models/simulation_params.rs` (+303/-70 raw), is the `SIMPARAMS_MANIFEST`
literal reflowed one-field-per-line: its field names and byte offsets hash
identically on both sides. Citations below are
therefore re-derived line numbers over unchanged code, not new findings.

**Governed changes since `9a2c80873`:** only the two position codecs —
`src/utils/binary_protocol.rs` and `xr-client/rust/src/binary_protocol.rs`.
`src/protocols/binary_settings_protocol.rs`,
`crates/visionclaw-xr-presence/src/wire.rs` and `.../agent_presence.rs` are
**unchanged**, so the disjoint-space half of this decision was not disturbed.

**Tag byte still selects the codec, and unknown tags are still rejected.**
`match protocol_version` at `src/utils/binary_protocol.rs:588-601`:
`1 =>` and `2 =>` return the explicit "no longer supported / please upgrade"
errors (`:589-590`), `PROTOCOL_V3` routes the bare body (`:591`), the V5 branch
skips `WIRE_V5_SEQ_SIZE` then delegates (`:598`), and the arm still ends
`v => Err(format!("Unknown protocol version: {}", v))` at `:600` — rejected,
never reinterpreted. Client-side the typed `DecodeError::BadVersion` is raised at
`xr-client/rust/src/binary_protocol.rs:428`.

**Per-socket disjointness re-confirmed by grep at HEAD:** settings writes tag
`0x05` at `src/protocols/binary_settings_protocol.rs:234`; presence uses
`OPCODE_AVATAR_POSE = 0x43` (`crates/visionclaw-xr-presence/src/wire.rs:9`) and
`OPCODE_AGENT_PRESENCE = 0x44`
(`crates/visionclaw-xr-presence/src/agent_presence.rs:40`). Graph `0x05` and
settings `0x05` therefore still coexist legitimately on separate sockets, as the
Decision requires.

**The per-opcode policy matrix above is now backed by a shared fixture.**
`crates/visionclaw-protocol/src/wire_fixtures.rs` (exported at
`crates/visionclaw-protocol/src/lib.rs:31`) is pinned to the real server encoder
by a server-side test and included verbatim into the isolated xr-client
workspace at `xr-client/rust/tests/wire_freshness_and_frame_policy.rs:11-12`,
which discharges the "use fixtures from the real server encoder in both decoders"
half of the 2026-09-04 acceptance condition for the Rust consumers. The browser
decoder is still fixture-free — that part remains open.

**Commands run:** `git diff --stat 9a2c80873..HEAD -- <verified_paths>`;
`grep -n 'match protocol_version|no longer supported|Unknown protocol version'
src/utils/binary_protocol.rs`; `grep -rn '0x05|0x43|0x44|0x23'` over the settings
and presence codecs; `grep -rn wire_fixtures xr-client/rust --include=*.rs`;
`cargo test --lib --no-default-features binary_protocol` → **38 passed**;
`cargo test --lib --no-default-features adr_20` → **35 passed**; `cargo test` in
`xr-client/rust` → **226 lib + 83 integration passed, 0 failed**.

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed changes since `4d1a698e7`:** the same two additive changes recorded
under ADR-2018 — the encoder's pre-stamped-id arm
(`src/utils/binary_protocol.rs`, +64) and three out-of-band `#[func]`s on the
client (`xr-client/rust/src/binary_protocol.rs`, +39).
`src/protocols/binary_settings_protocol.rs`,
`crates/visionclaw-xr-presence/src/wire.rs` and `.../agent_presence.rs` are
unchanged.

**Decision unaffected.** No tag was allocated, removed or reinterpreted: `0x03`
still selects the bare V3 body, `0x05` the V5 envelope, removed versions still
fail loud and unknown tags are still rejected rather than reinterpreted. The
change is inside the V3 body encoder, downstream of dispatch. `verified_commit`
moved to the CI-repair commit.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `997440cd0`:** `src/protocols/binary_settings_protocol.rs` moved only by `rustfmt` (import ordering, line wrapping, trailing commas). The other four governed paths are unchanged.

**Decision unaffected.** No tag was allocated, removed or reinterpreted; the `0xFF` compressed-frame marker and the unknown-type rejection arms are byte-for-byte the same after formatting. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-10-07 at b6fbe772d (XR beat clock, memory bursts, attention heat; ADR-2134)

**Governed change:** `xr-client/rust/src/binary_protocol.rs` gains `send_text` and the heat hooks only. The new `/wss` traffic (`beatClock`, `memoryRoute`, the JSON `pong` `serverTime`) is JSON text routed by `type` (ADR-2134), not tagged binary, so no tag byte is allocated and the per-socket registry is untouched. **Decision unaffected.** Unknown binary tags are still rejected. Verified with `cargo test -p visionclaw-xr-gdext` (264 + 83 pass).

## Re-verification — 2026-10-07 at 39f580e93 (merged XR parity tree)

The merge of `feat/xr-cloud` (1c03ffb2a; it carries `feat/xr-graph`) brings these into one tree with the ADR-2134 work:
- xr-cloud's memory cloud and route layers (WP6/7);
- xr-graph's palette, settings sync, hulls and node LOD (WP1/2/4).

Those branches did not move this record's `verified_commit`, so the combined state is re-verified here. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext` passes 344 library + 105 integration tests, and GUT on HP Godot 4.6.1 (`--xr-mode off`) passes 149 tests.

The new traffic is JSON text routed by `type`: `settingsUpdated`, `filter_update_success`, `graphUpdated` and `memoryRoute`. No binary tag is allocated or reinterpreted, and `binary_protocol.rs` has no tag-line changes. **Decision unaffected.**

## Re-verification — 2026-10-07 at 944cba88c (xr-graph halo quads and edge LOD merged)

The merge of `feat/xr-graph` (944cba88c) brings in xr-graph's halo quad layer (`NodesHaloMulti`, `node_halo_quad.gdshader`), its edge LOD (near cylinders plus far camera-facing ribbons sharing `edge_flow_common.gdshaderinc`) and the avatar quaternion slerp. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext` passes 344 library + 111 integration tests; GUT on HP Godot 4.6.1 (`--xr-mode off`) runs 161 tests, 158 passing and 3 GL-only tests pending headless.

`binary_protocol.rs` adds no tag and changes no decode branch. **Decision unaffected.**

## Re-verification — 2026-10-07 (feat/xr-graph pack plans)

The merge of `feat/xr-graph` at e6c4b0fb5 (merge 015bd642f) changed governed files without updating this ADR, so its changes were checked against the decision. No tag byte, dispatch arm or registry entry changed; the diff is pack instrumentation only. **Still holds.**

## Re-verification — 2026-10-07 (integration merge)

At 8f375c132, which merges `feat/xr-graph` (f1ef384dc) and `feat/xr-pulse` into the memory-cloud-explorer integration branch. The only governed change is `xr-client/rust/src/binary_protocol.rs` (+48/-10 since 015bd642f). That change is pack-timing instrumentation and the `graph_layer_triangles` FrameBudget accessor (`:1631`), recorded under ADR-2018. No tag byte, dispatch arm or registry entry changed. `DecodeError::BadVersion` is still raised for an unknown version (`:477`), and the freshness path still refuses it (`:763`). The server codec, the settings codec and both presence codecs are untouched. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext --offline` passes 363 library + 118 integration tests across 17 integration binaries, 0 failed, including `wire_freshness_and_frame_policy.rs`. GUT was not re-run in this pass; the HUD and FrameBudget GUT receipts are those recorded on the sprint branches (f65c69e24, 5f53cba68). **Decision unaffected.**

## Re-verification — 2026-10-07 (35bd7c6bc)

`xr-client/rust/src/binary_protocol.rs` changed at 48e1bf327 (+12/-0) only by adding the `graph_robust_bounds` `#[func]` (`:1778`), a getter over the render store that frames the memory cloud. No tag is allocated, matched or dispatched differently, and the version bytes are unchanged (`PROTOCOL_V5 = 0x05`, `:25`). The new `memoryRoute` fields `sidecarTotal`/`sidecarAgree` are JSON text frames on `/wss`, outside the tag-byte space (recorded under ADR-2134). Suite at 35bd7c6bc: `cargo test --offline` in `xr-client/rust` passes 384 library + 118 integration tests, 0 failed. **Decision unaffected.**

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `crates/visionclaw-xr-presence/src/wire.rs`: `chunks_exact(4)` becomes `as_chunks::<4>()` (same chunks, remainder still dropped); `src/utils/binary_protocol.rs`: `encode_node_data_extended_with_sssp` takes the five class-id sets as one `NodeClassIds` struct; the flag precedence and encoded bytes are unchanged; `xr-client/rust/src/binary_protocol.rs`: `chunks_exact` becomes `as_chunks` (same 52-byte records); a module-level allow for gdext's generated `CallError` closures. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record); `cargo test --workspace` in `xr-client/rust`: 495 passed, 0 failed, before and after. **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/utils/binary_protocol.rs`: deletes the unused V2 item-size and alias constants; the V3 52-byte `const` assertion and all encoders/decoders are untouched.

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 (aa01c5536)

This stamp covers the merge of `chore/clippy-sweep` (299aa35bc) with `feat/xr-cloud-parity`, and the lint follow-up aa01c5536. Each branch re-verified this record against its own changes (sections above). The merge itself kept both sides; the only code it combined was test code in `client_coordinator_actor.rs`. aa01c5536 is mechanical: rustfmt, an `async-trait` patch bump, `as_chunks`, and test checks made `const`. No wire format, tag byte, settings key, pose owner, crate boundary or relay rule changed. Decision holds. Verified with `cargo test --workspace --tests` (3,244 passed), xr-client `cargo test --workspace` (516 passed) and clippy `-D warnings` clean in both.

## Re-verification — 2026-10-07 (b63d35f8a)

Merging fix/xr-held-above-route touches this record's paths only with a benchmark-only `#[func] pin_thread_to_l3` (no wire, tag, record-size or decode change) and aim-ray/priority wiring in `graph_scene.gd` (no settings key, physics write or pose-owner change). Decision holds.

## Re-verification — 2026-10-07 (ADR-2135: f275173a3, 08a3e2a41, 96d9c426d)

ADR-2135 changes `xr-client/rust/src/binary_protocol.rs` only through GDScript-facing methods and an extra call after an applied `0x23` action. No tag byte or dispatch arm changed. Decision holds. Verified at 96d9c426d on f95dc554f: server `cargo test --lib` 1,565 passed, 0 failed, 6 ignored; `cargo test -p visionclaw-tri-layout` 22 + 2 doc; xr-client `cargo test --workspace` 527 passed; client vitest 1,264; clippy `-D warnings` and fmt clean on the server lib, the new crate and the xr-client workspace.

## Re-verification — 2026-10-08 at 31bc3d3a1 (ADR-2135 amendment, ADR-2136)

`xr-client/rust/src/binary_protocol.rs` changes only two Godot methods (`agent_drift_offset`, `graph_robust_bounds` lose their separation argument). Tag dispatch is untouched. Decision holds. xr-client workspace: 549 passed. Citations at 31bc3d3a1: `xr-client/rust/src/binary_protocol.rs:1486`, `:1908`.

## Re-checked at b4a175412 (2026-10-19)

Governed change since `31bc3d3a1`: `src/utils/binary_protocol.rs` (tests only: `broadcast_ack_wire_tests`) and `xr-client/rust/src/binary_protocol.rs` (ADR-2139/ADR-2141: freshness gate loses full/delta, `0x34` ack encoder added). `binary_settings_protocol.rs` and both `visionclaw-xr-presence` files are unchanged. **Holds**, every clause re-opened:

- Tag byte selects the codec: server `decode_node_data` match `src/utils/binary_protocol.rs:608-622` (`1`/`2` explicit upgrade errors, `PROTOCOL_V3`, `PROTOCOL_V5` `:612`, unknown `v => Err("Unknown protocol version")` `:621`). XR `decode_position_frame_with_sequence` `xr-client/rust/src/binary_protocol.rs:458-500` (`BadVersion` `:486`, `Misaligned` `:494`, truncated V5 sequence `TooShort` `:474-479`).
- Disjoint per-socket spaces still hold: settings `0x05` `src/protocols/binary_settings_protocol.rs:244,368,443,520`; presence `OPCODE_AVATAR_POSE = 0x43` `crates/visionclaw-xr-presence/src/wire.rs:9`, `OPCODE_AGENT_PRESENCE = 0x44` `.../agent_presence.rs:40`. Server demultiplexer rejects unknown tags (`decode_message` `:1836` `InvalidMessageType`; multiplexed `decode` `:1941`).
- The per-opcode malformed policy matrix stands: `0x23` server strict (`decode_agent_actions` `:1675-1706`, "Truncated event length/data" errors), XR tolerant prefix parse (`decode_agent_action_frame` `xr-client/rust/src/binary_protocol.rs:861-900`).
- One registry addition since the last stamp: `0x34` `BROADCAST_ACK` (client to server, `MessageType::BroadcastAck`, server `:1866`), allocated in `PROTOCOL-registry.md` (row at `:58`) as the rule requires. It is a registry transaction done correctly, not an out-of-band tag.

Re-verified 2026-10-30 at c75004696: `xr-client/rust/src/binary_protocol.rs` only gains the `#[func]` `default_color_mode_for_backend` and a doc line on `set_color_mode` (ADR-2143 A6); no wire constant, decoder, tag or envelope is touched. Tag dispatch anchors at HEAD: `decode_position_frame_with_sequence` `:458`, `OPCODE_BROADCAST_ACK` `:510`, `FreshnessGate` `:604`. The decision holds.

Re-verified 2026-10-30 at feb3c81a3 (merge of `xr/p1-a`, phase-1 XR; ADR-2158/2159/2164). Source reading, no cargo run. Of the governed paths only `xr-client/rust/src/binary_protocol.rs` changed (+448/-1). No `PROTOCOL_*`, `OPCODE_*` or tag literal was added, removed or edited, and no hunk touches the dispatch and decoder range (old lines 441-956). The new mask, AABB and link helpers read decoded state only, and the new node-metadata fields come from the JSON `initialGraphLoad` text message, not a tagged binary frame. Each `BackendConnection` (VisionClaw, Codescape) owns its own `BinaryProtocolClient` and socket (`xr-client/scripts/backend_connection.gd:86`), so every socket is still demultiplexed on its own and no demultiplexer is shared. Tag anchors at HEAD (moved): `PROTOCOL_V3 = 0x03` `:25`, `PROTOCOL_V5 = 0x05` `:29`, `decode_position_frame_with_sequence` `:595`, `OPCODE_BROADCAST_ACK = 0x34` `:647`, `FreshnessGate` `:741`, XR tolerant `0x23` parse `decode_agent_action_frame` `:999-1036`. The server and presence paths are unchanged since c750046962. The decision holds.

Re-verified 2026-10-30 at b1835a4d0. The only change since feb3c81a3 is two reset calls in `connect_to_url` (`binary_protocol.rs`); no tag byte, dispatch arm or registry entry changed. xr-client lib tests 460/0 on the HP.

Re-verified 2026-10-30 at 2a763c423 (merge of `xr/ux-pick` plus `xr/ux-wire`, spatial-volume UX). `binary_protocol.rs` gains only the two per-slot render readers (`:2082-2105`). No tag byte, dispatch arm or registry entry changed. xr-client lib tests 461/0 on the HP.

Re-verified 2026-11-01 at `484d9392f` (xr/grab-client, ADR-2172). The only change to `binary_protocol.rs` since `2a763c423` is one additive `#[func]`, `hunt_grabs` (ADR-2172), a per-frame render-position pin. No tag byte, registry or dispatch changed. The decision holds.

Re-verified 2026-11-01 at `232130a64` (xr/grab-client, ADR-2172 review fixes). The only change to `binary_protocol.rs` since `484d9392f` is the held-node exclusion of the volume refit (`full_aabb_of` / `render_aabb_ids` take a set of ids). No tag byte, registry entry or dispatch path changed. The decision holds.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

## Re-verification — 2026-11-01 (`e99c16d31`)

`xr-client/rust/src/binary_protocol.rs` gained two doc-comment lines on `node_position` and a `pub(crate) fn render_store()` accessor; nothing in decoding, framing or dispatch changed (`git diff e333e179c^ e333e179c -- xr-client/rust/src/binary_protocol.rs`, 8 lines). Nothing this record decides is affected. Evidence: `cargo test` (618 passed, 0 failed).

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` changes `xr-client/rust/src/binary_protocol.rs` only on the `0x23` agent-action ingest (state frames, pure `ingest_agent_actions`, fixture tests). The position frame decode this record governs is untouched. The decision holds unchanged.

## Re-verification — 2026-11-01 (`abcf36db1`, branch `viz/edge-tracking`)

Re-verified after the R23 fixes. `xr-client/rust/src/binary_protocol.rs` changes one doc comment (`set_agent_anchors`) and adds one test; no wire constant, decoder, tag or envelope changes. Every claim in this record holds. Evidence: `cargo test` in `xr-client/rust` (623 passed), server `cargo test --lib` (1781 passed, `CUDA_VISIBLE_DEVICES=1`), client vitest (1540 passed), GUT on a fresh `.so` (553 passed, 0 failed, `gut_guard` ok). Not run: the headset.

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path change since the last stamp: `xr-client/rust/src/binary_protocol.rs` (`6b811f7a1`): provenance fields on `NodeMetaWire`, a `ChunkAdmission` type alias and an `as_chunks` rewrite. No tag was allocated, removed or reinterpreted, and the dispatch arms are unchanged. **Decision unaffected.**

Re-run: `git diff abcf36db1..81e711267 -- src/utils/binary_protocol.rs xr-client/rust/src/binary_protocol.rs src/protocols/binary_settings_protocol.rs crates/visionclaw-xr-presence/src/wire.rs crates/visionclaw-xr-presence/src/agent_presence.rs`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `81e711267`: `xr-client/rust/src/binary_protocol.rs` (`d4e5da63d`, `415c0d6d3`, ADR-2188 overview path). Its hunks sit at `:515`, `:1631`, `:2423`, `:2484` and in tests. They add the edge helpers `neighbours_in` and `edge_count_for_class_mask`, which read decoded state, and the highlight and label `#[func]`s. No tag byte, opcode constant, dispatch arm or registry entry is allocated or changed; a grep of the diff for `PROTOCOL_`, `OPCODE_`, `MSG_` and hex tag literals returns nothing. Current dispatch anchors: `decode_position_frame_with_sequence` `:646`, `OPCODE_BROADCAST_ACK` `:698`, `FreshnessGate` `:795`, `MSG_AGENT_ACTION = 0x23` `:998`. The tolerant `0x23` prefix parse `decode_agent_action_frame` (cited at `:861-900` on 2026-10-19) is now `:1107`. **Decision unaffected.** Re-run: `git diff 81e711267..7bd25427e -- <verified_paths>`. Checked by reading that diff; the tests were not re-run for this stamp.

## Re-verification — 2026-11-10 (`eba81532a`)

Governed-path change since `7bd25427e`: `xr-client/rust/src/binary_protocol.rs`: `cargo fmt` (`05a057268`, layout only) and the clippy clean-up (`f3d5acc43`), the `stream_live` signal (`:1315`) and `set_local_quality_filter` (`:1749`). No tag byte, opcode constant, dispatch arm or registry entry is allocated or changed; a grep of the diff for `PROTOCOL_`, `OPCODE_`, `MSG_` and hex tag literals returns nothing. Current dispatch anchors: `decode_position_frame_with_sequence` `:671`, `OPCODE_BROADCAST_ACK` `:723`, `MSG_AGENT_ACTION` `:1028`, the agent-action route at the head of `emit_frame` `:2812`. `docs/reference/binary-protocol.md` was rewritten in the same slice (`eba81532a`) to describe only the dispatch this record governs (V5/V3, `0x23`, `0x34`). **Decision unaffected.** Re-run: `git diff 7bd25427e..eba81532a -- <verified_paths>`. Checked by reading that diff; `scripts/xr-gate.sh` passed at `eba81532a` (both XR crates' fmt, clippy and tests; headless Godot 4.8-beta2 parse check and GUT, 676 of 679 passing, 3 pending for want of a GL renderer).

## Re-verification — 2026-12-23 (`3cfb03d1c`)

The XR branch `revamp/xr-legible-hands` changes governed files:

- `xr-client/rust/src/binary_protocol.rs`: three additions for GDScript (`nodes_near_masked`, `drawn_scale_of`, `has_communities`) and the shared class-mask test behind them. No decoder, encoder, tag or record field is touched.

**Not checked clause by clause** (corrected 2026-12-26). Tag dispatch and the rejection of unknown tags are unchanged.

Checked by reading the change against the Decision, with `cargo test` in `xr-client/rust` (724 passed, 3 ignored) and headless GUT (731 of 740 passed; 6 fail on this machine's fonts, as they do without the change). No headset, real GPU or live server was used, so the acceptance boundary is unchanged.

## Re-verification — 2026-12-23 (`ef618c814`)

- `src/protocols/binary_settings_protocol.rs`, which earlier sections cite, is deleted: no module declared it. The settings `0x05` this record governs is in the built copy, `crates/visionclaw-protocol/src/protocols/binary_settings_protocol.rs` (`:255` written, `:383` read), and `verified_paths` now names that file. The two copies used the same tag values; the built one differs in fixes to delta encoding, compression and non-finite numbers.
- `src/utils/binary_protocol.rs`: `encode_position_frame` is now the only position encoder and writes the V5 envelope directly. A test compares its bytes with the previous encoder's, and the shared fixtures are pinned to it (`adr_2019_shared_fixture_equivalence`). `MultiplexedMessage`, `ControlFrame` and the `MessageType` values only they used (`0x00`, `0x03`) are removed; nothing sent them. The remaining values are `0x02` (inbound, answered), `0x23` and `0x34`. Unknown position versions are still refused.
- `0x44` is allocated but staged: `/ws/presence` decodes every binary frame as `0x43`, so an inbound `0x44` is refused. The room actor can encode and fan it out, but only its tests ask it to.

No tag byte is allocated or changed. **Decision unaffected.** Checked by reading the diff and running the server library's `binary_protocol` and `adr_20` tests; no live socket was used.

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `ef618c814`:

- `src/utils/binary_protocol.rs`: `NodeClassFlags::is_empty`, and the encoder writes its fields through `as_chunks_mut`. No tag byte, and no byte of any frame, changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `src/utils/binary_protocol.rs`: the merge brings in the changes the notes above describe and no others. One encoder writes the V5 envelope and the 52-byte records; the decoder, the record layout and the refusal of unknown tags are as they were. No tag byte is allocated or changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`77358b7fc`, unused headset functions removed)

No tag byte, dispatch arm or registry entry changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`xr-client/rust/src/binary_protocol.rs`: `77358b7fc` removes functions and signals that nothing called. No tag byte is allocated, dropped or dispatched differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`binary_protocol.rs`: a failed dial now reports its reason (a new inbox item and the `connection_failed` signal). No tag byte or dispatch changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`binary_protocol.rs`: a new method finds nodes by name for the scene. No tag byte or dispatch changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (818 passed, 3 ignored) and the GUT suite headless (900 passed, 3 pending, of 903). No headset was used.

## Re-verified 2026-12-24 (`1cec30460`, review of ADR-2262)

`binary_protocol.rs`: a method that asks whether an offered node is still on screen. No tag byte or dispatch changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (820 passed, 3 ignored) and the GUT suite headless (921 tests, 3 pending; see ADR-2262 on failures under load). No headset was used.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`wire.rs` shares its pose reading and writing with the new `room_frame.rs`; tag `0x43` and both of its layouts are unchanged, byte for byte (`tests/golden/room_frame_0x43.bin` was recorded from the old writer). `binary_protocol.rs` dispatches as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

`binary_protocol.rs` (headset) reads one more optional key, `quiet_s`, from the JSON payload of a `0x23` state frame. The tag byte, the frame's layout and its dispatch are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

`binary_protocol.rs`: the payload key `blocked` of a `0x23` state frame is read (ADR-2266, decision 8). No byte of any frame's layout changes. No tag is added.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`935a0726a`, hulls come back after a partial cut)

`binary_protocol.rs`: the dictionary of a hull mesh says how many clusters there are. No tag and no frame changes.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

`binary_protocol.rs`: one more outbound text message (`nodePin`), which the server already took. No tag byte is added, dropped or read otherwise.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f584eb300`, titles in Rust and far shapes)

`xr-client/rust/src/binary_protocol.rs`: candidates for titles are handed to `title_pick.rs` instead of to a script, and an agent's words are kept through keep-alives. No tag byte is added, read differently or dispatched elsewhere.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`cc4cb2e7d`, the headset names the page)

`binary_protocol.rs`: a field more in outbound text messages. No tag byte is added, dropped or read otherwise.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

`binary_protocol.rs`: when an agent's question ends, and the page in outbound layout messages. No tag byte is added or read differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2a69fcffa`, pointers with the frames, a route in two calls)

`binary_protocol.rs`: one test more. No tag byte is added or read differently.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`52a604146`, agents that leave and sources that stop)

One comment in `xr-client/rust/src/binary_protocol.rs` names the desktop's payload reader by its present name. No code changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 12 clauses hold, 4 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

17 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- In the settings codec byte 0 is a compression flag and the tag is byte 1; an unknown byte 0 is not refused. (VC-WIRE-TAGS-UNREGISTERED)
- No live receiver answers an old frame with an upgrade error: the clients drop it, and the server takes the old V2 byte `0x02` as voice data. (VC-WIRE-TAGS-UNREGISTERED)
- PROTOCOL-registry lacks `0x02` on `/wss` and eight of the nine tags of the settings codec. (VC-WIRE-TAGS-UNREGISTERED)
- No socket uses the settings codec. (VC-WIRE-TAGS-UNREGISTERED)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- Graph socket: byte 0 selects the codec; 0x03 is a bare V3 body and 0x05 a V5 envelope (`src/utils/binary_protocol.rs:501-516`, `xr-client/rust/src/binary_protocol.rs:744-764`)
- The server position decoder, called only by tests, refuses V1 and V2 with an explicit upgrade error (`src/utils/binary_protocol.rs:505-506`)
- Unknown tags on the graph and presence sockets are rejected, never reinterpreted (0x02 to the server is a known voice tag) (`src/utils/binary_protocol.rs:1839`, `src/handlers/socket_flow_handler/binary_protocol.rs:88-99`)
- The registry allocates tags per socket: graph, settings and presence spaces are separate, so 0x05 may appear twice (`docs/PROTOCOL-registry.md:82-100`, `src/utils/binary_protocol.rs:11`)
- Graph and presence sockets are demultiplexed separately, with no shared demultiplexer (`src/handlers/socket_flow_handler/binary_protocol.rs:55`, `src/handlers/presence_handler.rs:664`)
- XR position frames: unknown version, misaligned body or a cut V5 sequence rejects the whole frame (`xr-client/rust/src/binary_protocol.rs:734-768`, `xr-client/rust/tests/wire_freshness_and_frame_policy.rs`)
- The server position decoder, called only by tests, is all-or-nothing on malformed frames (`src/utils/binary_protocol.rs:508-533`)
- Browser position frames: complete records are kept and a torn tail is dropped (`client/src/types/binaryProtocol.ts:174-206`)
- 0x23 in the headset is a tolerant prefix parse: complete events before a truncation are accepted (`xr-client/rust/src/binary_protocol.rs:1217-1262`)
- The server 0x23 batch decoder, called only by tests, refuses a truncated or over-counted batch whole (`src/utils/binary_protocol.rs:1730-1764`, `client_coordinator_actor.rs:2724`)
- The browser position decoder declines 0x23, 0x43 and 0x44 outright (`client/src/types/binaryProtocol.ts:78`, `client/src/store/websocket/binaryProtocol.ts:257-259`)
- Browser and XR decoders are tested against fixtures pinned to the server encoder (`client/src/types/__tests__/wireFixtures.test.ts`, `xr-client/rust/tests/wire_freshness_and_frame_policy.rs`)
