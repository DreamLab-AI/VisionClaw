---
id: ADR-2134
title: The graph socket relays the memory explorer's beat clock and route to the same user's other sessions
date: 2026-10-07
decision_status: accepted
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 6de248a30a399cd20df31f06eefca1435799cb38
verified_paths: [src/handlers/socket_flow_handler/session_relay.rs, src/handlers/socket_flow_handler/message_routing.rs, src/actors/client_coordinator_actor.rs, crates/visionclaw-protocol/src/socket_flow_messages.rs, client/src/features/visualisation/memoryCloud/xrRelay.ts, xr-client/rust/src/beat.rs, xr-client/rust/src/pulse.rs, xr-client/scripts/beat_pulse.gd]
owner: jjohare
review_trigger: "Activation (staged → live): a desktop and headset filmed side by side with phase error below 30 ms. Review: a second consumer of beatClock or memoryRoute; any request to relay across users or rooms; a headset receipt showing desktop/headset phase error above 30 ms; a change to RECORD_AUDIO policy"
repo: visionclaw
domain: PROTOCOL-registry
---

# ADR-2134 — The graph socket relays the memory explorer's beat clock and route to the same user's other sessions

## Context
The desktop memory explorer (ADR-2133) keeps a beat clock `{bpm, phaseAt, confidence, source}` (`memoryCloud/beatClock.ts`) and a query route through the memory cloud. The Godot XR client should pulse to the same beat and draw the same route while the user wears the headset. Both clients already hold an authenticated `/wss` graph socket. Before this record there was no client→client path on it, and no way for a client to learn the server clock: the JSON pong only echoed the client's own timestamp. A session authenticated at the upgrade (NIP-98 header) also never reported its pubkey to the `ClientCoordinatorActor`, so the coordinator could not scope anything to it.

## Decision
- **Two client text frames, relayed same-user only.** `beatClock` `{bpm, phaseAt, confidence, source, sentAt?}` and `memoryRoute` `{snapshotId, seq, sentAt, path, sidecar, query}` sent on `/wss` are delivered to every *other* session whose coordinator pubkey equals the sender's, and to no other session (`ClientManager::relay_text_to_pubkey`). A sender with no authenticated pubkey gets one `error` frame and nothing is relayed.
- **Validated and re-serialised.** `bpm` ∈ [40, 220], `confidence` ∈ [0, 1], `phaseAt` ≥ 0 and finite, `source` ∈ {off, file, tap, spotify}; For `memoryRoute` the rules are those of the headset parser (`xr-client/rust/src/memory_route.rs`, xr-cloud): a non-blank `snapshotId` (≤ 128 chars); `path` with ≤ 64 snapshot row indices, root → answer, where an empty path clears the route and any bad entry rejects the frame; `sidecar` with bad entries dropped and ≤ 64 kept; `query` cut to 120 chars; `seq` and `sentAt` finite and ≥ 0. Rows rather than ids or geometry keep the frame small, and the headset resolves them against its own copy of the snapshot. Both suites read `xr-client/rust/tests/fixtures/memory_route_cases.json`. The raw frame is at most 16 KiB. The relayed frame is rebuilt from the validated fields only and stamped with `serverTime`; unknown keys never cross to another session.
- **Server clock.** When `sentAt` (the sender's clock) is present the relay rebases `phaseAt` onto the server clock (`phaseAt − sentAt + serverNow`). The JSON pong carries `serverTime`, so a receiver sets its offset from the round trip as `serverTime − (sent + rtt/2)`. The XR client keeps the minimum-RTT sample of the last eight.
- **Rate.** Per session and per kind, at most one relay every 250 ms (4 Hz). The newest held frame is flushed at the end of the interval, so the final state always lands. The desktop sends beat changes plus a 2 s heartbeat while on, a single `off` frame when it stops, and the live route every 10 s for a late-joining headset. Every route frame carries a fresh `seq` and `sentAt`, because the headset orders by (`sentAt`, `seq`). The headset drops a relayed clock after 6.5 s of silence.
- **Handshake identity reaches the coordinator.** `SetClientId` forwards an upgrade-time pubkey as `AuthenticateClient`.

## Consequences
- The headset pulses node halos, edge flow and memory bursts to the desktop's beat. Under reduced motion (the comfort default) nothing pulses (ADR-2107): halos, edges and bursts keep steady brightness and only the HUD Beat readout shows the tempo. xr-cloud's memory-cloud layer draws the relayed route and reads the beat from `BeatPulse` (`is_locked`, `beat_phase`, `beat_pulse`) through `beat_source`. While the cloud is shown, a `memory_flash` restyles the cloud sprites it names through `set_row_emphasis` and adds no geometry, because the scene is at the 100k-triangle budget. When no cloud is shown, it draws pooled rings on a stand-in point around the graph.
- Under `VISIONCLAW_DEV_MODE` every authenticated session shares the dev pubkey, so the relay reaches every dev session. That is accepted for LAN dev and impossible in release, which compiles the bypass out.
- The relay carries timing and memory-entry ids, never audio. Microphone beat detection (WP8) runs only on the headset, is opt-in and is never sent.
- Cost: one validation and one coordinator message per relayed frame, at ≤ 4 Hz per session.

## Verification
At `verified_commit`:
- `cargo test --lib -- session_relay relay_reaches_only`: 9 passed, covering validation bounds, rebasing, the frame cap, the 4 Hz trailing throttle, agreement with the headset parser on the shared cases, and same-pubkey-only delivery with sender exclusion through probe actors.
- `cargo test -p visionclaw-xr-gdext --test memory_route_relay_parity`: the headset half of the shared cases.
- `vitest run …/memoryCloud/__tests__/xrRelay.test.ts`: 6 passed (off silence, heartbeat, single off frame, throttle, route rows/sidecar/query with seq and sentAt, repeat, clear, cap).
- `cargo test -p visionclaw-xr-gdext`: beat, ping/pong and offset parsing under asymmetric round trips; heartbeat continuity; staleness.
- GUT `test_beat_pulse.gd` on HP Godot 4.6.1 drives frames through `_on_graph_text`.

Still unverified: a desktop and headset filmed side by side (phase error < 30 ms target), so `activation_status` stays `staged`.

## Re-verification — 2026-10-07 at 944cba88c (xr-graph halo quads and edge LOD merged)

The merge of `feat/xr-graph` (944cba88c) brings in xr-graph's halo quad layer (`NodesHaloMulti`, `node_halo_quad.gdshader`), its edge LOD (near cylinders plus far camera-facing ribbons sharing `edge_flow_common.gdshaderinc`) and the avatar quaternion slerp. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext` passes 344 library + 111 integration tests; GUT on HP Godot 4.6.1 (`--xr-mode off`) runs 161 tests, 158 passing and 3 GL-only tests pending headless.

`beat_pulse.gd` now writes `beat_pulse` to the live `NodesHaloMulti`, `EdgesMulti` and `EdgesRibbonMulti` materials, plus any remaining sphere-shell `next_pass`. The GUT test asserts that each live layer declares the uniform and carries the pulse, and it was red before this change. **Decision unaffected.**

## Re-verification — 2026-10-07 (089f196d6)

The position-stream fix reformatted `relay_text_to_pubkey` with rustfmt only: its behaviour, its pubkey scoping, the sender exclusion and `relay_reaches_only_the_same_pubkeys_other_sessions` are unchanged. The decision holds.

## Amendment — 2026-10-07 (35bd7c6bc): optional sidecar agreement counts on `memoryRoute`

The merge of `feat/xr-cloud-parity` (48e1bf327) widens the `memoryRoute` wire contract. The Decision's field list above is left as accepted; this amendment adds to it.

**Fields.** `memoryRoute` may carry `sidecarTotal` (every sidecar hit, sampled or not) and `sidecarAgree` (the sampled hits that are also in the desktop's local top-k). The desktop takes both from the panel's `sidecarAgreement` (`xrRelay.ts:113-117`). It sends them only for a finished route with a non-empty path, and only when the agreement's `inSample` equals the `sidecar` rows actually sent, so the counts never describe rows cut by the 64-row cap (`:115`). Without a sidecar response both are omitted. The sidecar's method, timings and hit objects stay in the HTTP query response and are never relayed (`xrRelay.ts:18-24`).

**Validation.** The counts decorate the frame and never decide whether it relays. `validate_memory_route` (`session_relay.rs:158`) reads each count with the same whole-number rule as a row (`as_row`, `:186`). It re-serialises the counts only as a pair satisfying `sidecar.len() ≤ sidecarTotal` and `sidecarAgree ≤ sidecar.len()`, measured on the filtered, capped `sidecar` (`:187-192`, `:203-206`). Otherwise both counts are dropped and the frame still relays. That covers one count alone, a negative, fractional or string value, total < sampled, or agree > sampled. The headset applies the identical rule in `SidecarStats::from_wire` (`memory_route.rs:249-252`). Four new cases in `memory_route_cases.json` hold the server and the headset to the same verdict. The largest valid route with both counts at `u32::MAX` still fits the 16 KiB frame cap.

**Backward compatibility.** Both counts are optional and additive:
- An older desktop sends no counts. The headset then shows only the sampled marks.
- An older server rebuilds frames from its validated fields, so it drops the counts. The headset again shows only the sampled marks.
- An older headset deserialises into a `WireRoute` without `deny_unknown_fields` (`git show 089f196d6:xr-client/rust/src/memory_route.rs:156`), so it ignores the counts.

No frame that was valid before is rejected now. `memory_route::WIRE_FIELDS` (`memory_route.rs:117-118`) lists the nine field names, and a Rust test checks them against `xrRelay.ts` `MemoryRouteFrame` (`:1763-1765`). PROTOCOL-registry 0.1.6 records the fields.

**Verification at 35bd7c6bc.**
- `session_relay.rs` tests: the 8 validator tests pass, including `memory_route_matches_the_headset_parser_rules` (pair cases) and `relay_agrees_with_the_headset_parser_on_the_shared_cases`. They were compiled in isolation (lines 1–267 plus the test module, `serde_json` only), because the root crate's `visionclaw-gpu` build script fails in this container: no `cuda_runtime.h`, and the fallback `semantic_forces` PTX has no `.entry`.
- `relay_reaches_only_the_same_pubkeys_other_sessions` (`client_coordinator_actor.rs`, unchanged) was not re-run.
- `xr-client/rust` `cargo test --offline` passes 384 library + 118 integration tests.
- `vitest run …/memoryCloud/__tests__/xrRelay.test.ts` passes 7.

Same-pubkey scoping, the throttle, rebasing and the frame cap are unchanged. `activation_status` stays `staged`.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `crates/visionclaw-protocol/src/socket_flow_messages.rs`: rustfmt only; `src/actors/client_coordinator_actor.rs`: the V3 encoder call passes its five class-id sets as one `NodeClassIds` (same sets, same bytes); struct-literal `ClientFilter` in tests; `src/handlers/socket_flow_handler/session_relay.rs`: rustfmt only; `xr-client/rust/src/beat.rs`: the NaN-rejecting `!(x > 0.0)` guards are written as explicit `is_nan() ||` checks (same truth table); `xr-client/rust/src/pulse.rs`: a module-level allow for gdext's generated `CallError` closures. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record); `cargo test --workspace` in `xr-client/rust`: 495 passed, 0 failed, before and after. **Still holds.**

## Re-verification — 2026-10-07 (aa01c5536)

This stamp covers the merge of `chore/clippy-sweep` (299aa35bc) with `feat/xr-cloud-parity`, and the lint follow-up aa01c5536. Each branch re-verified this record against its own changes (sections above). The merge itself kept both sides; the only code it combined was test code in `client_coordinator_actor.rs`. aa01c5536 is mechanical: rustfmt, an `async-trait` patch bump, `as_chunks`, and test checks made `const`. No wire format, tag byte, settings key, pose owner, crate boundary or relay rule changed. Decision holds. Verified with `cargo test --workspace --tests` (3,244 passed), xr-client `cargo test --workspace` (516 passed) and clippy `-D warnings` clean in both.

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`client_coordinator_actor.rs` adds congestion tracking and stall eviction (`record_congestion` `:315`, `evict_stalled` `:329`, called per broadcast at `:639`, plus a 1 s sweep at `:1232`). A client congested past its heartbeat timeout is unregistered, sent `CloseClientSession`, and has its transport shut. `relay_text_to_pubkey` (`:521`) is unchanged, so the same-pubkey routing, validation and 4 Hz limit hold. An evicted session simply stops receiving relays, as a disconnected one already did. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-07 at d38d430e6
`client_coordinator_actor.rs` gains `SetGpuComputeAddress` so backpressure acks follow the live physics actor. Same-pubkey relay routing is unchanged. Decision holds.

## Re-verification — 2026-10-07 (ADR-2135: f275173a3, 08a3e2a41, 96d9c426d)

ADR-2135 makes two changes here. `MemoryFlashCodec.parse` (`pulse.rs`) adds `agent_id` to each burst descriptor, taken from the frame's optional `agentId`. `beat_pulse.gd` `on_memory_flash` hands each flash to `record_memory_flash` for the separated-layout agent drift before the burst gating. The beat clock, the `memoryRoute` relay, tap tempo and microphone rules are untouched, and bursts render as before. Decision holds. The GUT test `test_memory_flashes_feed_the_agent_drift_even_with_bursts_off` was not run (no Godot). Verified at 96d9c426d on f95dc554f: server `cargo test --lib` 1,565 passed, 0 failed, 6 ignored; `cargo test -p visionclaw-tri-layout` 22 + 2 doc; xr-client `cargo test --workspace` 527 passed; client vitest 1,264; clippy `-D warnings` and fmt clean on the server lib, the new crate and the xr-client workspace.

## Re-verification — 2026-10-07 at 67ba41c98
Merge of feat/tri-separation (ground-plane triangle layout, ADR-2135) with main's restart re-wiring (d38d430e6). Both sides' notes above apply unchanged; the merge combines independent hunks. Decision holds.

## Re-checked at b4a175412 (2026-10-19)

**Holds.** `decision_status` still reads `proposed` although the relay is implemented and has been re-verified a dozen times; that is a ledger housekeeping item for the owner, not drift. Governed changes since 67ba41c98:
- `client_coordinator_actor.rs` was rewritten by ADR-2141 (per-client acknowledged position streaming). `message_routing.rs` dropped the legacy position-request text messages (`update_physics_params`, `request_full_snapshot`, `subscribe_position_updates`, ...). Neither touches the relay: `beatClock` and `memoryRoute` are still dispatched to `session_relay::handle_relay` (`message_routing.rs:64-68`), `relay_text_to_pubkey` is unchanged in behaviour (`client_coordinator_actor.rs:584-606`: empty pubkey delivers to nobody, the sender and other pubkeys are skipped), `AuthenticateClient` is still forwarded from `SetClientId` (`actor_messages.rs:23-24`), and `relay_reaches_only_the_same_pubkeys_other_sessions` is at `:1711`.
- `xr-client/rust/src/beat.rs` adds a provisional one-way offset (`ClockOffset::seed_provisional`, `:326`) that answers only until the first real ping lands and is then discarded (estate ER-26). The decision's rule is intact: the offset in use is still `serverTime − (sent + rtt/2)` from the minimum-RTT sample of the last eight (`WINDOW` 8, `:299`); the seed only stops a relayed frame with `rtt 0` from outranking every real ping.
- Constants at HEAD match the text: `RELAY_MIN_INTERVAL_MS` 250, `MAX_RELAY_FRAME_BYTES` 16 KiB, path/sidecar 64, query 120 chars, id 128, bpm 40..220, sources off/file/tap/spotify (`session_relay.rs:30-45`); the pong and relayed frames carry `serverTime` (`:144`, `:223`); an unauthenticated sender gets one `error` frame (`handle_relay`, `:331-350`); the headset drops a relayed clock after 6.5 s (`beat.rs:368`).
Not re-run: no build was permitted.

## Close-out 2026-10-30

Proposed for `accepted` under close-out rule 3a: the code has landed on main and has been
re-verified repeatedly. The 2026-10-19 re-check already called `proposed` a housekeeping item.
`verified_commit` moves to `772039bd172027af034d64befacca1ebcf0bbc04`.

**Evidence at this commit.**
- `git diff --stat 2107637d662ac70f38418c08e3892b77d5358c4e 772039bd172027af034d64befacca1ebcf0bbc04` over all eight `verified_paths` is empty.
- `relay_text_to_pubkey` is at `src/actors/client_coordinator_actor.rs:584`.
- `validate_beat_clock` and `validate_memory_route` are at `src/handlers/socket_flow_handler/session_relay.rs:106`
  and `:164`.

Activation stays `staged`. The side-by-side phase-error filming named in Verification has not been done.

**Lead review (2026-10-30).** `decision_status` is returned to `proposed`. This record reserves acceptance to the
owner, and the close-out does not take owner decisions on the owner's behalf. The implementation and verification
evidence above stands; ratification is a one-line owner action, listed in VisionFlow
`docs/registers/park-2026-10-30.md`.

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` removes the `requestSwarmTelemetry` arm from `socket_flow_handler/message_routing.rs`. The memory explorer's beat-clock and route relay is untouched. The decision holds unchanged.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `15acb9219`:
- `src/actors/client_coordinator_actor.rs` (`923feef34`, `30b1e8de2`, `ab05ee9d6`). The `filter_update` reply goes through the visibility gate; `ClientFilter` gains the neutral predicates and `server_remove`; `0x23` agent-action frames are encoded per client from the actions that client may see (`broadcast_agent_actions`, `:465`). No hunk touches the same-user relay. `relay_text_to_pubkey` (`:687-690` on, cited `:584-606` at the 2026-11-01 stamp; it moved down by the 106 lines added above it) and its test `relay_reaches_only_the_same_pubkeys_other_sessions` (`:1848`) are unchanged.
- `xr-client/scripts/beat_pulse.gd` (`75c94eeda`): the beat's haptic tick honours the System › Headset haptics switch (`_scene._haptics_on`). The beat clock's visual pulse and its clock handling are unchanged.

**Decision unaffected.** Re-run: `git diff 15acb9219..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-10 (`7a6adcc83`, ADR-2192)

Governed-path change: `src/actors/client_coordinator_actor.rs` applies the parsed `max_nodes`, records `considered_nodes`, and sends `filter_update_success` with counts after a filter recompute. Same-user relay is untouched. **Decision unaffected.**

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

`client_coordinator_actor.rs` recomputes every client's filter and sends its counts on each graph change, sends `filter_update_error` when the graph cannot be read, and maps `filter_update` through `apply_filter_update`. Same-user relay is untouched. **Decision unaffected.**

**Owner ruling (2026-11-16).** Accepted. The owner ratified this record in session on 16 November 2026; `decision_status` is `accepted`. Implementation and activation are unchanged by the ruling: activation stays `staged` until the run its review trigger names.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `01196ca74..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `client_coordinator_actor.rs`: each broadcast names its audience, and four text frames now go only to sessions that may read their source (ADR-2136).

The relay to the same user's other sessions is untouched, and its test passes. The decision holds.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `src/handlers/socket_flow_handler/message_routing.rs` (`33aeaec2a`): the five drag and pin arms became one. The `beatClock` and `memoryRoute` relay arm is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/handlers/socket_flow_handler/message_routing.rs`: drag and pin messages go through the same role check; the clock relay is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/handlers/socket_flow_handler/message_routing.rs`: two log lines record a size or a type instead of the frame. The relay is unchanged. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/handlers/socket_flow_handler/message_routing.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `fc5075037`:

- `src/actors/client_coordinator_actor.rs`: node sets, eviction, the `filter_update` answer, and the removal of the disconnected-client queue and voice relay. `relay_text_to_pubkey` is identical (compared with `origin/main` by diff) and `relay_reaches_only_the_same_pubkeys_other_sessions` passes. A client that stops reading is now closed after its stall timeout in more cases; like any closed session it then gets no relays.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `src/actors/client_coordinator_actor.rs`: the per-client node sets, now computed off the actor's thread, and the graph sent before its counts. `relay_text_to_pubkey` is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`77358b7fc`, unused headset functions removed)

`pulse.rs` loses the unused `mic_enabled` getter. The beat clock and the route relay are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`xr-client/rust/src/pulse.rs`: `77358b7fc` removes functions and signals that nothing called, here `mic_enabled`. The beat clock, the microphone gate and the relay are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`message_routing.rs`: frames that no earlier arm takes are offered to the user's room seat before they are logged as unknown. The two relays and their arms are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`beat_pulse.gd`: the beat's microphone pauses while the wearer holds the voice control, and starts again after. The relay, its clock and its limits are untouched. Beat audio still never leaves the headset; held speech does, under ADR-2262.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (818 passed, 3 ignored) and the GUT suite headless (900 passed, 3 pending, of 903). No headset was used.

## Re-verified 2026-12-24 (`1cec30460`, review of ADR-2262)

`beat_pulse.gd`: while the voice control has the microphone, turning the beat's on does not open it, and the beat takes the device back afterwards. The relay, its clock and its limits are untouched. Beat audio still never leaves the headset.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (820 passed, 3 ignored) and the GUT suite headless (921 tests, 3 pending; see ADR-2262 on failures under load). No headset was used.

## Re-verified 2026-12-24 (`26581b016`, one community search at a time)

A community search keeps its place until its thread ends, an unchanged graph is not searched again, and detection runs take turns (ADR-2061, amendment of 2026-12-24). What this record describes is as it was.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

`beat_pulse.gd`: Mute turns the beat's microphone off and keeps it off; unmuting does not turn it on. The relay, its clock and its limits are untouched. Beat audio still never leaves the headset.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`beat_pulse.gd`: when the beat's microphone stops, the device is switched off at once, unless hold to talk has it. The relay, its clock and its limits are untouched. Beat audio still never leaves the headset.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`a132c701d`, main taken in, tests wait for their reply)

Main with pins that follow their page (#117) is in, and two tests of the client coordinator wait for their reply. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`eec9d8291`, main taken in: numbers that stay, one search on the host)

Main with #120 and #121 is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7427bc7c9`, merge of the headset tidy-up with main)

The merge joins two sides that were each verified above. The only file outside the records that both changed is `docs/PROTOCOL-registry.md`, in separate rows; both sides' text is kept.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the files each side changed since `b40706b0b`.

## Re-verified 2026-12-24 (`34ec1e7d4`, re-verified after #125)

Main taken in after #125, which changes the headset client only.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

`beat_pulse.gd`: tells the panel in two arguments what it told in three, and comments name the new place. What is relayed, and to whom, is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`08b332c60`, Retries for node sets)

Pauses and counts only; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 15 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

20 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- beatClock and memoryRoute go to every other session with the sender's pubkey and to no other session (`src/handlers/socket_flow_handler/message_routing.rs:59-63`, `session_relay.rs`)
- A sender with no authenticated pubkey gets one error frame and nothing is relayed (`session_relay.rs:338-349`)
- beatClock validation: bpm 40-220, confidence 0-1, phaseAt finite and >= 0, source off/file/tap/spotify (`session_relay.rs:42-45`)
- memoryRoute validation: non-blank snapshotId up to 128, path up to 64 rows with any bad entry rejecting, sidecar filtered to 64, query cut to 120 characters, seq and sentAt finite and >= 0 (`session_relay.rs:164-206`)
- The rules are the headset parser's, and both suites read memory_route_cases.json (`xr-client/rust/src/memory_route.rs:516-560`, `session_relay.rs:593`)
- The raw frame is at most 16 KiB; the relayed frame is rebuilt from validated fields only and stamped with serverTime (`session_relay.rs:32`)
- With sentAt present, phaseAt is rebased onto the server clock (`session_relay.rs:125-137`)
- The JSON pong carries serverTime; the headset uses serverTime - (sent + rtt/2) from the minimum-RTT sample of the last eight (`src/handlers/socket_flow_handler/types.rs:178-191`, `crates/visionclaw-protocol/src/socket_flow_messages.rs:131-145`)
- At most one relay per 250 ms per session and per kind, with the newest held frame flushed at the end (`session_relay.rs:30`)
- The desktop sends beat changes plus a 2 s heartbeat while on, one off frame when it stops, and a live route every 10 s (`client/src/features/visualisation/memoryCloud/xrRelay.ts:44-46`, `memoryCloudInstance.ts:41`)
- Every route frame carries a fresh seq and sentAt; the headset orders by (sentAt, seq) (`xrRelay.ts`, `memory_route.rs:599-604`)
- The headset drops a relayed clock after 6.5 s of silence (`xr-client/rust/src/beat.rs:368`)
- SetClientId forwards an upgrade-time pubkey as AuthenticateClient (`src/handlers/socket_flow_handler/actor_messages.rs:14-31`, `http_handler.rs:126-128`)
- Amendment 2026-10-07: optional sidecarTotal and sidecarAgree, sent only when they describe the rows sent, relayed only as a consistent pair, never deciding whether the frame relays (`xrRelay.ts`, `session_relay.rs:206-214`)
- Consequences: under reduced motion nothing pulses; beat microphone audio is opt-in and never sent (`beat.rs:543-546`, `beat_pulse.gd:52`)

## Small repairs, 2026-12-26 at `6de248a30`

`src/actors/client_coordinator_actor.rs` changed in one place: at sign-in a log line said that the stored node filter was applied, which it is not and is not meant to be, because each client states its own. A comment says so now. The relay of `beatClock` and `memoryRoute`, its rate and its same-user rule are other code, unchanged. The clauses hold.
