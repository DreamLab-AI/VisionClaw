---
id: ADR-2018
title: The graph frame is a frozen 52-byte inline-analytics V3 record wrapped additively by the V5 sequence envelope
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 860f6c5038eb804b649ab3d7e2e63c4b477371b4
verified_paths: [src/utils/binary_protocol.rs, xr-client/rust/src/binary_protocol.rs]
owner: jjohare
review_trigger: a new GPU analytics field that cannot fit an existing slot, or any need to change the 52-byte node-record layout
repo: visionclaw
domain: PROTOCOL-registry
lineage: "Retires legacy ADR-061 D1/D2 (28B forever + separate JSON analytics channel); ADR-031 (36->52B tail); ADR-102 §2 (shipped 52B WireNodeDataItemV3); ADR-137 §5 (V5 wrapper)."
---

# ADR-2018 — The graph frame is a frozen 52-byte inline-analytics V3 record wrapped additively by the V5 sequence envelope

## Context

GPU physics produces sticky per-node analytics (sssp distance/parent, cluster,
anomaly, community, centrality) every frame. The legacy plan (ADR-061 D1/D2)
kept a 28-byte record forever and shipped analytics out-of-band as JSON,
splitting one truth across two channels that could disagree. V3 instead folded
the analytics inline; the record grew 36->52 bytes (ADR-031, ADR-102 §2). V5
(ADR-137 §5) then needed monotonic ordering for delta/full broadcast dedup
without disturbing the byte layout every client already parses.

## Decision

The node record is `WireNodeDataItemV3`: a fixed **52-byte** frame carrying
nine fields — `id`/`position`/`velocity` plus the six sticky analytics values
(sssp distance/parent, cluster, anomaly, community, centrality) — and
`WIRE_V3_ITEM_SIZE == 52` is a hard,
test-asserted invariant. V5 is purely additive: `[0x05][u64 broadcast_seq
LE][52B/node V3 body]` — the decoder skips the 8-byte sequence and delegates to
the unchanged V3 codec. The V3 body is therefore **frozen**: no field may be
resized, reordered, or repurposed. New analytics extend the registry only via a
**new tag with a new documented length**, never by mutating the 52-byte record.
This forecloses silent layout drift and the two-channel analytics split.

The slot names are this server's graph. Codescape writes its own values into the same
record, among them hops and parent from a focus in the two path slots and activity heat in
the anomaly slot (ADR-2143, decision 6); widths and offsets are the same. This server's live
stream leaves the two path slots empty (infinity and -1), and a path comes from its own route.

## Consequences

- One wire truth: the analytics carried in the record arrive with the positions, so they
  cannot desynchronise, and the size assertion fails the build loudly if anyone
  edits the struct without updating the invariant.
- The 52-byte record is a fixed budget: a tenth analytic that will not fit an
  existing slot forces a new tag/codec rather than a cheap in-place edit — the
  intended cost of freezing.
- V5's 8 bytes/frame overhead buys ordering; encoders and decoders must agree
  the sequence is skipped, not interpreted, before the V3 body.

## Verification

At e0f8cd896: `src/utils/binary_protocol.rs` — `WireNodeDataItemV3` carries
`sssp_distance/sssp_parent/cluster_id/anomaly_score/community_id/centrality`
(layout comment lines 38-51); `test_wire_format_size` asserts
`WIRE_V3_ITEM_SIZE == 52`. The decoder `match protocol_version` routes `5 =>`
through an 8-byte skip then `decode_node_data_v3(&payload[8..])`. Client
mirror `xr-client/rust/src/binary_protocol.rs` fixes `NODE_RECORD_BYTES = 52`,
`PROTOCOL_V5 = 0x05`, `V5_SEQ_BYTES = 8`.

## Closeout extension — 2026-09-04

Work package: **CP-01/06**. Owner remains `jjohare`, with protocol, identity and XR maintainers responsible for their respective boundaries.

The XR decoder skips V5 sequence bytes; a sequence envelope alone does not establish consumer ordering. All 218 XR Rust library tests pass, including the sequence-skip test.

**Acceptance condition:** Define and test consumer freshness across full/delta production and reconnects, using decreasing/duplicate sequences and a shared server/client fixture. Preserve the 52-byte record.

Dependencies: CP-01 release identity and CP-04 authority where authenticated actions cross the wire. Reopen on the existing review trigger, a changed opcode or a failing freshness/visibility probe. Existing verification and activation fields retain their historical scope; this annex records source/local tests at `b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`, not a new live certification.

See [rendered-state review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/xr-render-snapshot.json).

## Acceptance progress — 2026-09-05

**Implemented.** Consumer freshness now exists as an enforced contract rather than
an envelope field the consumer discarded.

- `decode_position_frame_with_sequence` returns the V5 broadcast sequence
  alongside the records; `decode_position_frame` is retained as a
  sequence-discarding wrapper. A V3 frame yields `None` — it makes no ordering
  claim at all, and that is now explicit in the type rather than implicit in a
  skipped read.
- `FreshnessGate` implements the ordering contract: increasing sequence accepted;
  equal rejected as duplicate; lower rejected as stale; unsequenced V3 accepted
  but never moving the watermark; after `reconnect()` only a `Full` frame may
  re-baseline (a producer restart legitimately moves the sequence backwards),
  and a `Delta` arriving before that snapshot is refused for want of a baseline.
  `admit_frame` decodes and gates in one step, withholding records on rejection
  so a caller cannot apply a frame the gate refused.
- Wired live: `BinaryProtocolClient` gates every inbound position frame,
  arms a resync on `Disconnected`, and exposes `freshness_counters()`
  (`[stale, duplicate, awaiting_resync, resyncs]`) so the ordering problem is
  observable on a deployment rather than only in tests.
- The 52-byte record is untouched; a fixture test asserts the frozen size and
  that the V5 envelope is purely additive over the V3 body.

**Shared server/client fixture.** `crates/visionclaw-protocol/src/wire_fixtures.rs`
is the single source of the frame bytes. It is dependency-free, so the
deliberately isolated `xr-client/rust` workspace includes the *same source file*
by `#[path]` rather than taking on the domain crate's tree. A server-side test
pins those fixtures to the real encoder byte for byte, so the fixture is a pinned
rendering of the producer, not a second implementation of the protocol.

**Tests run.**

- `cargo test --lib` and `cargo test` in `xr-client/rust` — 227 lib + 75
  integration pass, including 23 in `tests/wire_freshness_and_frame_policy.rs`
  (decreasing, duplicate, full/delta interleaving, reconnect resync, delta before
  resync, unsequenced V3, frozen record size).
- `cargo test --lib --no-default-features adr_20` in the server crate — 34 pass,
  including the fixture/encoder equivalence and V5-additivity checks.

**Governed paths changed.** `xr-client/rust/src/binary_protocol.rs`,
`xr-client/rust/tests/wire_freshness_and_frame_policy.rs`,
`crates/visionclaw-protocol/src/wire_fixtures.rs`,
`crates/visionclaw-protocol/src/lib.rs`, `src/utils/binary_protocol.rs` (tests).

**Open.** The gate is exercised against fixtures and in unit tests, not against a
live concurrent full/delta producer pair or a real reconnect to a restarted
server. `implementation_status` is unchanged: the ordering contract is
implemented and tested at the consumer, but end-to-end certification against live
production remains outstanding.

## Amendment — 2026-10-19: the consumer freshness gate no longer distinguishes full from delta

**What changed.** The decision (52-byte V3 record, additive V5 envelope) holds. The *Acceptance progress — 2026-09-05* text describing the XR `FreshnessGate` is superseded by ADR-2139 and ADR-2141: position frames are full snapshots streamed per client, so there are no deltas to gate. `FrameKind`, `Freshness::RejectAwaitingResync` and `FreshnessStats::rejected_awaiting_resync` are deleted. `FreshnessGate::admit(sequence)` / `admit_frame(bytes)` take no `kind`: the first sequenced frame after `reconnect()` re-baselines (`AcceptResync`), equal is `RejectDuplicate`, lower is `RejectStale`, V3 is `AcceptUnsequenced` and never moves the watermark. `freshness_counters()` returns `[stale, duplicate, resyncs]` (three values, not four). New in the same file: `encode_broadcast_ack` / `ack_sequence` / `admit_and_ack` (the `0x34` acknowledgement, ADR-2141), sent only for applied frames.

**Evidence at b4a175412.** `xr-client/rust/src/binary_protocol.rs`: `PROTOCOL_V5 = 0x05` `:29`, `V5_SEQ_BYTES = 8` `:30`, `NODE_RECORD_BYTES = 52` `:32`, `decode_position_frame_with_sequence` `:458`, `OPCODE_BROADCAST_ACK` and `encode_broadcast_ack` `:510-528`, `FreshnessGate` `:604`, `record_is_52_bytes` `:2422`. Server `src/utils/binary_protocol.rs`: `WIRE_V3_ITEM_SIZE` `:72` with the compile-time `== 52` assert `:90` and `test_wire_format_size` `:1092`; `WIRE_V5_SEQ_SIZE == 8` `:98-102`; `PROTOCOL_V5` decode arm `:612` skips the sequence and calls `decode_node_data_v3`; V5 encoder prefix `src/actors/client_coordinator_actor.rs:558`. The 52-byte layout, tag byte and 8-byte sequence are untouched, so the frozen-record decision stands.

**Governing doc:** `docs/PROTOCOL-registry.md` already states the no-delta rule (policy 6) and the `0x34` ack row; its stale `binary_protocol.rs` anchors (V5 branch `:592`, seq reject `:594`, 52-byte assert `:93`, seq lock `:102`, V3 `:12`, struct `:44`, version policy `:506-522`) and the xr-client anchors `:25-28` were refreshed to `:612`, `:614`, `:90`, `:99`, `:11`, `:43`, `:608-622` and `:29-32`.

Re-verified 2026-10-30 at c75004696: `xr-client/rust/src/binary_protocol.rs` only gains the `#[func]` `default_color_mode_for_backend` and a doc line on `set_color_mode` (ADR-2143 A6); no wire constant, decoder, tag or envelope is touched. Anchors at HEAD: `PROTOCOL_V5` `binary_protocol.rs:29`, `V5_SEQ_BYTES` `:30`, `NODE_RECORD_BYTES` `:32`, `decode_position_frame_with_sequence` `:458`, `OPCODE_BROADCAST_ACK` `:510`, `FreshnessGate` `:604`. Anchors cited below line 1250 in older sections have shifted (`record_memory_flash` `:1494`, `agent_drift_offset` `:1512`, `graph_robust_bounds` `:1936`). The decision holds.

Re-verified 2026-10-30 at feb3c81a3 (merge of `xr/p1-a`, phase-1 XR: multi-backend, volumes, render slots, links; ADR-2158/2159/2164). Source reading, no cargo or Godot run. `git diff c750046962 feb3c81a3 -- xr-client/rust/src/binary_protocol.rs` is +448/-1. No hunk touches old lines 441-956, the range that holds `decode_position_frame_with_sequence`, `OPCODE_BROADCAST_ACK`/`encode_broadcast_ack`, `FreshnessGate` and `decode_agent_action_frame`. The one removed line splits `set_node_kind(.., node_class_code(u.kind))` into a local, so the store also records the class in a side map. The additions are read-only helpers over already-decoded state: `ids_for_class_mask`, `edges_for_class_mask`, `full_aabb_of`, and the `#[func]`s `node_ids_for_mask`, `edges_for_mask`, `class_of`, `render_aabb_ids`, `set_pack_slot`, `iri_table`, `code_refs` and `join_code_links`. Three `NodeMetaWire` fields (`iris`, `ontology_refs`, `source_file`) are parsed from the JSON `initialGraphLoad` text message, which carries no tag byte and is not the binary record. No wire constant, record field, envelope byte or decode branch changed: `PROTOCOL_V5 = 0x05` `binary_protocol.rs:29`, `V5_SEQ_BYTES = 8` `:30`, `NODE_RECORD_BYTES = 52` `:32`, all on the same lines as before. Moved anchors: `decode_position_frame` `:583`, `decode_position_frame_with_sequence` `:595`, `OPCODE_BROADCAST_ACK` `:647`, `encode_broadcast_ack` `:652`, `FreshnessGate` `:741`, `FreshnessGate::reconnect` `:772`, resync armed on a drained `Disconnected` `:1257`, `record_is_52_bytes` `:2758`; `record_memory_flash` `:1659`, `agent_drift_offset` `:1677`, `graph_robust_bounds` `:2106`. **Open item, not a breach:** `connect_to_url` (`:1204`) and `close` (`:1228`) now abort the old pump and swap in a fresh inbox. An aborted pump never reaches its `Disconnected` push (`transport.rs:132`), so an explicit redial does not arm the freshness resync. The HUD Reconnect button and the initial join reach it through `BackendConnection.open()` (`graph_scene.gd:1932`, `backend_connection.gd:110`); the volume and focus buttons do not redial. This was already true before phase-1 (`graph_scene.gd` `close()` then `connect_to_url` at c750046962 `:1597`, `:1624`). The new inbox swap only adds a sub-frame race: a natural `Disconnected` still queued when `BackendConnection._dial` (`backend_connection.gd:316`) redials is now discarded rather than drained. The gate contract recorded in the 2026-10-19 amendment is unchanged. The decision holds.

Re-verified 2026-10-30 at b1835a4d0. The only change since feb3c81a3 is in `connect_to_url`, outside the codec range: an explicit redial now calls `FreshnessGate::reconnect()` (and the refetch cooldown reset), because an aborted pump never emits `Disconnected`. This implements this ADR's resync-on-reconnect rule on a path that previously skipped it; record layout, envelope, offsets and tags are untouched. xr-client lib tests 460/0 on the HP.

Re-verified 2026-10-30 at 2a763c423 (spatial-volume UX: merge of `xr/ux-pick` 3b8babe89 plus `xr/ux-wire`). The only change to `binary_protocol.rs` since b1835a4d0 is two additive read-only `#[func]` accessors, `get_render_ids_for_slot` / `get_render_positions_for_slot` (`:2082-2105`), well outside the codec range `:441-956`. No byte of the 52-byte V3 record or the V5 envelope changed. xr-client lib tests 461/0 on the HP.

Re-verified 2026-11-01 at `484d9392f` (xr/grab-client, ADR-2172). The only change to `binary_protocol.rs` since `2a763c423` is one additive `#[func]`, `hunt_grabs` (ADR-2172), a per-frame render-position pin that touches no codec, record size or envelope. The decision holds.

Re-verified 2026-11-01 at `232130a64` (xr/grab-client, ADR-2172 review fixes). The only change to `binary_protocol.rs` since `484d9392f` is the held-node exclusion of the volume refit: `full_aabb_of` / `render_aabb_ids` take a set of ids instead of one. It reads no byte of the 52-byte V3 record or the V5 envelope, and touches no codec. The decision holds.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 8 clauses hold, 2 differ, 1 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- Codescape uses two of the slots for other values, as ADR-2143 decided; this record was not amended. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**
- The live stream leaves the two path slots empty; a path comes from its own route. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- A new analytic is added only under a new tag with a new documented length

**Holds**

- The server's V3 node record is 52 bytes with nine fields: id, position, velocity and six analytics slots (`src/utils/binary_protocol.rs:38-51`, `crates/visionclaw-wire/src/lib.rs:76-86`)
- WIRE_V3_ITEM_SIZE == 52 is asserted, at compile time and in a test (`src/utils/binary_protocol.rs`)
- V5 is [0x05][u64 sequence LE][V3 records]; the server decoder skips 8 bytes and calls the V3 codec (`src/utils/binary_protocol.rs:445-447`)
- The XR, web and Codescape clients read the same 52-byte record and 8-byte V5 sequence (`xr-client/rust/src/binary_protocol.rs:29-32`, `client/src/types/binaryProtocol.ts:83`)
- No V3 field has been resized or reordered (`src/utils/binary_protocol.rs`, `crates/visionclaw-wire/src/lib.rs:147-190`)
- The XR client alone gates freshness: lower or equal sequences are rejected, and bare V3 is accepted (`xr-client/rust/src/binary_protocol.rs:919-960`)
- On the XR client a reconnect re-baselines the sequence at the first sequenced frame (`xr-client/rust/src/binary_protocol.rs:914`)
- The XR client acknowledges (0x34) only sequenced frames it applied (`xr-client/rust/src/binary_protocol.rs:983-993`)

**Read since.** Only what had changed in the cited files was read, not every clause again.

- **`49bc08afa`, the box of a graph and quieter logs (read 2026-12-28).** `binary_protocol.rs`: the box that orders a graph's layers comes from the positions the last pack wrote (`drawn_aabb`), a held node included. What is drawn, decoded and sent is the same. The clauses hold as before.
- **`860f6c503`, one group of cores (read 2026-12-29).** `binary_protocol.rs`: one comment, on the function that keeps the main thread to a group of cores; no code changed. The clauses hold as before.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-23, `1b3873f23`.** The record is still 52 bytes with the same fields in the same places. `the_map_encoder_gives_the_scanning_encoders_bytes` compares it with the previous encoder, kept in the tests, over every overlap of classes; `the_v5_envelope_is_purely_additive_over_the_real_v3_body` and the shared V3 fixture pass. The server has no other position encoder, so it sends only V5 frames; the decoder still accepts a bare V3 one.
- **2026-12-24, `c0768af8e`.** `binary_protocol.rs` loses doors to Godot that nothing called, `freshness_counters()` among them (ADR-2238), so the citation of it above is history. The V3 and V5 decoders are untouched. The web decoders are now also held to V3 and V5 files the wire crate wrote.

**Earlier wording.** This entry replaced 40 sections on 2026-12-26; 17 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2018-frozen-52-byte-v3-record-v5-envelope.md`; a pointer elsewhere in this record to a re-verification means that text.
