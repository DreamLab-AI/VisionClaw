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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 15 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`6de248a30`, small repairs.** `src/actors/client_coordinator_actor.rs` changed in one place: at sign-in a log line said that the stored node filter was applied, which it is not and is not meant to be, because each client states its own. A comment says so now. The relay of `beatClock` and `memoryRoute`, its rate and its same-user rule are other code, unchanged. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-10-19, `b4a175412`.** `xr-client/rust/src/beat.rs` adds a provisional one-way offset (`ClockOffset::seed_provisional`, `:326`) that answers only until the first real ping lands and is then discarded (estate ER-26). The decision's rule is intact: the offset in use is still `serverTime − (sent + rtt/2)` from the minimum-RTT sample of the last eight (`WINDOW` 8, `:299`); the seed only stops a relayed frame with `rtt 0` from outranking every real ping.
- **2026-11-10, `01196ca74`.** **Owner ruling (2026-11-16).** Accepted. The owner ratified this record in session on 16 November 2026; `decision_status` is `accepted`. Implementation and activation are unchanged by the ruling: activation stays `staged` until the run its review trigger names.
- **2026-12-23, `1b3873f23`.** A client that stops reading is now closed after its stall timeout in more cases; like any closed session it then gets no relays.
- **2026-12-24, `1de00147b`.** `beat_pulse.gd`: the beat's microphone pauses while the wearer holds the voice control, and starts again after. The relay, its clock and its limits are untouched. Beat audio still never leaves the headset; held speech does, under ADR-2262.

**Earlier wording.** This entry replaced 38 sections on 2026-12-26; 20 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2134-relay-the-memory-explorer-beat-clock-and-route-to-the-same-users-sessions.md`; a pointer elsewhere in this record to a re-verification means that text.
