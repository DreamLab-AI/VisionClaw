---
title: XR Client Architecture
doc_id: VC-XR
version: 0.1.77
status: draft-for-ratification
verified_commit: 
changelog:
  - "0.1.77 (2026-12-31): Find > Questions: the questions about the selected page, and a wearer who loses the role keeps nothing of the list (ADR-2282, point 9, proposed). No invariant changed. Rust and headless GUT tests only, no headset."
  - "0.1.76 (2026-12-29): Find > Questions in a shared room: showing the open question and taking that back, what others show, and `room` in a verdict; the mark is larger, dark-rimmed and drawn over the titles (ADR-2282, points 5 and 7). No invariant changed. Rust and headless GUT tests only, no headset."
  - "0.1.75 (2026-12-29): Find > Questions: the server takes erasing and loading from the person's own key only, and a verdict of somebody who has lost the role closes the question (ADR-2281). No invariant changed. Rust tests only, no headset."
  - "0.1.74 (2026-12-29): the page Find > Questions and the mark of the open question (ADR-2282, proposed; there only where the server offers it, off by default). No invariant changed. Rust and headless GUT tests only, no headset."
  - "0.1.73 (2026-12-28): Layout › Arrange gains \"Rest when settled\", for everyone, and the physics line tells a layout that rests by itself from one that is switched off (ADR-2169 item 16). No invariant changed."
  - "0.1.72 (2026-12-28): the Godot 4.8 cutover paragraph no longer promises a return to 4.6.1 (ADR-2165). No invariant changed."
  - "0.1.71 (2026-12-28): the hierarchy-label row of the 2026-09-04 closeout says what the code has done since the ADR-2035 amendment. No rule changed."
  - "0.1.70 (2026-12-26): over a network without encryption no task for an agent is offered or asked for (ADR-2262, decision 11 as amended). The headset used to ask such a server about its last task, and the refusal turned Voice off. Rust and headless GUT evidence only."
  - "0.1.69 (2026-12-25): \"ask … to …\" proposes a task for an agent; it is sent only after Send or \"send it\", signed by the person's own signer. Agents' results in the forum are approved on the case card (ADR-2262, decisions 11 to 14, proposed). No invariant changed. Rust and headless GUT evidence only, no headset, no live forum, and no agent takes such tasks yet."
  - "0.1.68 (2026-12-25): the second of two presses counts from when the words that ask for it have been drawn (`second_press.gd`, one script for all four places), a teleport reaches as far as the room and never through its walls (ADR-2271), another server whose settings cannot be read gives the default room size, and a refused write says whether a key, a valid signature or a role is missing. No invariant changed. Rust and headless GUT evidence only, no headset."
  - "0.1.67 (2026-12-26): the questions that wait for the owner are listed, with their register ids. No rule changed."
  - "0.1.66 (2026-12-25): spoken replies (ADR-2262, proposed): what a spoken command did is said aloud to this wearer, by the operator's own speech service, never while the microphone is open. Invariant 10 gains that. Rust and headless GUT evidence only, no headset."
  - "0.1.65 (2026-12-25, allowed by the owner): hold to talk also works unencrypted with a server on a home network, judged by the address the connection reached, and says while Voice is on that others on the network could listen (ADR-2246 rule 5, ADR-2262 decision 3). There it signs only an answer to a challenge of that one connection (ADR-2075), which needs a server from the same day. No invariant changed. Local sockets, headless GUT and software-GL evidence only, no headset."
  - "0.1.64 (2026-12-25): the voice card says when the microphone gives far fewer frames than it states (ADR-2262). No invariant changed. Headless GUT and software-GL evidence with a stand-in microphone; no headset."
  - "0.1.63 (2026-12-25): every signed write of the headset names the hash of its body, which the server compares (ADR-2002, amended)."
  - "0.1.62 (2026-12-25): the size of the room one enters is a setting in metres, 6 to 66, 60 by default, set for everybody at the desk and for oneself in the headset (ADR-2271, proposed). Portals, rays, a held node, the grips' ends, names, flight and teleports follow it, and the edge of the view darkens in fast flight. Rust, headless GUT and software GL only; no headset run."
  - "0.1.61 (2026-12-25): the Agents page says when a source of agents has fallen silent, the Physics line says when the layout stands still for want of a graphics engine or after its errors, choosing the server already in use forgets nothing, and a sensor that never says worn again no longer keeps both grips off. No invariant changed. Headless GUT and software-GL evidence only, no headset; the server fields are on branches not yet merged."
  - "0.1.60 (2026-12-25): both grips turn and scale the view about the middle of its boxes at any size; the pivot left out the scale, which threw a scaled room metres away. Grips held through a change of space, a dark moment, or the headset losing focus or being taken off must open before they take anything again, and another server clears what was done to each room (ADR-2166, item 5). No invariant changed. Headless GUT evidence only, no headset."
  - "0.1.59 (2026-12-25): both grips, or two fists, move, turn and scale the room one is in again, as before 0.1.38. A room stays as it was left for the session, the ring is not touched, and Fit view puts the room back in the dark (ADR-2166, item 5). No invariant changed. Headless GUT and software-GL evidence only, no headset."
  - "0.1.58 (2026-12-24): the titles of nodes are chosen in Rust, a fade no longer packs every node anew, and slow chores take turns, so the longest physics step is shorter. Only the nearest five people and ten agents have their full shape, and 64 agents with 20 people, one speaking and eight agents faded, stay under 50 calls and 100 000 triangles, also with a query route, gaze cones and a memory's name on show, which the shipping check now measures (ADR-2268, decisions 10 and 14). A blocked agent's question stays until it goes on, and does not come back at another page after a silence (ADR-2266, decision 8), and its badge is never left out without being counted. A refused unpin leaves the pin before it known. Invariants untouched. Rust, headless GUT and software-GL evidence only, no headset."
  - "0.1.57 (2026-12-24): the headset names the page with a drag, a pin and an unpin (ADR-2169, item 13), as the desktop does. A pin set from the headset follows its page when the graph is loaded again under other numbers. A drag that the server refuses or ends opens the hand, and only a refusal that names a role reads as a missing role. No refusal ends a pin the headset knows of: the server gives the same reason for a page that has gone and while it is busy. Invariants untouched. Rust and headless GUT evidence only, no headset."
  - "0.1.56 (2026-12-24): the menus anew (ADR-2270, proposed): six places in plain words, Back, Fit view, Mute and Legend on every page, one look for a state, a node menu with fixed places, pins, the voice card clear of the panel, sizes in degrees. A bare hand gets the panel at 0.46 m. A settings file that does not mention Mute no longer starts the headset muted; only a damaged one does. When the connection is lost the agents go at once, like the people. Invariants 5 and 10 are reworded, not changed. Rust, headless GUT and software-GL evidence only, no headset."
  - "0.1.55 (2026-12-24): ADR-2266 and ADR-2268 are accepted; the 12 degrees of an agent's body are open until somebody has worn them. The scripts tell the engine only of the bodies and texts that changed. Hulls that the frame budget cut come back when there has been room for a while, and the panel says once that some or all are left out. Room marks have their person's own colour. Invariants untouched. Headless GUT and software-GL evidence only, no headset."
  - "0.1.54 (2026-12-24): an agent that says it is blocked stays so until its next action, and its badge and row come first (ADR-2266, decision 8). A settings file that does not say whether the headset is muted starts it muted, and is written so that it cannot be cut short. Hands and rays have their old colour back. A text keeps its old letters until its new ones are ready; accents, Greek and Cyrillic are prepared. Hulls turned on after the first second show: the frame budget used to grant as many as were on show, so none. A far node is one triangle, and the shipping check judges the allocator's own verdict and keeps four calls free (ADR-2268). Invariants untouched. Rust, headless GUT and software-GL evidence only, no headset."
  - "0.1.53 (2026-12-24): people and agents are drawn a part at a time, so a crowd costs no more calls than a few; an agent near the wearer gets smaller, and agents' badges make room for one another (ADR-2268, proposed). Invariants untouched. Headless GUT and software-GL evidence only, no headset."
  - "0.1.52 (2026-12-24): an agent known only by its actions and silent for a minute is shown as silent, with the time, and no longer as at work (ADR-2266). Invariants untouched. Rust and headless GUT evidence only, no headset."
  - "0.1.51 (2026-12-24): review of 0.1.49 and 0.1.50: a letter the batch lacks no longer goes missing, texts keep their order as the wearer walks, hands and rays are one draw call, and the shipping check holds a scene in use to the budget. Links lose at most a quarter of their strength as they breathe, and nothing under Reduced motion. An agent known only by its actions stays while it waits (ADR-2266). A damaged settings file starts muted. Community 0 means none and nothing else. Invariants untouched. Rust, headless GUT and software-GL evidence only, no headset."
  - "0.1.50 (2026-12-24): Mute works: while it is on nothing in the headset opens the microphone, and it is kept between sessions (ADR-2262). A badge, name or node label stops growing near the wearer. Invariant 10 gains Mute. Headless GUT and software-GL evidence only, no headset."
  - "0.1.49 (2026-12-24): an agent nothing names for a minute leaves the headset (ADR-2266, proposed); labels, badges and names are one draw call; `perf/shipping_scene.gd` holds the real scene to the budget. Invariants untouched. Rust, headless GUT and software-GL evidence only, no headset."
  - "0.1.48 (2026-12-24): room sign-in (ADR-2264, proposed): the headset signs a NIP-98 event for the address it dialled, the room and the challenge; a server that cannot take one is sent nothing. No headset evidence."
  - "0.1.47 (2026-12-24): hold to talk (ADR-2262, proposed): a fixed set of spoken navigation commands, recognised by the operator's own service through `/ws/speech`. Invariant 10 now names two uses of the microphone. Rust, headless GUT and software-GL evidence only, no headset."
  - "0.1.46 (2026-12-24): review of the guards (ADR-2263, proposed): hands and rays show in front of the panel; hover, select, node menu and drag pick one node; a decision needs a card in view and settled; quick presses never make the second press; taking the headset off lets go. Invariants untouched. Rust, headless GUT and software-GL evidence only, no headset."
  - "0.1.45 (2026-12-24): hand and controller guards (ADR-2263, proposed): a controller without tracking presses and holds nothing; a click selects without dragging; another person's hold is left to them; a hold ends before the graph moves or hides under it; Reset Layout and Unpin All take two presses; no node covers the panel, the node menu or the hand hint. Invariants untouched. Headless GUT only, no headset."
  - "0.1.44 (2026-12-24): people at desks (ADR-2260, proposed): what the others hold or have selected is marked in the graph, the Session page names who is at a desk, and the headset tells the room what its user points at. Invariants untouched. Rust and headless GUT evidence only, no headset."
  - "0.1.43 (2026-12-23, amended after review): reaching a server from inside the headset (ADR-2246, proposed): wss/https with trust on first use, the connection panel, the approval message, the room behind the graph (needs the OpenXR Vendors plugin on a Quest), thumbstick turn and teleport. Transport says what is encrypted. Invariants untouched. Local TLS servers, headless GUT and software-GL evidence only: no headset, no APK."
  - "0.1.42 (2026-12-23): bare hands on the Quest (ADR-2242, proposed): new section; the Quest divergence note now says what builds. A standalone headset has its own settings file and key. Invariants untouched. Rust unit, headless GUT and software-GL evidence only: no headset, no APK."
  - "0.1.41 (2026-12-23): how other people look, and where they begin (ADR-2239): head with a visor, a body hung from the head, a colour and marking from the key, one-line badge, starting spots. No invariant changed. Headless GUT and software-GL evidence only, no headset."
  - "0.1.40 (2026-12-23): people in the same room (ADR-2236, ADR-2237): the headset sends its pose; one room frame; peers at life size under PeersRoot; the badge says who checked a key; close reasons shown. Invariant 6 now says that presence needs a key with a role; Invariant 11 added. Headless GUT and software-GL evidence only, no headset."
  - "0.1.39 (2026-12-23): line citations refreshed on the merged tree; no rule changed. Only the citations by symbol name were rechecked; other line numbers here may be older."
  - "0.1.38 (2026-12-23): one press state per hand with one owner until release (ADR-2033 note); node size per volume; labels for every visible volume, clear of their nodes; node menu, hover and teleport in every box; HUD summon and arrival cue; no two-hand turn inside a room; reduced-motion teleport cut; brighter memory cloud; grey for community id 0 (none, or the first one found). Headless GUT and software-GL evidence only, no headset."
  - "0.1.37 (2026-12-22): Approve and Deny in the case panel take a second press on the same button within 6 seconds (ADR-2033 note). Headless GUT evidence only, no headset."
  - "0.1.36 (2026-12-21): Invariant 4 holds for every ray-driven button (ADR-2033): the radial menu and the five buttons HUD.tscn declares fire on press; the hand that clicks the menu stays claimed until its trigger is released. Headless GUT evidence only, no headset."
  - "0.1.35 (2026-11-06): headset receipt for the overview-first client (ADR-2188): live on the HP at 88-90 fps with all three volumes (knowledge 84, ontology 9,604, Codescape 4,817 nodes), OpenXR focused, zero script/shader/heartbeat/reconnect errors over 15 minutes, on main 809a859aa. ADR-2188 activation is now active."
  - "0.1.34 (2026-11-06): live HP launch: graph and presence stay on the backend :4000 directly; Codescape is reached through `XR_CODESCAPE_WS=ws://<backend-direct>:3001` (nginx routes `/codescape/` only on :3001; the client appends `/codescape`, graph_scene.gd `_cs_base`). `~/restart-xr.sh` now defaults to that, to the per-commit snapshot `~/mce-xr/vc-<sha>/xr-client` and to Godot 4.8-beta2. nginx :3001 now upgrades `/ws/presence` too (verified 101), so the earlier 'does not proxy presence' note is retired. Legacy HP trees (`~/mce-xr/live`, `godot48`, older `vc-*`) were removed; the cited test reports are in `~/mce-xr/evidence-archive-2026-11-06.tar.gz`."
  - "0.1.33 (2026-11-06): ADR-2189 XR side built (headless GUT evidence only, no headset). The HUD tab bar is the seven sections of `data/ia.json` (the desktop's generated file, merged from feat/gv-menus dadcc5aa2) plus Fit, Legend and Explore; a rail picks a section's pages (two levels). The Graph tab is split across Layers, Encode and Look; the splat controls move to Layers; a System › Headset page adds dwell, haptics and Low-cost visuals; Encode › Labels adds the label budget and label text size; Fit restores the arrangement after a two-hand turn or scale; Edges ± now sets the share of each volume's edges; view preferences (including Reduce motion, Low-cost visuals and colour mode) persist in `xr_prefs.cfg`. The HUD type filter stays population scoping (removes), per ADR-2189 §5. Supersedes the 'XR side not built' note of feat/gv-menus' 0.1.32. HUD structure section amended; Invariants and verified_commit untouched."
  - "0.1.32 (2026-11-06): ADR-2188 D1-D5 (partial; headless GUT and Rust unit evidence only, no GL render, no headset). Overview tier: pixel-floored impostors, screen-width length-faded ribbons, the dropped-edge readout in the HUD header, a per-slot highlight mask in Rust under which the received nodeFilter greys out instead of removing (the type filter stays population scoping and removes, ADR-2189 §5), emphasis by colour, size and outline (no bloom), and a priority-ranked label budget of 8 + 4 pinned. New section 'Overview-first rendering (ADR-2188)'; the Desktop-parity filter sentence is amended. Invariants and verified_commit untouched."
  - "0.1.31 (2026-11-05): ADR-2178 (proposed, partial, staged): the merged splat space. A staged splat asset (manifest `stage {metresPerUnit, focus}`) can be entered at viewer scale with the ontology volume hanging between the start and the focus; the other volumes hide. Layout page Merge button and scale steps (`xr.merged_splat_scale`). New section only; Current State, Invariants and verified_commit untouched."
  - "0.1.30 (2026-11-04): ADR-2170 HUD amendment: a Splat on/off toggle in the Session volume row (stored in `xr.splat_scene`, which outranks `XR_SPLATS`; the first press builds the volume live); the Layout page's Splat Scene group shows whenever the scene is on, with a loading or failure line until a variant lands. Headless GUT only."
  - "0.1.29 (2026-11-04): ADR-2170 accepted (partial, staged; unit and headless-GUT evidence, no GPU render): splat volume, CPU-sorted quad layer and the separate splat account built; the owner accepted Decision 7, amending ADR-2167 and the PRD-008 triangle budget for splat scenes. Off unless `XR_SPLATS=1`. Served format SPZ v3. Splat section only; Current State, Invariants and verified_commit untouched."
  - "0.1.28 (2026-11-01): a finished agent eases out to the edge of the scene in 30 s and holds there, the desktop's rule (ADR-2135 one done rule; ADR-2109 amended). The park beat is deleted: no `PH_PARK`, `PH_COMPLETE` or park event. A lapsed work record relaxes onto the rest slot. The edge is the knowledge volume's `bounds` diagonal (`SpatialVolume.edge_radius`). No invariant changed."
  - "0.1.27 (2026-11-01): cross-volume link ends are resolved and packed in Rust (`pack_links`), through the same fold-aware `drawn_position_of` the edge pack uses; `link_layer.gd` no longer reads positions or builds instances (ADR-2164 D8 amended). `RenderStore::position_of` and the gdext `node_position` answer with the drawn (fold-aware) position. No invariant changed."
  - "0.1.26 (2026-11-01): ADR-2170 (proposed, none, inactive; source evidence only): Gaussian splat scenes as their own volume; a Compatibility-safe CPU-sorted quad layer with a separate splat account (owner decision pending). New proposed section only; Current State, Invariants and verified_commit untouched. Version skips 0.1.25, which xr/grab-client (ADR-2168) uses."
  - "0.1.25 (2026-11-01): ADR-2172 (partial, inactive, headless-GUT evidence only): a node can be grabbed with either hand, up to two at once, in any VisionClaw volume (knowledge or ontology), in the ring and inside an entered room; Codescape still refuses (E9); a portal never grabs; a drag release is no longer recorded for Unpin All (so the Unpin All count and the fold's `?pinned=` stay empty until a client-side Pin exists); a held node never refits its own volume (R15 F1); the gold-edge breathe is 36 s at depth 0.8 and swells brightness as well as alpha (its true trough is about 0.04 of peak). Volumes section only; Current State, Invariants and verified_commit untouched."
  - "0.1.24 (2026-10-31): ADR-2166 (partial, inactive, headless-GUT evidence only): a volume can be entered (room-scale bounds, centred on the user) and the others become portals on a ring outside it, with a one-draw-call membrane; Enter/Leave on the HUD; reduced-motion dim-and-snap, 0.5 s ease otherwise for Enter and for re-laying the portals (Leave and swap always dim); refused while the native arm is active. Volumes section only; Current State, Invariants and verified_commit untouched."
  - "0.1.23 (2026-10-30): Godot 4.8-beta2 target (ADR-2165). The unchanged gdext library (godot 0.2.4, API 4.3) loads under 4.8.beta2.official.cafc17a19; headless load and GUT match 4.6.1 exactly (33/33 scripts, 257/257 tests); desktop GL (XR off) fixture is pixel-identical and the benchmark about 2.6 % slower; no API break in our code (PR #116424 only breaks XRInterfaceExtension implementations, which we have none of). Invariant 1 gains an explicit clause that an engine minor-version bump re-opens it (renderer rule itself unchanged); its 4.8 on-headset re-test is recorded under Engine and renderer and is partial (FOCUSED at 90 FPS with the graph visible in the left eye; the second eye awaits the operator). Hard cutover by operator decision: the live headset client runs 4.8-beta2, and 4.6.1 stays installed as the rollback."
  - "0.1.22 (2026-10-30): ADR-2158 and ADR-2159 accepted by the operator for implementation (not built); ADR-2164 added (code-to-concept links from explicit `@ontology` annotations, joined in the client). The Proposed section becomes Being implemented: native container arm (one main container wraps the emulated arrangement, off by default, Android only, falls back, unverified), `xr.cross_volume_links` on in debug builds and off in release, E3 open items settled as defaults, link-layer budget. Current State, Invariants, Godot version facts and verified_commit untouched. Drafted against 00669b7a2."
  - "0.1.21 (2026-10-30): PROPOSED only, nothing implemented. ADR-2158 and ADR-2159 add a Proposed section (spatial volumes, one backend connection per content source); the LiveKit gap now points at ADR-2160. Audit round 2: fit rule is min bounds/content ratio, frames belong to the home, connections are per (node, dataspace); `BackendCaps` is UX only (read-only is enforced by the server, ADR-2161). Current State, Invariants and verified_commit untouched. Drafted against e74bcddc7."
  - "0.1.20 (2026-10-08): the animated walk has its own scale in the headset (operator: at the 0.1 line factor the walk vanished in the VIVE). Comet head, glow and tail, the segment drawing in behind the trace head and a bead popping in draw at XR_WALK_THICKNESS_SCALE 1.0 / XR_WALK_GLOW_SCALE 0.5 (comet head at least COMET_MIN_DEG 0.5° at COMET_VIEW_M 15 m) and settle to the 0.1 line factor over WALK_SETTLE_S 0.8 s after convergence. A headset query (preset or typed) always replays the walk, even on the same hits; only the desktop's 10 s repeat keeps the trace. Reduced motion: a static thin route. Triangle budget and draw calls unchanged. No invariant changed."
  - "0.1.19 (2026-10-08): server sample 30 000 (ADR-2133 amendment). The frame budget still caps the cloud at 8 000 sprites; a 30 000 snapshot draws 8 000 (namespace-stratified, route and hit rows pinned) and the HUD Memory button reads 'Memory: <drawn> of <sampled>' whenever it draws fewer. Triangle budget unchanged. No invariant changed."
  - "0.1.18 (2026-10-08): memory body at half its clear distance (ADR-2135 amendment, MEMORY_DISTANCE_FACTOR 0.5; the ×10 cloud now encloses both graphs) and the headset route lines at a tenth of the desktop thickness and brightness (XR_ROUTE_THICKNESS_SCALE, XR_ROUTE_GLOW_SCALE 0.1; rings and hit marks keep the desktop size). Operator decision. Triangle budget unchanged. No invariant changed."
  - "0.1.17 (2026-10-08): always separate, memory ×10, typed search (ADR-2135 amendment, ADR-2136). The separation slider is gone from the HUD Layout page and the desktop (separation_control.gd deleted); the triangle is permanent at the fixed SEPARATION 190 derived from the live graph radii. The memory cloud is MEMORY_BODY_SCALE 10 graphs wide on the memory vertex's ray, clear of both graphs (TriangleFrame::memory_centre); route tubes, beads and rings grow with it (cloud-local), guide dots grow to half the answer ring at the far end, the hover label, its lift and its reach ×10. Memory Search gains a press-fire on-screen keyboard (onscreen_keyboard.gd, in place of the lists, ≤ 532 px); a typed query searches globally. The query response carries query.position (the snapshot's PCA basis), and the headset route runs query point → sidecar top-k in rank order with the answer ring on the top hit. Triangle budget unchanged (scale is free). No invariant changed."
  - "0.1.16 (2026-10-07): HUD Graph Separation control (ADR-2135 in the headset) — Sep −/slider/value/Sep + share the Layout Mode row (page stays 529 px); separation_control.gd writes graphSeparationX through the physics PUT at ≤ 4 Hz while dragging plus a final write on release; read-back moves the slider. Memory search from the headset — Query page Graph Query / Memory Search modes; presets POST /api/memory-cloud/query (NIP-98) and draw a sidecar top-k route (sampled hits in rank order, labelled as such) through the same MemoryRoute gate; a hit press retargets the guide cue; shared query-response fixture pins the headset parser to the server's wire types; benchmark route_source=query. No invariant changed."
  - "0.1.15 (2026-10-07): ADR-2135 separated layout — Graph Separation opens a ground-plane triangle (knowledge −60°, ontology +60°, memory 180°; R = 2/√3 × separation) from the shared visionclaw-tri-layout crate; the cloud folds the graph bounds and takes the memory vertex (graph_robust_bounds(separation), CloudFrame.set_separation, physics read-back of graphSeparationX); work agents rest at the centroid plus their activity drift (render-store DriftField fed by 0x23 and memory_flash agentId; the choreography stays the single pose writer). No invariant changed."
  - "0.1.14 (2026-10-07): intermittent CPU gate root-caused and fixed. The cause was cross-L3-domain migration of the main thread on HP's multi-L3 CPU (~8x on-CPU spikes for two frames), not the first build. The benchmark pins its main thread to its L3 domain, and the first plan build is gated on its own limits (pack 12 ms, LOD 33 ms) instead of being dropped silently. No invariant changed."
  - "0.1.13 (2026-10-07): held things above the route — wand aim rays at HELD_RENDER_PRIORITY 15 in the transparent pass (depth test kept), radial menu with the HUD at 20; ADR review finding (conflicting depth cue). No invariant changed."
  - "0.1.12 (2026-10-07): desktop memory-explorer parity — cloud framed on the live graph (cloud_frame.rs port of cloudFrame.ts/robustBounds.ts, 1 Hz read, 0.8 s glide); route drawn without depth test below the HUD; framing cue instead of a camera move (ADR-2107); honest sidecar agreement line in the HUD Memory row (sidecarTotal/sidecarAgree on memoryRoute); 10 s route repeats no longer replay the trace; TUBE_R/RING_R re-synced. No invariant changed."
  - "0.1.11 (2026-10-07): pack timing gate on thread CPU time (wall reported beside it; holds at load average 38); GUT 9.6.1 (the Godot 4.6 line) vendored with a CI guard against parse errors and skipped scripts; live FrameBudget pass on the final interface (burst pool, 5 % reserve, 2 s peak of measured other_tris)."
  - "0.1.10 (2026-10-07): per-frame pack plans (13k/20k pack 0.5 ms, zero steady-state allocations, far ribbons half per frame), benchmark asserts pack_ms/lod_build_ms p99; live GraphScene runs the FrameBudget pass (measured other_tris) and both packs every frame; attention heat moved to live_tint."
  - "0.1.9 (2026-10-07): FrameBudget allocator (rust/src/frame_budget.rs) shared by the graph LOD tiers, memory cloud, route and burst pool; one-triangle sprites and bead discs; 5 % variance reserve; row emphasis for memory_flash on cloud sprites"
  - "0.1.8 (2026-10-07): halo next_pass replaced by a quad layer, edge LOD (near cylinders, far ribbons), gem cap 80; all benchmark runs incl. 20k edges under budget; instance-colour divergence corrected by measurement; avatar rotation drift fixed. No invariant changed."
  - "0.1.7 (2026-10-07): beat clock (relayed desktop clock, tap tempo, opt-in mic), memory_flash bursts, attention heat and desktop beam action encoding (ADR-2134); Swarm-roster teleport routed; Invariant 10 (mic opt-in, never recorded)"
  - "0.1.6 (2026-10-07): live memory cloud and relayed query route in the headset (ADR-2133 client side, XR WP6/WP7); memoryRoute text frame; memory layers held to the 16k triangle headroom the node LOD leaves"
  - "0.1.5 (2026-10-07): node-mesh LOD (gem tier capped at 96, 2-triangle impostors beyond) brings the benchmark under the PRD-008 triangle budget at 1k and 13k nodes; dev profile optimised because the editor/headset run loads target/debug; GUT 9.7.1 vendored, CI on Godot 4.6.1. No invariant changed."
  - "0.1.4 (2026-10-07): desktop parity — domain palette (default) with community toggle, inbound settingsUpdated/filter/graphUpdated sync incl. physics read-back, cluster hulls as one ArrayMesh; project.godot comment corrected; benchmark triangle-budget divergence recorded. No invariant changed."
  - "0.1.3 (2026-10-02): DAG ranks keyed on subClassOf provenance, not the hierarchical label; domain-root spokes relabelled domain_member (ADR-2035 amendment, N-14)"
  - "0.1.2 (2026-09-06): Remediation — 2026-09-05 section: Wave 3 ADRs (2094–2101, 2061, 2071, 2085; proposed 2102–2105) and the ledger/diagram re-verification landed in 2cf222406 — re-verified at "
  - "0.1.1: flag self-contradictory docstring on is_directed_hierarchy_relation (excludes vs accepts 'hierarchical')"
sources:
  - xr-client/project.godot
  - xr-client/scripts/xr_boot.gd
  - xr-client/scripts/hud.gd
  - xr-client/scripts/hud_ia.gd
  - xr-client/scripts/hud_widgets.gd
  - xr-client/scripts/hud_state_button.gd
  - xr-client/scripts/node_menu.gd
  - xr-client/scripts/radial_menu.gd
  - xr-client/scripts/back_history.gd
  - xr-client/scripts/onscreen_keyboard.gd
  - xr-client/scripts/memory_search.gd
  - xr-client/rust/src/memory_query.rs
  - xr-client/scripts/graph_scene.gd
  - xr-client/rust/src/render_store.rs
  - xr-client/rust/src/domain_palette.rs
  - xr-client/rust/src/settings_sync.rs
  - xr-client/rust/src/hulls.rs
  - xr-client/scripts/graph_parity.gd
  - xr-client/materials/cluster_hull.gdshader
  - xr-client/rust/src/lod.rs
  - xr-client/scripts/node_lod.gd
  - xr-client/scripts/overview_lod.gd
  - xr-client/scripts/label_budget.gd
  - xr-client/scripts/highlight_writer.gd
  - xr-client/rust/src/highlight.rs
  - xr-client/materials/node_impostor.gdshader
  - xr-client/materials/node_halo_quad.gdshader
  - xr-client/materials/edge_ribbon.gdshader
  - xr-client/materials/edge_flow_common.gdshaderinc
  - xr-client/perf/benchmark.gd
  - xr-client/rust/src/render_store_pack.rs
  - xr-client/scripts/frame_budget_pass.gd
  - xr-client/rust/src/beat.rs
  - xr-client/rust/src/semantic.rs
  - xr-client/rust/src/attention.rs
  - xr-client/scripts/beat_pulse.gd
  - xr-client/scripts/memory_bursts.gd
  - xr-client/rust/src/webrtc_audio.rs
  - xr-client/rust/src/memory_cloud.rs
  - xr-client/rust/src/memory_route.rs
  - xr-client/rust/src/cloud_frame.rs
  - crates/visionclaw-tri-layout/src/lib.rs
  - crates/visionclaw-tri-layout/src/drift.rs
  - src/actors/gpu/display_projection.rs
  - xr-client/scripts/beat_pulse.gd
  - xr-client/scripts/memory_cloud_layer.gd
  - xr-client/README.md
  - src/handlers/layout_handler.rs
  - src/actors/gpu/force_compute_actor.rs
  - docs/gap-close-evidence/P2-vive-closeout-2026-08-20.md
date: 2026-08-31
---

# XR Client Architecture (VC-XR)

The [2026-11-02 external-review reconciliation](reference/external-review-2026-11-02.md)
records scoped source gaps in release upgrade, post-release acceptance, topology
grab invalidation, portal rearm scale and link provenance/budget claims. It adds
no headset or stereo activation evidence; existing acceptance boundaries stand.

Update 2026-11-05: the source gaps named there (signed release upgrade, post-release acceptance, topology grab invalidation, portal rearm scale, link provenance and the total instance budget) are repaired by `6b811f7a1`; see [external-fixes-2026-11-03](reference/external-fixes-2026-11-03.md). Headset, stereo and comfort gates are unchanged.

## Purpose
The immersive client that renders the VisionClaw knowledge graph in a headset: a
Godot + OpenXR front-end whose hot path is a godot-rust (gdext) crate. This
document is the living ground truth for how it renders, connects, authenticates
and lays out — code wins over legacy ADR/PRD prose.

## Current State

### Engine, renderer, and the multiview constraint (INVARIANT)
The project is authored against Godot 4.3 (`xr-client/project.godot:12`,
`config/features=PackedStringArray("4.3", "Forward Mobile")`) but the only
build that has ever rendered on a headset is **Godot 4.6.1-stable running the
Compatibility (OpenGL 3) renderer** (README "Version note" and VIVE bring-up
2026-08-22). Do not read the 4.3 string as the runtime.

**Godot 4.8-beta2 target (ADR-2165, 2026-10-30).** The client targets
`4.8.beta2.official.cafc17a19` (HP `~/godot48b2/`). **Single engine since
2026-11-10** (operator decision: splats and spatial zones need 4.8, and it runs
well on the headset): `scripts/xr-gate.sh`, headless runs and the XR CI workflow
target exactly 4.8-beta2; 4.6.1 is no longer a rollback or a comparison baseline,
and the 4.6.1 figures below are history. Evidence on HP, in `~/mce-xr/godot48/xr-client/tests/report/{base461,b48}`:
the unchanged gdext crate (`godot` 0.2.4) initialises with `API
v4.3.stable.official, runtime v4.8.beta2.official`; `--headless --quit` logs the
same errors as 4.6.1 plus a benign GameMode-daemon warning; GUT is 33/33
scripts, 257/257 tests, 1936 asserts on both engines, with an identical
warning/error histogram. No gdext crate bump: crates.io `godot` 0.5.5 (latest)
tops out at `api-4-7`. PR #116424 (multi-layer projection camera) deprecates
`XRInterface.get_transform_for_view`/`get_projection_for_view`, which only
breaks `XRInterfaceExtension` implementations; the client uses the built-in
`OpenXRInterface` and `XRCamera3D` and overrides neither (static check). The PR
also samples the XR camera pose earlier in the frame and moves per-view
projections out of the renderer into `camera_set_projections`, so it touches the
Compatibility multiview path: **Invariant 1 re-opens for 4.8**. Its on-headset
re-test is the gate below. By the operator's decision this is a hard cutover: the
live headset client runs 4.8-beta2. 4.6.1-stable was first kept as a rollback; since
2026-11-10 it is neither a rollback nor a comparison baseline (ADR-2165, decision 2).

Desktop GL, XR off, same host (`tests/report/ab/`): `tests/spatial_visual_fixture.tscn`
renders identically on both engines (about 3 of 1.08 M pixels differ, 0 at 3 % fuzz,
PSNR 77 dB). `perf/run_benchmark.gd` at 13 164 nodes, alternating engines,
gives mean 424 FPS on 4.8 against 436 FPS on 4.6.1 (p50 2.35 against 2.28 ms,
about 2.6 % slower). Draw calls (34) and triangles (94 574) are identical, and
every budget passes. This is not stereo evidence.

**Invariant 1 re-test on 4.8-beta2: PARTIAL (2026-10-30); the second eye awaits the operator.**
4.8-beta2 is now the live headset client (HP pid 793085, `~/mce-xr/godot48`, same
environment as the 4.6.1 session it replaced). The session reaches FOCUSED at a
steady 90 FPS / 11.11 mspf, the same as 4.6.1. The graph streams in (4574 nodes,
7885 edges), and the left-eye desktop mirror shows it, with the HUD, under
Compatibility. The right eye (the known failure: a blank second eye) still needs
someone in the HMD. SteamVR was in standby, which throttles any app to about 5 FPS,
on both engines. New in 4.8: one `use_xr`/non-XRCamera3D warning and one GLES3
`view_count` mismatch error at the XRBoot→GraphScene switch, which drops one
frame. Rollback: the exact 4.6.1 command in `~/mce-xr/live/xr-client` (ADR-2165).

`renderer/rendering_method="gl_compatibility"` is set for desktop
(`project.godot:48`) and this is **load-bearing, not a preference**: the
RenderingDevice / Vulkan multiview tonemapper is broken on SteamVR + Linux +
NVIDIA and fails stereo submission; Compatibility is the only renderer that
submits both eyes (README render-constraints table, line 119). Consequences that
travel with it and must not be silently "upgraded":
- **Glow / bloom OFF** in `WorldEnvironment` — glow post-process blanks the
  second eye under Compat multiview (README line 120). MSAA is off
  (`project.godot:51 anti_aliasing/quality/msaa_3d=0`), `hdr_2d=false`.
- **NVIDIA 580 open driver pinned** (`nvidia-580xx-open-dkms`); the 610 driver
  fails to render the GL multiview second eye (README line 121).
- **Native X11** (`--display-driver x11`); Wayland was never brought up.
Physics tick is pinned to 90 Hz (`project.godot:43`). OpenXR is enabled with the
HTC Vive action map (`project.godot:56-57`, `openxr_action_map.tres`).

### Scene graph and boot
`XRBoot.tscn` → `xr_boot.gd` initialises the OpenXR interface, sets
`get_viewport().use_xr = true`, probes capabilities, then defers the scene swap
to idle (`xr_boot.gd:53-61`) — a synchronous `change_scene_to_packed()` trips
"Parent node is busy adding/removing children" while the OpenXR vendor addon is
still adding XR nodes. Capability probing is defensive: eye-gaze is only
*queried*, never blindly bound, because enabling the
`XR_EXT_eye_gaze_interaction` action-map binding on a device that lacks it trips
the action-map error (`xr_boot.gd:40-50`). Quest 3 returns false there;
head-gaze stays primary. `GraphScene.tscn` → `graph_scene.gd` (4059 lines) is the
runtime: it holds the `GraphRoot/NodesMulti`, `GraphRoot/EdgesMulti` and
`GraphRoot/AgentMulti` MultiMeshInstance3D nodes (`graph_scene.gd:428-438`).

### Agent embodiment (ADR-2109)
Two layers, deliberately separate (ADR-140 D5). The **work layer** is every id
in the Rust agent registry (fed by `0x23 AGENT_ACTION` frames): embodied at
~4 Hz by `_reconcile_embodiment` with the `AgentAvatar` template under the
unit-scale `AgentsRoot` (never under `GraphRoot`, so avatars keep physical size
while the graph is fitted). Exactly one writer owns a work-layer avatar's
position and alpha: `scripts/agent_choreography.gd` (materialise at a rim slot →
travel at ~0.32 m/s → work 0.32 m off the node → explicit done → ease out to the
scene edge in 30 s at 0.3 alpha and hold (stopping at the 1 m head-exclusion sphere if the
head is on its way) → re-task; a lapsed work record relaxes onto
the rest slot instead). An agent no frame has named for a minute, at work or done, leaves the
registry and despawns; the server names every agent every 5 s, one it knows only by its actions
for half an hour after the last of them (ADR-2266). After a minute without one it shows as silent, not as
at work: it stays at its node and holds still, and its badge says "no word for 12 min", after an hour "no word for over an hour". One that said it is blocked stays amber until its next action, however long that takes; its badge is given room before the others and its row in the Agents list stands first. The done run is the desktop's rule, one definition in ADR-2135:
radius r0 + (edge − r0)·easeOutCubic(elapsed / 30 s) from the volume origin, with
`SpatialVolume.edge_radius` (half the knowledge volume's smallest `bounds` extent, world
metres) as the edge; `tests/unit/test_agent_edge_run.gd` pins its 30 s to the desktop's. The body is a faceted 0.14 m core inside a
procedural role frame (`scripts/agent_role.gd`: Architect cage, Analyst ring,
Coder chevrons, Reviewer diamond, Tester fins, Optimizer hoops, generic hoop;
role inferred from name then task) with a 0.09 m pointer cone aimed at the
target and a world-size badge "AR  Name" whose task caption shows only while
announcing or selected. The body fills at most 12 degrees of the view, so nearer than 2 m it is drawn smaller,
and no badge lies on another: the one pointed at, looked at or selected comes first, then the nearest,
and the rest move up, are cut to the name or are left out and counted ("+2") (`scripts/badge_room.gd`,
ADR-2268). Work cues — the beam (`AgentMulti`, origin synchronised
to the body via `set_agent_anchors`), a pulsing node ring, hand-off packet beads
along the real edge, an arrival flash and a completion burst
(`scripts/agent_effects.gd` under `AgentEffectsRoot`) — follow the registry. The **conversation layer** (`spawn_agent`, did:nostr keyed) is the
only thing the proxemics arc places. **The agents demo** is produced once, on the server (ADR-2142): a director sends ordinary
`0x23` frames (wire ids `0x80000000|0xD001..0xD006`) to every connected client, which `ingest()`
treats as any agent action. The scene has no demo branch, and the synthetic agents play as real
ones: nothing in the frames says demo. The HUD's Start/Stop Agent Demo button only asks
`POST /api/agents/demo` for the opposite of the server's state, and the button follows the
server's state (polled every 4 s while the graph is connected, as physics and settlement are), so a demo started from the desktop shows as running here and
either client can stop it. While the list of agents is open, `GET /api/bots/data` is read every 10 s for its
`sourceSilent` alone: the frames go on naming the agents of a source that has stopped answering, so an
amber line under the list says so in the desktop's words (`describe_silence`, `graph_parity.gd`). The Physics line
names a missing graphics engine (`engineMissing`) and one that stopped after errors (`engineFailed`) where it
used to say "paused". A server without these fields reads as before. When the demo stops, `retire_agents` removes exactly the six reserved
ids at once. Reduced motion (comfort default) turns travel into fade/relocate/fade.

### Memory activity, attention heat and the beat clock (ADR-2134)
These are ports of desktop behaviour, pinned to it by
`xr-client/rust/tests/fixtures/desktop_parity.json`. The desktop's own functions write that file
(`client/.../__tests__/xrParityFixtures.test.ts`), and the Rust tests read the same file. They
also parse the TS source tables and the beam shader uniforms.
- **Beam action encoding** (`semantic.rs`): work beams take the desktop's per-action colour and
  taper (`semanticEncoding.ts`). `INSTANCE_CUSTOM` holds r = action code, g/b = target/agent
  radius and a = status, so the stride stays 16. Blocked beams are pulled toward amber, slowed
  and dimmed.
- **memory_flash bursts** (`memory_bursts.gd` under `AgentEffectsRoot`): colour, size,
  lifetime, implode motion and ring count follow the verb, with the namespace hue jitter
  computed in three.js linear space. The triangle budget decides how they are drawn:
  - **Memory cloud shown and loaded.** The scene is at ~99.6k of 100k triangles (xr-cloud,
    13k nodes), so a flash adds **no geometry**. `resolve_flash` names the cloud rows (desktop
    rule; an unmatched flash draws nothing), and `set_row_emphasis` restyles those sprites
    with the desktop tint, a brightness envelope (1–2.5×) and a size envelope (1–2×, held at
    1 under reduced motion). At most 64 rows are live at once.
  - **No cloud on screen.** One pooled ring MultiMesh of ≤ 64 slots draws the rings (≤ 4,096
    triangles, one draw call), recycling the oldest slot, on a hashed 0.45 m shell around the
    graph centre. Reduced motion holds the ring size and only fades it.
- **Attention heat** (`attention.rs`, render store): every applied `0x23` action touches its
  target. The heat has a 20 s half-life, saturation 1.5 and 512 entries, and brightens the node
  colour in place without recolouring it. It never touches the edge buffer.
- **Beat clock** (`beat.rs`, `pulse.rs`, `beat_pulse.gd`): the arbiter chooses a mic lock first,
  then a tap until the desktop's clock changes, then the relayed desktop `beatClock` (fresh
  within 6.5 s), then the last tap.
  - The server offset comes from the JSON ping/pong round trip every 2 s (the minimum-RTT
    sample of eight).
  - One `beat_pulse` uniform per frame drives the live materials of the node-halo
    quads (`NodesHaloMulti`), the edge cylinders and far ribbons (both through
    `edge_flow_common.gdshaderinc`) and the burst opacity. It is an emission swell, not a post-process (Invariant 2), and
    under reduced motion (the comfort default) it is held at exactly 0, so
    halos, edges and bursts keep steady brightness and only the HUD Beat
    readout shows the tempo (ADR-2107).
  - Tap tempo uses **B/Y**, or a click of the **left trackpad/stick centre** (inside the
    locomotion dead zone). Neither is bound elsewhere; Vive wands have no B/Y.
- **Microphone** (WP8, off by default): **Settings › Voice & beat › Hear the beat** starts an
  `AudioStreamMicrophone` on a muted `BeatMic` capture bus. On Android it asks for
  `RECORD_AUDIO` on that press, never at start-up. A red `● Mic on: beat` shows in the header while it is
  listening. Audio is analysed in memory over an 8 s window (port of `beat.ts`
  `onsetEnvelope`/`estimateTempo`) and discarded. The mic may drive the pulse only after two
  consecutive estimates agree at confidence ≥ 0.6; noise scores ≈ 0.23.
- **HUD**: Settings › Voice & beat has Hear the beat, Tap the beat, the status line and the memory
  flashes. The Legend lists beam actions and burst verbs.

### The panel (hud.gd)
A panel of 1.40 × 0.875 m, drawn by a SubViewport of 1280 × 800 on a quad that a hand can carry. All of it
is built in code under `HudControl`; *Menus of the headset* says what is where. `hud.gd` is the
frame: connection and room, the six tabs, the rail, the four actions, the help line, and the
public methods the scene calls. The pages of a place are in `hud_<place>_pages.gd`, the legend in
`hud_legend.gd`, the approval card in `hud_decisions.gd`, a node's page in `hud_document.gd`, the
keyboard in `hud_keyboard.gd`. `hud_widgets.gd` makes the controls and knows which a server lacks;
`hud_state_button.gd` is the one look of a control with a state.

- **532 px for a page.** 24 + 48 + 12 + 64 + 12 + 532 + 12 + 72 + 24 = 800. Nothing clips a page, because
  a clip region splits every canvas batch, so what does not fit would lie over the actions. A
  test fills every page to the brim and measures it (`test_hud_ia.gd`); a debug build warns.
- **The keyboard** has four rows of ten keys and Cancel · Space · Delete · and what it is for.
  `onscreen_keyboard.gd` holds the text (120 characters). It serves the names, memory, rooms and
  the reasoning of a decision. For memory a Scope key picks where to search: all of it or one of the
  snapshot's eight most-sampled namespaces, `project-state` first when present, because a global top 50 lands in the
  thinly sampled reference corpus (live 2026-10-08: 0 of 50 in the sample). See *Memory search from the headset* below.
- **Its cost.** Seven to fifteen draw calls when it is drawn (`perf/hud_draw_calls.gd`): boxes in one batch, then text in one batch for
  each size, which `hud_batching.gd` puts on a layer of its own, since each size has its own glyph texture. It is drawn again only when a control redraws. While it is out of view nothing in it
  changes by itself: the running figures are read only while Settings › About shows them, every two seconds.
- **ACTION_MODE_BUTTON_PRESS everywhere.** Every action button, tab button,
  switch and radial-menu item fires on *press*, not release. Buttons built in
  a script go through `XRTheme.press_fire`; a button declared in a scene carries
  `action_mode = 0` (`xr-client/rust/tests/ray_button_press_mode.rs` checks both):
  pulling the Vive trigger jolts the ray 20–30px, so a release-mode button often
  sees the release land outside itself and silently cancels the click (observed
  live 2026-08-31, commit ae9c6ac60). A radial-menu press closes the menu with the
  trigger still down, so the press stays the menu's until release, and
  a trigger already held when the menu opens selects nothing.
- **One press per action.** `graph_scene.gd` steps one squeeze state per hand
  (`HoldState`, `_update_presses`) first in the frame, on at 0.7 and off below 0.4,
  whether or not the ray is on a panel. The press belongs to whatever its rising edge
  landed on (`_trigger_claim`: HUD, menu, link, node, frame, agent) until release. A
  panel clicks, a node is grabbed and an agent is selected only on that edge, so a held
  trigger swept over any of them does nothing. A press the panel, a link or a node owns
  is also marked consumed in the agent arbiter (`consume_press`, `selection.rs`). A
  trigger still held after a tracking dropout is not a new press. Headless GUT with
  scripted trackers (`tests/unit/test_press_ownership.gd`); no headset run.
- **Guards (ADR-2263, `tests/unit/test_hand_safety.gd`; no headset run).**
  - *Tracking.* `get_is_active` stays true for a controller whose pose is invalid, so every reader asks `_hand_tracked`, which also needs `get_has_tracking_data`. Without it there is no ray, press, grip, hold, two-hand gesture or node menu, and others are not sent the hand. Sticks still fly.
  - *A click is not a move.* A press on a node selects it. `nodeDragStart` goes only once the trigger has been in for 0.3 s or the hand has carried the node 5 cm (2 degrees beyond about 1.4 m). Every start is followed by exactly one `nodeDragEnd`.
  - *Another's hold.* A node the room says somebody else holds (ADR-2260) can be selected, not carried; a line in view names them. The room is told four or five times a second, so two near-simultaneous grabs both reach the server, which leaves the node with the first; the other hand lets go and the wearer reads why (ADR-2169 item 15). The wearer's own desk session does not count as somebody else, and a mark goes when its holder leaves or the room is lost.
  - *The graph under the hand.* A hold ends before Fit, Reset Layout, a merged-space scale step, a box ease or room transition, and when its node's type is switched off or the node is folded away. It ends, and the room is told, when the headset is taken off or the app pauses; and when tracking is lost for more than 0.15 s. Node travel is refused while holding. A node in a box being moved or resized is not taken up.
  - *The panel is in front.* Menu, or a grip on a box, pointed at the panel does nothing to what is behind it (held Menu still summons). From behind, where it is not drawn, a panel or menu takes no ray. The node menu closes on a new topology.
  - *Nothing covers a panel.* The panel, the node menu and the hand hint skip the depth test and draw at render priority 20 or above, so a nearer node does not cover them and a node halo behind them does not show through. They stamp their own depth (`XRTheme.lay_over`), and the wearer's hands and aim rays (`HAND_PRIORITY` 25) draw after them with the depth test on, so a hand in front of a panel is seen there and one behind it is not. The node menu draws over the panel. Another person's avatar is painted over. Anything added for the wearer to read at arm's length needs the same. The Compatibility renderer is the only one the project uses; checked in software GL, not in stereo.
  - *Shared and irreversible buttons.* Reset layout arms on the first press and acts on a second, up to 6 s later. The second counts from 0.6 s after "Press again" has been drawn for three frames, so that a picture that stands still after the first press lets nothing through unread. An early press starts the 0.6 s again. `second_press.gd` holds this rule for the panel, Approve and Deny, the connection panel and the node menu (`tests/unit/test_second_press.gd`). Leaving the page, or a card or page opening over it, forgets the first press.
  - *Decisions.* Approve and Deny take the same two presses, and none counts until 0.8 s after the card opens or is uncovered, nor while the panel is outside 45 degrees of the view or turned away, the node menu is open or a room is changing (`_decision_blocked`). The card says why (`tests/unit/test_decisions.gd`).
  - *One aim.* Hover, select, node menu and drag pick the same node (`reach`, `interaction.rs`; `tests/unit/test_one_aim.gd`).
  - *Reduce motion.* Bring-to-front (link follow, HUD Front) changes the boxes at once.
The HUD owns no decision logic — it emits `control_pressed(action)` intents and
GraphScene owns every effect. Overlay panels (intervention,
document card) raise an overlay shield that hides the tab root so a stray ray
can't click a control behind them.

### Transport
Backend resolution is env-overridable (`graph_scene.gd:65-71`,
`_connect_from_env` at 1123): `XR_BACKEND_WS` (default `ws://localhost:4000`) is
the base; two well-known paths are appended — graph stream `/wss`, presence
`/ws/presence`. On the working desktop path the client runs on the test workstation (an HP, "the HP" below) and
points at the LAN backend `ws://<backend-host>:4000` **directly** (on the HP, `ws://<backend-direct>:4000`, the backend's address on the direct link). nginx `:3001` now also upgrades `/ws/presence` (verified 2026-11-06), but it is the only route to Codescape, so the live launch sets `XR_CODESCAPE_WS=ws://<backend-direct>:3001` for Codescape alone. "localhost:4000" is reached
over a reverse SSH tunnel from the test workstation to the backend host. The Rust
`BinaryProtocolClient` owns the wire; GDScript only supplies URLs/credentials and
pumps the inbox each frame (`graph_scene.gd:65-66`). The graph socket connects to
the **plain URL** (no credential ever enters it) and authenticates with NIP-98 minted over that same URL — `connect_to_url(url, nostr_secret_hex)` takes no token
and `XR_GRAPH_TOKEN` no longer exists (ADR-2076). Since `6b811f7a1` a configured identity signs the HTTP upgrade itself: `graph_upgrade_request` (`transport.rs`) sends a same-authority `Origin` and a signed NIP-98 carrier in `Sec-WebSocket-Protocol`, with a random signed nonce so rapid reconnects are distinct, and a malformed configured key fails before connect. A peer that does not negotiate the signed protocol (Codescape) keeps the first-message `authenticate` frame as before. It decodes **Protocol V3**
and the **V5 wrapper** (`0x05` + 8-byte broadcast seq) — see VC protocol doc and
README gdext-class table. HTTP origin for writes is derived by swapping the ws
scheme (`_http_base`, `graph_scene.gd:1141-1152`) or `XR_BACKEND_HTTP`.
A signed POST or PUT names the SHA-256 of its body (`payload`), so another body under that signature is refused (ADR-2002).

**Encryption (ADR-2246, proposed; no headset evidence).** `secure.rs` opens every
socket (graph, position stream, presence, Codescape). `wss://` accepts a certificate
from a public authority, or the self-signed one whose SHA-256 fingerprint the wearer
confirmed for that `host:port` (asked only for a local name on a local address); anything
else is refused with its reason, in the
`connection_failed` signal. `net_trust.gd` keeps the pins in `user://headset.cfg` and
gives the same certificate to Godot's HTTP requests, which follow no redirect. `ws://` to the same device is as
before; to another host it works and is marked "not encrypted". There is no way to skip
the check. `connection_guide.gd` runs the panel (Settings › Server › Choose a server…). Choosing the
server in use, however it is written, forgets nothing and dials only what is down.
A dial waits for the wearer instead of retrying when their answer is needed. A refusal
(401, 403, room close code 4403) is retried once a minute. Hold to talk opens
`/ws/speech` the same way (`voice_link.rs`), but unencrypted only
to this device or a private or link-local address, judged by what the connection reached and before the
sign-in is written. While Voice is on there, the Voice line and every voice card say "Not encrypted: others on
this network could listen." 100.64/10 does not count as home. There the headset signs a challenge the
open socket sets (ADR-2075), so a listener cannot reuse that; somebody who can change the traffic can
hold such a socket, which the server lets do held speech only (ADR-2262). `localhost` that leads to another machine is given up.
This holds for voice alone. The graph's socket and the signed HTTP requests on the same unencrypted link are signed as ever: a
signature that the server did not take in works for a listener for up to a minute, on `/wss` as the wearer. The connection
page and Settings › Server say: "Not encrypted: others on the network could listen, and somebody who alters the traffic could act as you."

**Room sign-in (ADR-2264, proposed; no headset evidence).** The headset signs a NIP-98
event that names the address it dialled, the room it wants and the server's challenge
(`NostrSigner::sign_room_entry`). Address and room never come from the server. A server
that asks for the older signature is sent nothing, and the wearer reads that it is too
old. A refused sign-in (4401) is shown with the server's reason. Both are retried once a minute,
except a server that is busy or saw the answer too late, which is tried again like a lost connection.

### Deploy ceremony (desktop OpenXR)
The verified way onto a headset today is not the APK — it is the Compatibility
renderer on native X11 driving SteamVR (README line 81). The test workstation is reached
via `ssh <user>@<render-host>` (the 25G rail; gap-close evidence line 14). Launch is a
foreground process:
```
XR_BACKEND_WS=ws://<backend-host>:4000 XR_NOSTR_SECRET=<hex> \
  godot --path xr-client --rendering-driver opengl3 --display-driver x11 \
  res://scenes/XRBoot.tscn
```
Redeploy is a **separate kill then launch** over two ssh calls (a single chained
call races the compositor), and the launch call must carry `XAUTHORITY` so Godot
can open the X11 display for the SteamVR compositor — the process has no
inherited session. SteamVR must be running with the VIVE Pro tracked and
`~/.config/openxr/1/active_runtime.json` pointed at SteamVR.

Since the 2026-11-10 slice the deployed tree is a versioned export
(`xr-client/tools/export.sh <ref> <dest-root>` → `vc-<sha9>/` with a
`build_stamp.json`), the backend URL is pinned in `live.env` beside the exports
and read by `tools/live.sh`, and Settings › About shows the exported
commit, the export and library build times and the backend in use. The steps
are in `xr-client/README.md` ("Versioned export and deploy"). `scripts/xr-gate.sh`
is the pre-merge check (GitHub Actions is off for this repository).

### Identity and signing (NIP-98)
`NostrAuth.create(HeadsetConfig.nostr_secret())` signs with the `XR_NOSTR_SECRET` key, else on
Android with the key kept on the device. Without a key that can be read there is no signer: no
throwaway key signs anything, the decision card sends nothing, the room is not entered, and the
wearer is told what to do in fixed words that carry nothing of the key (`graph_scene.gd`,
`headset_config.gd`, `refusal.gd`). `XR_NOSTR_SECRET`
is a hex BIP-340 key and is **required** in practice: besides the presence
challenge/response handshake it signs the NIP-98 `authenticate` on the graph
socket (on the upgrade request where the server negotiates it, otherwise as the first message) that gates server-authoritative node drag/pin (README, `transport.rs`).
Physics/layout HTTP writes attach a per-request NIP-98 `Authorization: Nostr
<b64>` header minted for the exact URL+method (`_auth_headers`,
`graph_scene.gd`); the HUD decide POST uses the same path
(`hud_decisions.gd`). There is no development bearer (ADR-2242).

### People in the same room (ADR-2237)
- **The room frame.** Metres, Godot axes (x right, y up, -z forward), floor at y = 0. It is the frame of
  the scene's `PeersRoot`, which stays at the scene root's origin and is never moved, turned or scaled.
  The origin is where a headset's tracking origin starts; sticks and teleports move the `XROrigin3D`
  through the frame, and so move the person for everyone else too. How each person has arranged their own
  volumes is not shared: a volume moved by one stays where it was for the others.
- **Sending.** `_send_own_pose` offers head and controllers on every physics tick.
  `rust/src/pose_pacer.rs` sends at most one pose in 50 ms (about 18 a second at 90 Hz, under the 20 that
  Codescape relays), and only what the server's validators accept, with a margin: within 49.5 m, slower than
  18 m/s, hands within 1.4 m of the head. A hand that fails is left out. Somebody further out than that is told so, if anybody is there: to the others they stand still. During a glide faster than that
  nothing is sent until the distance is one a person could have covered.
- **Seeing.** `joined` lists who is there; `roster_reset` clears whoever was shown before. A lost connection
  and a change of room clear them too. Nobody is drawn before their first pose. Level of detail measures
  the head. A head nearer than 0.9 m fades and is gone at 0.5 m, with a ring on the floor in its place.
- **What they look like (ADR-2239).** `person_look.gd` builds the meshes. The visor is the front of the head.
  The helmet has side covers and a dark lens. The jacket has a contrasting collar and a small diamond
  on the front. At a desk, the helmet marker carries the same crown and band count as the headset avatar.
  The body hangs from the head and turns with it; it has no arms, because none are tracked. Hands point
  along the aim, thumb inwards, the left cuff pale and the right one dark. SHA-256 of the key gives one of eight
  colours and one of eight markings, the same on every headset; two people can share a look. The colours are
  kept clear of the domain, agent and highlight colours by `test_person_look.gd`: change either side and
  it says so. The community palette and the memory cloud's colours are not checked. A person is 956 triangles
  near by, and 336 when five others are nearer. Everybody near is one draw, heads and bodies together, and so are the hands
  (`scripts/crowd_view.gd`, ADR-2268); the names and badges are in the text batch.
- **Where they begin (ADR-2239).** After `joined`, a headset sends no pose until it has settled
  (`start_spot.gd`): it waits a short time for a pose from everybody who was there before it, stays put if it is
  clear of them, and otherwise moves its own `XROrigin3D` to the first clear spot, facing the boxes, in the
  dark. Once for a room, and not if the user has moved the rig, teleported, entered a volume or is holding something. A recentring by
  the runtime moves the head within the rig and does not trigger it.
- **Who it is.** The name is the person's own choice; with none set, the last four characters of their
  key are added to it; line breaks and other control characters in it are shown as spaces, so that it stays clear of the badge; it is cut at 24 characters. The badge shows the end of the key and who checked it: "key checked by server" for every
  peer. The tick is for a check this headset makes itself, and nothing does so yet.
- **When the server ends it.** Not admitted (4403), full (4409) and joined elsewhere (4410) are told to
  the user once. After 4410 the headset does not go back in by itself, because its other session would then be
  put out; every other loss is retried.

### Hold to talk (ADR-2262, proposed)
Off at every start; Settings › Voice & beat › Voice turns it on for the session. The wearer then holds
the right stick or trackpad click, or the **Hold to talk** button on that page (a bare hand pinches it), speaks and
lets go. A card in front of them says that it is listening, then what was heard and what was done, or why nothing was.

| Say | Effect |
|---|---|
| "go to …", "find …" | Finds a node by name in the VisionClaw volumes on show, selects it and goes to it. Several matches are offered, at most five |
| "one" to "five" | Takes one of the names on offer |
| "open document" | Opens the selected node's page |
| "clear selection" | Lets go of the selected node |
| "fit view", "go back" | As the panel's Fit view and Back |
| "show …", "hide …" | Knowledge, ontology, agents, memory or labels. Labels for this session; the stored setting is not changed |
| "agents", "room", "legend" … | Opens that place, and brings the panel if it is out of view |
| "mute" | As the panel's Mute. Undone only on the panel: muted, the headset does not listen |
| "next box", "switch to …" | Changes the box in use |
| "ask … to …", "tell … to …", "ask this agent to …" | Shows the task on the panel. Nothing is sent yet |
| "send it", "yes, send it" | Sends the task that is shown, on an encrypted connection. "Yes" alone does not |
| "cancel" | Puts away names on offer, or drops the task that is shown |
| "help" | Lists these |

- **Grammar.** `voice_command.rs`: whole sentences only. Anything else is shown back and does nothing. A name that only nearly matches is offered, never followed.
- **What can be found** is what the server sent this wearer, which already passed the visibility rule. Nothing is asked of the server by name.
- **A touch is not a press.** Nothing is sent of the first 0.3 s until the control has been held that long. A shorter touch leaves the sentence before it alone, and the card says that it is still being worked out; a real press takes its place, and the card says that the last one was dropped.
- **Stopping.** Release has the audio recognised. The time limit, focus lost, headset taken off, a lost controller, a change between hands and controllers, connection lost, another server, Voice switched off or an approval case opening drop it. While a case is open no press is taken and no card is drawn (the panel line says why); the case ends only when decided. The card says what happened: a move, volume change, page or reset the scene refuses is reported as refused.
- **Spoken replies.** What the card says came of a command is also said aloud, if the server has a speech service (`VISIONCLAW_TTS_URL`): the outcome, never what was heard. It is plain stereo and reaches this headset only (`voice_reply.gd`). **Spoken replies** on the same page turns it off, and that is kept (`spoken_replies`). It is silent while muted and while a case is open, and whatever drops a press also stops it. The microphone and the reply never run together: a press ends the reply before the microphone opens, nothing is said during a press, and the beat's microphone is closed until the reply is over. The last tenth of a second or so may still be in the headset's own output when the microphone opens. Without a speech service everything else works as before.
- **Tasks for agents** (`voice_tasks.gd`, the card in `hud_task.gd`). The card covers the panel and shows the agent, the whole text and the forum's board; it is read aloud too. Send works half a second after the card came up, and signs what stands on the card; what the card cannot show whole has no Send. Over a network without encryption there are no tasks: the server does not offer them, and a spoken one is refused with that reason while Voice stays on. To a server on this same device without encryption only the press counts. Until then, and until it is sent, whatever stops a press drops the task: Mute, focus lost, headset off, connection lost, an approval case. Afterwards it waits for the person's signer, which asks twice, and the wearer may put the card aside. If the forum has only half of it the card says which half; Drop it has the signer asked once more, to take the card off the board. "Sent" says that no agent has picked it up yet.
- **Agents' results** (`hud_results.gd`). Asked for every 30 s, they wait under Agents and do not open by themselves. The card takes the whole panel, because all of what is approved must be on it; one that does not fit can only be denied. The two presses, the 0.8 s and `_decision_blocked` are those of every case, and no spoken command decides. Over an unencrypted connection a result can be read but not decided. "Approved" is said when the forum has the decision.
- **The card** stands above the panel's upper edge, in its plane, while the panel is in view. Otherwise it is low in the view, and moves up for as long as it is read when a hand points at what is there.
- **A microphone that loses sound** is named on the cards of that press, up to the one that says what came of it, also when words came back: "The microphone is losing sound. Check its USB connection." `mic_tally.gd` counts the frames of a press against a real clock and speaks up below 85 % over at least a second. A read that comes later than the device's buffer lasts (85 ms on Linux) is left out, so that a slow picture is not blamed on the microphone. Tracking on the same USB line can crowd out the sound; another USB controller or a separate microphone helps. Only the two numbers are printed.
- **Mute** (on every page) covers both uses of the microphone, voice and beat. While it is on, a press opens nothing and
  the card says "× Muted" and where to turn it off; so do every page's header and the button itself, which otherwise says what the microphone does (below). Every card shown while muted says so too, also one that was up when Mute was pressed. Turned on while the wearer speaks, it
  stops the recording and has the server throw away what it was sent. It turns the beat's Mic off, and unmuting does not turn that on again.
  It is kept between sessions (`mic_muted` in `user://xr_prefs.cfg`), unlike Voice; when that file is damaged, or its `mic_muted` is no yes or no, the headset starts muted and says so; a sound file that does not mention it means that Mute was never chosen, so not muted. Every write makes a new file beside the old one that then takes its place, so it cannot be cut short.
- **What the panel says about the microphone.** "● Mic on: voice" while the button is held, "▲ Sending" from the release until the server
  has answered that all has come, which on a slow line can be seconds, "● Mic on: beat" while the beat listens, of which no sound leaves
  the headset, and otherwise "☐ Mic idle": closed, and nothing is sent. The card says Sending too. A server that has not answered 14 s after the release has the request cancelled, and one that does not answer that within 5 s more has the connection closed and made anew; the card says that the server did not answer. There is no other use: other people
  are not sent any speech from here, and there is no wake word. Mute while sending drops what has not been written to the socket; what the socket
  already holds still arrives, and the server throws it away (`Link::sending`, `rust/tests/voice_link.rs`).
- **On the wire.** Audio goes in 200 ms pieces: the server closes a socket that sends more than 200 frames in ten seconds.
- **Files.** `voice_control.gd` (states), `voice_mic.gd` (capture), `voice_card.gd` (the card), `voice_link.rs` (socket and resampling to 24 kHz). Tests: `tests/unit/test_voice_control.gd`, `rust/tests/voice_link.rs`.

### People at desks (ADR-2260, proposed)
- **Seeing.** `participants_changed` carries everybody else in the room. `room_marks.gd` draws a shell round each node somebody
  holds or has selected, clear in the middle and edged in their colour and a pale line, with their name over it. It is a little wider than
  its node and drawn over whatever is in front of it. A node this headset does not draw, or of a type switched off on the HUD, has no mark. Room names everybody there, at a desk or in a headset.
- **Telling.** `_share_state` offers the selection, the held nodes and the head five times a second, and only a change is sent. Only nodes
  of the VisionClaw graph count, since another backend's ids would name other nodes. The head is placed in the nearest graph volume's content space.
- **The node whose menu is open** has a ring of the same kind in the panel's cyan, seen by the wearer only, and the card with its name
  points up at it. It is one more instance of the marks' MultiMesh: a draw call only when nobody else has a mark (`tests/unit/test_node_menu.gd`).
- **Older servers.** Nothing is sent until the server has sent a `participants`, because an older one closes on any text.

### Bare hands and the standalone Quest (ADR-2242, proposed; no headset evidence)
- **One path.** `hand_input.gd` feeds the joints of each `XRHandTracker` to `HandGesture` (`rust/src/hand_gesture.rs`) and writes the result to a virtual `XRControllerTracker`, which the controller node listens to while that hand is bare. Presses, claims, picks, grabs, the two-hand gesture, the panel and the radial menu are the controller's code, unchanged.
- **Gestures.** Thumb and index pinch is the trigger; a fist is the grip; thumb and middle finger is the Menu button, tap or hold; a fingertip through a panel presses it; an open palm held to the face for 0.6 s brings the panel, at 0.46 of its size and distance. A pinch held at the floor for 0.25 s teleports on release, and a pinch at nothing pulled 12 cm sideways turns by 30°.
- **Guards.** A gesture begins only after the hand has been seen open, uses 0.7/0.4 hysteresis, and no pinch, fist, Menu or touch begins while the palm faces the wearer (that pinch is Horizon OS's own); only the panel summon does. A hand out of sight keeps its hold for 0.15 s and then is untracked, which releases everything. A hand more than 55 cm under the eyes does not teleport, turn, press Menu or summon. A pinch near the panel, or while the radial menu is open, moves nobody. Bare hands out of the cameras' sight do not start gaze-dwell selection. A bare fist picks the panel up only within 8 cm of its face (a controller: within 40 cm of its centre, as before). While OpenXR focus is lost or the app is paused, bare hands let go and are hidden.
- **What others see.** The same head and hand pose message; a bare hand is sent where the hand is, not where a touching finger aims from.
- **Change of source.** A tracked controller wins at once; a hand takes over after 0.25 s. The node is untracked for a frame between them, so nothing is carried across. Joints that the runtime infers from a held controller are ignored. Help and cues follow the source.
- **Android only.** The OpenXR hand extensions are enabled by `.android` project settings; a tethered headset asks for nothing new. On Android the renderer is Compatibility too, the display runs at up to 90 Hz with the physics tick to match, foveation is on, and low-cost visuals are the default.
- **Settings and key.** `headset_config.gd`: the environment, else `user://headset.cfg`; on Android only, a key made on the device and kept in app-private storage.
- **Reaching a server (ADR-2246).** A headset with no address opens the connection panel in front of the wearer. A key without a role is shown to be approved. See Transport.
- **The room behind the graph (ADR-2246).** Settings › Comfort › See the room; off by default, and grey unless the runtime reports an alpha blend mode. On a Quest that takes the OpenXR Vendors plugin, which is not installed. `passthrough.gd` clears the background, dims the room and strengthens links. Never offered on a Vive.
- **Thumbsticks (ADR-2246).** On controllers whose main input is a thumbstick, the right one turns by 30° and teleports as hands do, and the left one flies (`stick_travel.gd`). How far a teleport goes follows the room (ADR-2271); from inside a room it never lands outside the walls, and the height never changes. Trackpads fly as before.
- **Cost.** 1 656 triangles and one draw call a hand.

### Rendering offload and edge stride (INVARIANT 16)
Rust `RenderStore` packs the whole instance buffer; GDScript does a single buffer
assignment per MultiMesh. The edge MultiMesh has `use_custom_data=true`, so the
resource stride is **16 floats/instance** — 12 transform + 4 INSTANCE_CUSTOM
(relation-style code in `.a`), `EDGE_STRIDE_TYPED = 16` in
`render_store.rs:105`. `_update_edge_multimesh` divides the packed buffer by 16
(`graph_scene.gd:1807-1811`); a `/12` divisor mis-sizes `instance_count`, so
`set_buffer` rejects every frame and edges vanish (fixed in commit 63d9bb9b8).
The work-beam MultiMesh (agent→target links, ADR-140 Pillar 2) uses the same
stride 16 (`graph_scene.gd:1818-1830`, `render_store.rs:1362`).

### Memory cloud and query route (ADR-2133, WP6/WP7)
The headset draws the same live RuVector sample as the desktop explorer
(`EmbeddingCloudLayer.tsx`), owned end to end by `scripts/memory_cloud_layer.gd`
with the hot path in Rust (`memory_cloud.rs`, `memory_route.rs`).
- **Load.** `GET /api/memory-cloud` only (positions + metadata). The vectors blob
  is never fetched and the headset never runs HNSW. The request is signed by the
  scene's `_auth_headers` for the exact URL fetched (Invariant 6). 401/403 hides
  the cloud quietly ("Memory: Locked" on the button, no toast, no polling); 503
  reloads at `Retry-After`, else 5 s doubling to 60 s; 409 reloads once at once;
  a malformed or short body is rejected in Rust and the previous snapshot stays.
- **Placement (desktop `cloudFrame.ts`, `rust/src/cloud_frame.rs`).** The layer
  sits under `GraphRoot` (server space). `CloudRoot` (outer) sits at the graph's
  robust centre — the 5th–95th percentile box of every node position,
  `BinaryProtocolClient.graph_robust_bounds()`, the TS `robustBounds` order
  statistics exactly (folded per graph, see below) — and scales the cloud's robust radius to `MEMORY_BODY_SCALE` (10) times the graph's times
  `cloud_scale / 5` (the layer's `cloud_scale`, default 5, linear from there); `CloudCore` (inner) shifts the cloud by minus its own robust
  centre, so rotation turns the core in place. The graph extent is re-read once a
  second and the outer node glides by `min(1, dt / 0.8)` per frame (snapping on
  the first placement, on a new snapshot and under reduced motion), so physics
  never jitters it. Without a graph the scale is `cloud_scale` × 10 and the
  cloud clears a live-sized graph. A Rust
  test parses `cloudFrame.ts`, `robustBounds.ts` and `EmbeddingCloudLayer.tsx`
  for the constants and formulas. Sprite size follows `cloudPointSize` (constant
  in cloud-local units above its 0.5 floor).
- **Memory search from the headset (2026-10-07, `memory_search.gd`,
  `rust/src/memory_query.rs`).** The relay above needs the desktop and the
  headset on the same key; this path does not. The Query page's Memory mode
  lists presets — the last four queries run on this headset (persisted to
  `user://memory_search_recent.json`), five curated questions (each searched
  within its estate namespace when the snapshot has it, else globally), and
  "what does <namespace> hold" for the eight namespaces with the most sampled
  rows (at least two, and no whitespace in the name: the live store holds
  stray sentence-length values there) — as shortcuts beside the on-screen
  keyboard (ADR-2136), whose typed query is searched globally. A press or a
  typed Search POSTs `/api/memory-cloud/query {text, k: 50, namespace?}`
  signed by
  `_auth_headers` for the exact URL (ADR-2076, Invariant 6), one query in
  flight; 401/403 (the reason in the notice, `refusal.gd`, ADR-2133), 429, 503, 400 and
  transport failures are spelled out on the caption line. The hits list shows
  rank · key · namespace · score and ● (sampled, has a point) or — (not
  sampled) for the top eight. k is the server's ceiling because the cloud
  samples a few thousand rows of a much larger store: measured live on
  2026-10-07, a namespace-scoped top-10 had 0–3 sampled hits and a top-50 had
  2–11, while a global query (dominated by the thinly sampled `ruvnet-kb`) had
  none. **The route is query point → sidecar top-k, not a search path:** the
  response carries no traversal, and the headset holds neither the vectors nor
  the PCA basis, so the server places the query (ADR-2136): `query.position`
  is the query vector projected with the snapshot's own basis and scale (a
  sampled row's vector lands exactly on its row), and each hit's `position`
  places that hit the same way, sampled or not. The route starts at the query
  point and runs through every placed hit in rank order (hits outside the
  sample carry a dim hollow ghost ring and ☐ on the list; caption "(k drawn,
  n in sample)"); the root ring marks
  the query point and the answer ring the top hit (`RouteSamples::answer`);
  every sampled hit gets a gold mark. One sampled hit is enough. From a server
  without `position` the old line through the hits alone, top hit last, is
  drawn (two hits needed). `RouteSource::SidecarTopK` makes both the caption
  ("route: query point → sidecar top-k (not a search path)") and the
  Memory-row line ("Route: query point → sidecar top-k · n of k sidecar hits
  are in the sample") say so; there is no local top-k, so no agreement figure
  is shown. `MemoryRoute.offer_query_response`
  feeds the same `RouteGate` as a relay (Unix-ms `sentAt`, so a later desktop
  frame replaces it; a response naming another snapshot reloads the cloud
  once). Pressing a sampled hit
  replays the guide cue towards that point (`ActiveRoute::focus_row`; the
  answer ring is not highlighted while the cue points elsewhere); an unsampled
  hit flashes a notice instead. Running a query turns the cloud on. A query
  cannot be spoken: hold to talk (ADR-2262) finds nodes by name only. Drift:
  `rust/tests/fixtures/memory_query_response.json` is parsed by the headset
  (`tests/memory_query_parity.rs`) and round-tripped by the server's
  `MemoryCloudQueryResponse` (`crates/visionclaw-memory-cloud/src/wire.rs`);
  the request limits are pinned to `validate.rs`. `perf/run_benchmark.gd
  route_source=query` measures a route built this way, and
  `tests/visual/live_memory_search_capture.gd` runs one preset against a live
  backend through the HUD intent path.
- **Route line and walk factors (headset only, operator decisions 2026-10-08).**
  The settled route's lines — the four line layers of the tube (sheaths, body,
  core), the beads and halos once popped in, and the guide dots — draw at
  `XR_ROUTE_THICKNESS_SCALE` 0.1 of the desktop width and `XR_ROUTE_GLOW_SCALE`
  0.1 of its emissive brightness. The animated walk has its own factors,
  `XR_WALK_THICKNESS_SCALE` 1.0 and `XR_WALK_GLOW_SCALE` 0.5 (about half the
  desktop's glow): the comet head and glow, the comet tail (tube layer 4), the
  segment drawing in behind the trace head and a bead popping in. The comet
  head never drops below `COMET_MIN_DEG` 0.5° for a viewer `COMET_VIEW_M` 15 m
  away (it grows with the cloud-local units per metre when the cloud is scaled
  down); at the live scale (6.66 units/m) the walk factor alone gives ~0.57°.
  The drawing-in segment is the line layers widened ×`walk_width` (10) and
  brightened ×`walk_glow` (5) in `memory_route.gdshader`, weighted by
  `walk_envelope` (1 at the head, smoothstep to 0 `WALK_WINDOW` = 0.18 of the
  route behind it) times the draw-in envelope (1 while tracing, easing to 0
  over `WALK_SETTLE_S` 0.8 s after convergence), so the route settles to the
  thin line factor; beads blend by the same envelope at their knot. Opacity,
  triangles and instance counts are the desktop's (`build_route_mesh` /
  `bead_buffer` scale `build_route_mesh_desktop_look` /
  `bead_buffer_desktop_look`). The desktop keeps its values; the drift test
  still pins the desktop constants to `TrajectoryLayer.tsx`, so these factors
  are the named divergence. The root, answer, pulse and hit rings are marks,
  not lines, and keep the desktop size so every hit stays findable. Every
  route source walks: a relayed route, a preset and a typed query; a headset
  query is an operator action and replays the walk even when its answer
  matches the route shown, and only the desktop's 10 s repeat keeps the trace
  (`ActiveRoute::set`). Under reduced motion (the comfort default, ADR-2107;
  `XR_REDUCED_MOTION=0` or the HUD toggle opts in) the route is static and
  thin: no comet, no drawing-in segment.
- **Separated layout (ADR-2135; always on since 2026-10-08).** The cloud folds
  each node position into its nearest graph's frame before the bounds are
  taken (`TriangleFrame::separated`, the shared `visionclaw-tri-layout` crate),
  so the bounds are one graph's, and `CloudRoot` sits at
  `TriangleFrame::memory_centre`: on the memory vertex's ray (180°: behind the
  graphs, in front of a user facing them), at `MEMORY_DISTANCE_FACTOR` 0.5 of
  the distance that would clear each graph by `CLEARANCE` 1.25 × the summed
  radii (operator decision 2026-10-08). At live scale the ×10 cloud therefore
  encloses both graphs (ADR-2135 amendment). Measured live on
  2026-10-08 at c65cc5a9e (`live_memory_search_capture.gd`, step
  `cloud_metres`; GraphRoot fit 0.0086 m per unit): cloud radius 20.1 m,
  centre 17.2 m from the head and 14.4 m beyond the graphs' centre, so the
  user's head sits 2.9 m inside the cloud's robust sphere (before the change:
  radius 16.3 m, centre 25.1 m away, near side 8.8 m in front). Re-measured at
  9492f49de with the 30 000 sample (GraphRoot fit 0.0169 m per unit): radius
  16.7 m, centre 15.0 m from the head, head 1.7 m inside; the HUD reads
  "Memory: 8000 of 30000". Sparse cloud
  points can therefore pass close to the head; the camera's near plane clips
  any nearer than it. Cloud points write no depth (`depth_draw_never`) and draw
  before the HUD (overlay priority 20) and the texts, so they never cover
  the controls; the guide cue still runs from the wand to the answer.
  The radius follows the live graph's robust radius (10×), so it varies with
  the graph as it settles. The guide cue still runs from the wand to the answer. The server
  places the knowledge (−60°) and ontology (+60°) graphs on the other vertices
  and keeps agent nodes at the centroid. Work-layer avatars still have one pose
  writer (Invariant 8) and travel to target nodes on the separated graphs.
  `GraphScene._apply_drift_rest_slots` (4 Hz) moves the slot each avatar rests
  at (where a lapsed work record relaxes it) to the centroid plus its activity drift. That is
  `BinaryProtocolClient.agent_drift_offset`, from the shared `DriftField` in the
  render store: applied `0x23` actions credit their target's class vertex, and
  `memory_flash` frames credit memory through `record_memory_flash`
  (`beat_pulse.gd`, the frame's optional `agentId`, else every agent). New
  avatars materialise at the centroid.
- **Look.** One MultiMesh of camera-facing sprites, each
  a single triangle circumscribing the disc (`SPRITE_TRIANGLE_UV`; the shader's
  round mask discards the corners), billboarded on the main camera so both eyes
  agree (`memory_point.gdshader`;
  stride 16 = 12 transform + 4 colour). Sprite diameter is the desktop
  size-attenuated point converted to world units (`7.5 · tan(37.5°) / 5`
  cloud-local). Colours come from the `cloudData.ts` tables (namespace / source
  type / age); a Rust test parses the TS source so they cannot drift. Level of
  detail: at most 8 000 sprites (8 000 triangles), namespace-stratified, route
  and sidecar rows always kept. The cloud turns slowly only when reduced motion
  is off and no route is shown.
- **HUD.** Show › In view › Memory (off, how many, locked, waiting or error)
  and Show › Colours › Colour memory by (namespace, source or age). The pointer ray picks
  a sprite at 15 Hz and a world-size `Label3D` (top-level, not fit-scaled) shows
  its key and namespace / source type.
- **Flashes.** `resolve_flash(key, ns)` follows `resolveFlashTargets` (exact
  `namespace:key`, bare key, up to three namespace rows, else none) and
  `world_point(row)` gives the burst position, so `memory_flash` bursts land on
  real rows.
- **Route.** A `memoryRoute` text frame (`{type, snapshotId, seq, sentAt,
  path[], sidecar[], query}`; rows root → answer; `path: []` clears) relayed from
  the desktop is gated in Rust by `(sentAt, seq)`. A frame naming another
  snapshot reloads the cloud once and is then applied or dropped. The route is
  sampled as the desktop space view does (quadratic Bézier, quarter-back,
  0.12·length lift) and drawn in two draw calls: one additive surface
  holding five tubes (outer/inner sheath, root #6f9bff → white → tip #ff7a3d
  body, white core, comet tail; `memory_route.gdshader` reveals the trace and
  tapers the 18 % tail on the GPU), and beads + comet head/glow with the billboard
  rings (root, answer, pulse, sidecar gold). Off-route sprites dim by 0.5 and all
  sprites draw at opacity 0.3 (`XR_DIM_OFF_ROUTE`, `XR_OPACITY`; the desktop keeps 0.75 and
  0.12, which left the cloud near black in the headset renderer).
  Like the desktop overlay (`depthTest = false`), the two route materials draw
  with `depth_test_disabled` at `render_priority` 10 (`ROUTE_RENDER_PRIORITY`,
  after edges 0 and halos/beams 1), so the opaque glass nodes cannot hide the
  route; the texts come just after it while a route is shown (`text_batch.gd`, the name of a memory
  pointed at among them), and the HUD panel and the radial menu sit above it at 20
  (`OVERLAY_RENDER_PRIORITY`, pinned in `hud.gd` and `radial_menu.gd` by a Rust
  test). The aim rays and the drawn hands (one draw call, `held_view.gd`) come
  after all of them, at `XRTheme.HAND_PRIORITY` 25 (ADR-2263), because the
  route painted over the user's own ray is a conflicting depth cue. They are
  alpha-transparent at alpha 1 so the priority applies (it only orders the
  transparent pass, which runs after the opaque one), and they keep their depth
  test: the route writes no depth (`depth_draw_never`), so order alone puts the
  ray over it, while the far end of the 5 m beam stays hidden by nodes in front
  of it. This client draws no controller models, and joints for a bare hand; avatar hands are remote peers' and stay ordinary world geometry. GUT
  asserts the 10 < 20 < 25 ordering on the built materials. Depth test and
  order are pipeline state of the one multiview draw, so both eyes agree; no
  call or triangle is added.
- **Route framing cue.** The desktop flies the camera to a new route; the
  headset never moves the user's head (comfort, ADR-2107). Instead, for 4.5 s
  after a *new* route (`CUE_SECONDS`, longer than the 2.8 s trace), 12 guide
  dots run from the right controller (else 0.3 m ahead of and 0.25 m below the
  camera) to the answer, white to the answer's orange, growing 6 mm → 18 mm, with
  a brightness wave travelling towards the answer; the answer ring brightens
  ×(1 + 1.2h) and grows ×(1 + 0.45h). Under reduced motion the dots hold still
  and the ring only brightens (opacity fades remain). The dots ride the bead
  MultiMesh (`bead_instances` counts them, hidden at zero size when idle): 12
  triangles, no draw call. The desktop's 10 s late-joiner repeat of the same
  route is a `refresh` (marks, query and stats only): it no longer replays the
  trace or re-fires the cue.
- **Sidecar agreement.** `memoryRoute` carries optional `sidecarTotal` /
  `sidecarAgree` (`xrRelay.ts`, from the panel's `sidecarAgreement`); the
  server relays them only as a consistent pair (`sidecar.len() ≤ total`,
  `agree ≤ sidecar.len()`), else drops both, as the headset parser does. The HUD
  Graph page shows one line under the Memory buttons in the desktop's wording —
  "Route: n of k sidecar hits are in the sample · a of n sampled agree with the
  local top-k", unsampled hits outside the denominator — or, from a relay
  without the counts, only the sampled marks. 20 px font in a 2 px box: the page
  measures 530 px (≤ 532). The sidecar's `method`, `tookMs` and hit objects
  stay in the HTTP query response, never in the frame (Rust test reads
  `xrRelay.ts` `MemoryRouteFrame` against `memory_route::WIRE_FIELDS`).
  The answer ring pulses to xr-pulse's beat clock when it is locked. Under
  reduced motion the route is shown converged, with no comet, pulse ring or
  rotation. Glow is emissive/additive geometry only (Invariant 2).
- **Budget: one allocator for every layer.** `rust/src/frame_budget.rs`
  (`FrameBudget.allocate`) divides the frame between the graph's LOD tiers, the
  cloud, the route and the memory_flash ring pool. It hands out 95 000
  triangles and 48 draw calls: 5 % of each budget is held back for
  frame-to-frame variance. Minimums, in priority order: `other_tris` (HUD,
  controllers, avatars, measured by the scene on the root viewport), the
  graph's far tiers (an impostor triangle per node, a ribbon quad per edge,
  labelled nodes on the full mesh), the route at one sample per hop, 2 000
  cloud sprites, 16 gem nodes. Growth to demand in the same order: route curve
  detail (up to 121 centreline samples), cloud (up to 8 000 one-triangle
  sprites), the ring pool (64 × 64 triangles, one call, only while no cloud is
  shown), hulls, gem nodes (to 80), cylinder edges (to 96). Costs are imported
  from `lod.rs`, `hulls.rs` and `memory_*.rs`, never copied; if the minimums
  alone overrun, they are returned with `over_budget` set. Route and sidecar
  rows always draw, even past the cloud cap (at most 128, under the 2 000
  floor).
- **Flashes on the cloud.** With the cloud shown, xr-pulse's bursts call
  `set_row_emphasis(rows, tints, gains, scales)` each frame (replace-all, gain
  1–2.5, scale 1–2, at most 64 rows, empty arrays clear). The layer writes the
  existing sprite buffer: per-instance custom floats carry (tint, gain), which
  `memory_point.gdshader` blends and brightens, and the basis carries the
  scale. No geometry is added; the cloud MultiMesh stride is 20 (12 transform
  + 4 colour + 4 custom).
- **Measured worst case.** The pass check is the renderer's global per-frame
  maximum over the whole run, offscreen passes included (the HUD SubViewport).
  The scene carries the HUD, two controller aim rays and two avatars, and
  `other_tris` / their draw calls are calibrated from the HUD's *dirty* frame:
  a forced re-render of every page, the costliest kept (24 calls, 2 150
  triangles), with that page left open for the run. HP, GL window, Godot 4.6.1,
  2026-10-07, 13 164 nodes / 20 000 edges / 32 hulls:

  | Cloud | Route nodes / sidecar | Flash load | Draw calls | Triangles | p99 | Gems / cylinders / hulls |
  |---|---|---|---|---|---|---|
  | — | — | 64 rings | 31 | 94 554 | 5.56 ms | 67 / 6 / 32 |
  | 6 000 | 13 / 5 | 64 rows | 34 | 94 546 | 6.67 ms | 35 / 8 / 32 |
  | 20 000 | 13 / 5 | 64 rows | 34 | 94 560 | 6.06 ms | 28 / 9 / 32 |
  | 20 000 | 64 / 64 | 64 rows | 33 | 94 546 | 5.88 ms | 40 / 0 / 32 |
  | same, HUD re-rendered every frame | | | 33 | 94 546 | 6.06 ms | 40 / 0 / 32 |

  Re-measured 2026-10-07 (xr-parity: cloud framed on the bench graph, route
  without depth test, 12 cue dots; same rig and scene): graph only 31 / 94 554 /
  2.47 ms; 6 000 + 13/5 34 / 94 558 / 2.95 ms; 20 000 + 13/5 34 / 94 542 /
  2.78 ms; **20 000 + 64/64 33 / 94 558 / 2.48 ms** (gems 40, cylinders 0, hulls
  32, 8 000 sprites, route 4 056 triangles); HUD re-rendered every frame 33 /
  94 558 / 2.78 ms. All pass; pack CPU p99 0.57 ms, lod_build CPU p99 1.11 ms.

  Re-measured 2026-10-07 with the benchmark's controllers built by
  `make_aim_ray` (held priority 15, transparent pass): graph only 31 / 94 554 /
  2.78 ms; 6 000 + 13/5 34 / 94 558 / 2.54 ms; 20 000 + 13/5 34 / 94 542 /
  2.78 ms; **20 000 + 64/64 33 / 94 558 / 2.78 ms**; HUD re-rendered every frame
  33 / 94 558 / 3.03 ms. All pass, with calls and triangles identical to the run
  above. The sweep before it failed its cold first row on the CPU sub-budgets
  only (pack CPU p99 2.62 ms against 2.0, lod_build CPU p99 3.34 ms against 3.0;
  frame p99 3.70 ms). That run used the old ray, and the rerun did not repeat it.
  Root cause and fix: see "CPU gate: L3 pinning and the warm-up limit" below.

  **The scene that ships.** The rows above are a scene the benchmark builds.
  `perf/shipping_scene.gd` loads the real `GraphScene`, fills it (three volumes, 13 100
  nodes, 26 000 edges, a 6 000-row cloud, two people, four agents, eight labels, the voice
  card, the panel redrawing every frame) and fails above 50 calls or 100 000 triangles in
  the worst of five views. First run, 2026-12-24, software GL: **68 calls** in front of the
  knowledge volume and 60 with the panel up, over budget; 90 392 triangles, within it (the check
  as committed, run on `b40706b0b`, gives the same). Text
  was the cost, so it was batched (see Label budget) and the voice card lost its outlines:
  45 calls and 43. That scene was empty-handed. The check now also has both hands and rays, desk
  people's marks and names, selection marks and the open radial menu, and with them the text
  batch alone was not enough: 52 calls. Hands and rays became one call (`scripts/held_view.gd`)
  and the menu renders on demand. In use it is now **47 calls** with the panel up, 44 in the
  overview, 43 before the knowledge volume, and at most 91 422 triangles.
  Then the bodies of people and agents became one call for each part (`scripts/crowd_view.gd`,
  ADR-2268), which the allocator counts, and the check measures every view a second time with a
  crowd of 5 people and 10 agents, where it had taken 70 to 72 calls. Now, software GL: **41 calls** and
  91 582 triangles at most with the few, **39 calls** and **99 152 triangles** with the crowd. **Known
  limit:** the triangles are 848 under the budget with the crowd, and each person more adds about 1 000,
  so a fuller room goes over it in the overview, where the graph is already at its least detail.
  With the menus of ADR-2270 and that crowd, software GL, `ef86c8c31`, in the order overview, panel,
  knowledge, ontology, Codescape: **43, 44, 40, 31 and 35 calls**, with the crowd 44, 43, 44, 34 and 36,
  at most 90 200 triangles; the limit of the check is 46.

  Before the HUD fixes the same combined row read 103 236 triangles / 80 calls
  (idle-HUD reserve), then 95 004 / 81 with the dirty frame reserved.
- **HUD canvas cost.** A HUD re-render cost 59–73 draw calls and up to 8 242
  primitives; now 6–12 calls and 318–1 430 primitives per page
  (`perf/hud_draw_calls.gd`). Causes, measured one at a time and fixed:
  StyleBoxFlat boxes are anti-aliased polygons, a call each, splitting the text
  batch (`scripts/hud_batching.gd` draws every box as a nine-patch from one
  atlas in a z −1 background layer; swatches and CheckButton switches join
  it); glyphs missing from Godot's default font came from fallback fonts with
  their own textures (`fonts/HudSans-SemiBold.ttf`, Open Sans SemiBold plus
  the HUD's 15 symbols, built by `fonts/build_hud_font.py`); the page host's
  clip split every batch (removed; the GUT fit tests hold pages inside it).
  The SubViewport renders only when a control redraws
  (`scripts/hud_render_on_demand.gd`), and the FPS header updates at most every
  2 s, only when the integer changes. Avatar heads went from default 64 × 32
  spheres (4 224 triangles) to 16 × 8 (288).
- **Live scene.** The live GraphScene
  runs the same allocator through `scripts/frame_budget_pass.gd` at 4 Hz: demand
  is what was actually drawn (instance counts per graph layer, the hull mesh, the
  memory layer's `frame_demand()`), and `other_tris` is measured as the
  renderer's frame total minus the budgeted layers (`lod::graph_layer_triangles`
  plus the memory layer's `budget()`). The caps feed the gem and cylinder tiers of
  `build_*_buffer_lod`, the hull rebuild (`GraphParity.max_hulls`) and the memory
  layer (`apply_frame_caps`); caps only move the tier split, so they never
  invalidate the pack plans.

### Constrained layouts
Layout › Arrange and Shape drive the backend layout engine. Six modes cycle through the
`LAYOUT_MODES` enum, POSTed to `/api/layout/mode`
(`graph_scene.gd:213-215`; server enumerates the same list at
`layout_handler.rs:10`): `forceDirected, hierarchical, radial, spectral,
temporal, clustered`. Radial shells POST `/api/layout/radial` with a mode of
`dagRank | typeTier | ego` (`graph_scene.gd:734-742`, `_post_radial` at 983;
server at `layout_handler.rs:135-166`). The Spheres switch PUTs `dagBiasK`
(0.6 on / 0.0 off) and "Spheres: distance between spheres" ± nudge `dagLevelDistance` (`graph_scene.gd:888-910`).

**DAG ranks are derived from subclass provenance, not from the edge label**
(ADR-2035, amended 2026-10-02). `edge_type` is a force category: the ingest
folds `rdfs:subClassOf`, `owl:equivalentClass`, `owl:sameAs`,
`rdfs:subPropertyOf` and instance-of all into `hierarchical`, and keeps the
predicate it folded in `owl_property_iri`. The ranker
(`ForceComputeActor::hierarchy_pairs`) layers only edges for which
`Edge::asserts_subsumption` holds: an explicit `subclass_of`-family label, or
`hierarchical` whose `owl_property_iri` is `rdfs:subClassOf`. Domain-root
spokes are labelled `domain_member` and never rank. Before the amendment the
bare label was accepted, so from `7b6330608` each domain root ranked as the
child of its own members (live census: 6400 membership edges in a 16196-edge
rank set; every root at rank 1 below 36-533 of its members).

### Node, halo and edge LOD — the triangle budget (2026-10-07)
PRD-008 budgets ≤ 100k triangles and ≤ 50 draw calls (`perf/README.md`). Before
this work the node gem was a 16×8 sphere (288 triangles) drawn **twice** — the
halo was a `next_pass` shell — and every drawn edge was a capped 8-sided cylinder
(48): 1 000 nodes measured 576 000 triangles, and 13 164 nodes with 20 000 edges
1.04 M once edges were drawn. Three changes, none touching the near look:
- **Halo as a quad layer.** `gem.tres` / `gem_faded.tres` are single-pass; the halo
  is `GraphRoot/NodesHaloMulti` (`materials/node_halo_quad.gdshader`), one additive
  camera-facing quad per full-mesh node (gem tier + faded), fed the same 20-float
  buffer. It reproduces the shell analytically: radius 0.5 + `halo_width`
  (+ badge / query widths), fresnel `(1 − sqrt(1 − (ρ/R)²))^2.5`, centrality,
  badge and query-pulse modifiers, label-fade alpha. Close-up before/after on HP
  (same three nodes, production materials): 0.59 % of pixels differ by > 8/255,
  at ring edges. Low cost hides the layer and reduced motion stops its query pulse
  (`spatial_environment.gd`); the glow of the agents' cores (`crowd_view.gd`) keeps the old pass.
- **Node tiers.** The nearest `NEAR_CAP = 80` drawn nodes within `NEAR_RADIUS_M =
  1.0` m of the eye keep the gem (80 × 290 = 23 200 triangles); every other drawn
  node is a one-triangle impostor (`materials/node_impostor.gdshader`: analytic lit
  sphere, main-camera billboard, opaque with discard) in `NodesImpostorMulti`.
  Labelled nodes stay on the full mesh and count against the cap.
- **Edge tiers.** The `NEAR_EDGE_CAP = 96` edges whose midpoint is nearest the eye
  within 1 m keep the cylinder, now uncapped (32 triangles; the ends sit inside the
  node spheres); every other drawn edge is a 2-triangle ribbon turned about its axis
  toward the main camera (`materials/edge_ribbon.gdshader`) in `EdgesRibbonMulti`,
  16 floats per instance (Invariant 3). Both edge tiers shade through
  `edge_flow_common.gdshaderinc` (pulse, relation grammar, palette), the ribbon
  composites as the cylinder's two alpha layers, and its material mirrors the live
  cylinder uniforms so comfort settings reach it.

Selection is Rust `lod::split_tiers` (O(n) partial select, 10 % distance
hysteresis keyed by node id / endpoint pair), via `build_node_buffer_lod` and
`build_edge_buffer_lod`; camera and radius are converted into GraphRoot space, so
fit scale and two-hand manipulation are respected. Every drawn node keeps its
render position, so ray picking, labels, edges and hulls ignore the tiers.
`lod::scene_triangle_estimate` pins the worst case (both near tiers full, 32
hulls at their bound) at ≤ 97k for 13 164 nodes / 20 000 edges.

`perf/benchmark_scene.tscn` measures this production path every frame — fixture
or `XR_BENCH_NODES` synthetic nodes through `ingest`, edges at production density
(the fixture's 1 500; `XR_BENCH_EDGES`, default 20 000 = `EDGE_SAFETY_CEILING`),
both near tiers always full, caps from the FrameBudget pass — and reports
`node_lod`, `edges`, `hull_layer`, `frame_budget`, and the pack timings in two
clocks: `pack_cpu_ms` / `lod_build_cpu_ms` (thread CPU, `CLOCK_THREAD_CPUTIME_ID`,
`rust/src/thread_cpu.rs`) and `pack_ms` / `lod_build_ms` (wall). The gate is on
CPU time — `pack_cpu_ms` p99 ≤ 2.0 ms and `lod_build_cpu_ms` p99 ≤ 3.0 ms — so a
loaded host's preemption cannot fail it; wall time is reported beside it so
preemption stays visible. Measured on HP (Godot 4.6.1, opengl3, `--xr-mode off`,
dev-profile library, 2026-10-07; `-- extras=0`, graph rows `memory_rows=0`,
combined row `memory_rows=20000 route_hops=63 route_sidecar=64`; caps from the
FrameBudget with its 5 % reserve):

| Run | Draw calls | Triangles | Frame p50 / p99 | pack CPU / wall p99 | lod_build CPU / wall p99 | Caps gem / cyl / hulls / sprites |
|---|---|---|---|---|---|---|
| 1 000 nodes, 1 500 edges, 32 hulls | 7 | 35 942 | 0.43 / 0.93 ms | 0.05 / 0.06 ms | 0.12 / 0.14 ms | 80 / 96 / 32 / — |
| 1 000 nodes, 1 500 edges, no hulls | 6 | 35 016 | 0.44 / 0.93 ms | 0.05 / 0.06 ms | 0.12 / 0.13 ms | 80 / 96 / 0 / — |
| 13 164 nodes, 20 000 edges, 32 hulls | 7 | 94 992 | 2.04 / 2.78 ms | 0.62 / 0.71 ms | 1.11 / 1.29 ms | 75 / 1 / 32 / — |
| 13 164 nodes, 20 000 edges, no hulls | 6 | 94 994 | 2.11 / 2.47 ms | 0.65 / 0.71 ms | 1.15 / 1.30 ms | 80 / 51 / 0 / — |
| combined: + 20k-row cloud + 64-node route (64 sidecar) | 10 | 94 996 | 2.30 / 3.03 ms | 0.65 / 0.73 ms | 1.15 / 1.31 ms | 47 / 5 / 32 / 8 000 |
| 13 164 / 20 000 / 32 hulls **under load** (64 busy loops, load average 38) | 7 | 94 992 | 8.08 / 14.6 ms | **0.91 / 2.52 ms** | **1.64 / 4.47 ms** | 75 / 1 / 32 / — |

**CPU gate: L3 pinning and the warm-up limit (2026-10-07).** The gate failed
intermittently on HP: one cold sweep read pack CPU p99 2.62 ms and lod_build
3.34 ms. Per-frame series from 10 fresh cold runs showed the cause.
- **Not the first build.** Sample 0 (pack 4.9–5.9 ms, LOD 10.7–16.2 ms) is
  already in the skipped warm-up window.
- **What it was.** Pairs of adjacent frames, 3–25 per run, where the
  unchanged pack ran about 8× slower on-CPU (0.50 → 4.2–4.6 ms). Thread CPU ≈
  wall on those frames, so the thread was running, not preempted.
- **The experiment.** Pinned to one L3 domain (`taskset`, 12 CPUs), or to one
  core: 0 spikes in 10 runs, worst sample 0.87 ms, same 0.50 ms median.

The Threadripper 7965WX has four 6-core L3 domains. When the scheduler migrates
the main thread across them, the pack's working set goes cold, and how often
that happens depends on host load. Quest is a single cluster, and the budget is
for the pack itself. So the benchmark pins its main thread to the L3 domain it
starts on: `BinaryProtocolClient.pin_thread_to_l3` → `thread_cpu.rs`
`pin_current_thread_to_l3`, which intersects the domain with the existing cpuset
and reports the result as `cpu_affinity`.

**The live client is pinned too (2026-12-29).** A headset session with 9,909
nodes ran at 50 to 75 fps. One of the causes was this same migration, with
another program busy on four cores. Measured in the real scene on HP (paced at
90 Hz, graph at rest, 500 steps, node and edge build): over 3 ms 60 times as it
was (p99 6.05 ms), once pinned (p99 1.54 ms), at the same 0.9 ms median. With
the graphics card also shared with a layout that ran without end (Codescape
ADR-0006), seen from inside the graph, p95 of the whole frame went from 13.5 to
11.2 ms (11.1 is 90 Hz; one eye on a desktop, not the headset).
`GraphScene._stay_near_the_cache` therefore pins the main thread as the scene
starts, and says so in the log. Threads it starts later inherit the set: the
network workers, splat sorting and loading. The group is the one the thread is
on at that moment and is not chosen again. Off Linux nothing changes, nor where
the group has fewer than four usable CPUs. Not established: the
gain in frames a second in the headset.

The 90-sample warm-up window used to be dropped silently, so nothing limited a
real first-build hitch. Its worst sample is now gated:
`warmup_pack_cpu_ms_max` ≤ 12 ms and `warmup_lod_build_cpu_ms_max` ≤ 33 ms
(about 2× the worst measured first build; 33 ms is three 90 Hz frames). This is
`cpu_gate()` in `perf/benchmark.gd`, and `test_benchmark_cpu_gate.gd` covers a
normal build, a hitch, and a sustained regression.

Self-pinned and unpinned by the runner, 10 fresh cold runs gave:
- 0 pack samples over 2 ms (worst 1.12 ms);
- p99 pack 0.60–0.64 ms and LOD 1.05–1.11 ms;
- warm-up 4.9–5.8 / 10.9–13.2 ms.

In the full sweep every row passes every gate:
- 31–34 calls, 94 542–94 558 triangles, frame p99 2.24–2.78 ms;
- pack p99 ≤ 0.63 ms, LOD p99 ≤ 1.10 ms, worst warm-up 6.2 / 16.4 ms.

The loaded row is the gate's point: wall pack p99 reads 2.52 ms (it would have
failed a wall-clock gate) while the pack's own CPU is 0.91 ms; both CPU gates
pass. The run as a whole fails, correctly, on frame time — a saturated host
really misses 90 fps. Rows with the HUD, controllers and avatars (`extras`)
measure the same scene totals (root viewport) but exceed the global draw-call
and triangle budgets on the HUD canvas's ~1 Hz dirty frames (see the HUD
canvas open item). Reference points on the same rig: all-gem nodes with the
halo pass, 1k nodes = 576 000 triangles; edges as capped cylinders, 1k = 130 030
and 13k = 1 044 370; the per-frame pack before the plans, 5–8 ms p99.

**CPU: per-frame pack plans** (`rust/src/render_store_pack.rs`). Only positions
change from one frame to the next, so the store records once per drawn instance
everything else — slot, packed colour and custom channels, unit-scale size (nodes),
endpoint slots and style (edges) — derived from the full pack's output, and
replays it while a `visual_epoch` is unchanged. Every mutation that can change an
instance's look or the drawn set bumps the epoch (`touch()`); per-frame feeds bump
only on a real change (`upsert` analytics, node kind, agent expiry, label-fade
membership). Edge tiers are chosen from midpoints; near cylinders are transformed
every frame and far ribbons every frame too, in place (they were half per frame until
viz/edge-tracking: half the ribbons were a frame behind their nodes; the full refresh
costs about 0.3 ms more at 20 000 edges on an x86 host), so every edge endpoint is its
node's drawn position of the same frame; any tier change rebuilds the far tier at once.
Per-frame tints that must not invalidate a plan (attention heat) go through
`RenderStore::live_tint`. Steady state allocates nothing (`tests/pack_alloc.rs`,
counting allocator: 79 allocations per frame before, 0 after). GraphScene now runs
both packs every frame; the 45 Hz node/edge alternation (from when GDScript looped
over instances) is gone, so edge ends no longer trail their nodes by a frame.
`examples/lod_pack_profile.rs` measures the dev profile the headset loads: on HP
0.50 ms p50 / 0.52 ms p99 at 13 164 nodes / 20 000 edges.

**The headset runs the debug library.** `visionclaw_xr_gdext.gdextension` maps
the editor (`linux.debug.x86_64`) to `target/debug`, and the desktop-OpenXR launch
is the editor binary. Unoptimised, the 13k node pack alone took 18–20 ms per frame;
the crate's `[profile.dev]` is `opt-level = 2` (debug assertions and overflow
checks kept).

### Overview-first rendering (ADR-2188, 2026-11-06; partial, headless evidence only)
ADR-2188 applies the desktop's overview contract (ADR-2179 P1–P4) to the headset
without bloom. The existing tiers stay, and the far tiers become the overview: no
new MultiMesh was added and the draw-call count is unchanged.

- **Nodes (D1).** The impostor tier (`NodesImpostorMulti`) is pixel-floored. The
  floor is a world size large enough that a node never projects below `min_px` =
  3 px from the main camera, capped at `max_floor_m` = 5 cm, so a node far away
  stays a sized point and does not grow into a blob
  (`materials/node_impostor.gdshader:45-46`, the vertex `grow` term). Up close the
  metric size wins, so an impostor at the 1 m gem boundary matches the gem it
  replaces and there is no LOD pop. The gem tier is unchanged: the nearest
  `NEAR_CAP` 80 within `NEAR_RADIUS_M` 1 m (`scripts/node_lod.gd`), mirrored by
  `OverviewLod.node_tier` (`scripts/overview_lod.gd:96`). The shader maths is mirrored in
  `OverviewLod.impostor_world_size` (`scripts/overview_lod.gd:60`) so GUT can pin it.
- **Edges (D2).** Far ribbons are screen-width: `width_px` = 1.5 px at each end,
  never thinner than the cylinder they stand in for
  (`materials/edge_ribbon.gdshader:33`, `:56`). Their alpha falls with projected
  length, from 1 below 50 px to 0.25 above 150 px (ADR-2181's cosmos.gl defaults),
  measured as the angle the edge subtends at the main camera. Both eyes therefore agree.
  Pixel sizes come from `px_per_rad`, which `GraphScene._update_px_per_rad`
  (`scripts/graph_scene.gd:1805`) sets once a second: in the headset from the
  eye's own projection (`XRInterface.get_projection_for_view(0, …).get_fov()`, the
  horizontal FOV, against the per-eye render width), on the desktop from the camera's
  vertical FOV and the viewport height. The default is 750, about a VIVE Pro eye.
  It is the centre-of-view value, so on an asymmetric eye frustum it is approximate
  (unverified on a headset). The near
  cylinders keep their world width.
- **Edge opacity (ADR-2172 D8).** Solid and dashed links fade together over
  30 seconds, then return to full strength over the next 30. Their tint stays
  steady. Under Settings → Comfort, Reduced motion holds the opacity steady.
- **Edge budget (ADR-2284).** In Show → Labels & size, choose the maximum
  per volume or All. Godot saves separate desktop and headset choices.
  The 20 000 default fits the PRD-008 baseline. Higher values can lower frame
  rate. Each ribbon adds two triangles. Buffers follow the actual draw list.
  Show → Colours has Quality filter, Minimum quality and Hide filtered nodes.
  Hiding drops filtered endpoints before ranking and keeps the original total.
  `ConnectionVolumeSource.dropped_edges` (`scripts/connection_volume_source.gd:224`)
  counts both causes, the ceiling and edges whose end is not drawn.
  `GraphScene._update_edge_readout` (`scripts/graph_scene.gd:1918`) shows
  "Edges N of M drawn" in the HUD header (`EdgeBadge`,
  `set_edge_readout`) whenever any are dropped, and touches the HUD only
  when a count changes. M counts the edges with both ends inside a shown volume's
  class mask (knowledge↔knowledge, ontology↔ontology, codescape); an edge between
  two classes belongs to no volume, so it is neither drawn nor counted here. On a
  graph whose intra-volume edges reach the ADR's 145 692 it would read "Edges
  20 000 of 145 692 drawn" (heaviest first): drawing them all would need about 291k
  ribbon triangles, about three times the budget.
- **No bloom (D3).** `glow_enabled = false` stands (`scenes/GraphScene.tscn:93`,
  Invariant 2). Emphasis is colour (lifted toward white), size (×1.35) and an
  opaque outline ring on the impostor. The additive halo quad (`NodesHaloMulti`)
  and the `beat_pulse` emission are emissive geometry, not post-process; they are
  unchanged except that a greyed node draws no halo
  (`materials/node_halo_quad.gdshader:68`).
- **Highlight mask (D4).** Rust keeps one byte per render-store slot
  (`rust/src/highlight.rs`), with bits SELECTED 1, HOVERED 2, SEARCH_HIT 4,
  FILTERED_OUT 8 and FOCUS_NEIGHBOUR 16. `level` folds the byte into ADR-2183's
  0 / 1 / 2 (`highlight.rs:50`): selected or hovered outranks a filter, and a filter
  outranks search and neighbours. The mask is applied on the per-frame pack path
  after the plan records the unmasked instance (`highlight::apply`,
  `rust/src/render_store_pack.rs:164`, `:241`), so a hover or selection write never
  bumps `visual_epoch`. The far ribbons re-emit their custom channel once per mask
  version (`render_store_pack.rs:431-432`). Node `custom.a`, previously a constant
  1, carries the level, and edge `custom.r` flags a greyed end; the edge shaders
  draw that edge at `grey_alpha` 0.3 of its alpha (`materials/edge_flow.gdshader:23`).
  The stride is still 16 (Invariant 3).
  - **Writers.** The received `nodeFilter` now writes FILTERED_OUT in
    `refresh_filter` (`rust/src/render_store.rs:2624`) instead of removing nodes. `HighlightWriter` (`scripts/highlight_writer.gd:37`)
    writes the other bits from the scene, deduplicated:
    - selection and its direct neighbours (≤ 64, found in one Rust pass,
      `neighbours_of`) on select and clear (`graph_scene.gd:2009`);
    - hover, held 250 ms after the ray leaves. It needs no trigger: a free hand's ray is
      tested every fourth frame (`GraphScene._update_hover`, about 1.5 ms at 13,000 nodes),
      in any drawn volume, silently;
    - query variables as search hits at the label cadence (`graph_scene.gd:1973`).
  - **Greyed nodes** get no label (`rank_label_candidates`, `render_store.rs:1553`)
    and no hull (`render_store.rs:2631`), and are not search hits.
  - **What still removes** (ADR-2183 D4): the fold plan (`fold_hidden`), the server
    visibility filter, the server-side `nodeFilter.enabled` ("Filter on server
    (hides nodes)" in ADR-2189's Explore › Filters), and population scoping: the HUD
    type show/hide filter (Show › In view, `set_type_visible`), which ADR-2189
    §5 keeps as removal.
  - **Cross-volume links** follow the edge drawn test, so a link to a greyed end is
    drawn.
- **Node size per volume.** The base radius is 13 % of the mean node spacing in the
  box, `0.13 × shortest side × n^(-1/3)`, between 4 mm and the former fixed 3 cm
  (`ConnectionVolumeSource.radius_for`), times the HUD's Node size: 84 nodes in a 1 m
  box keep about 3 cm, 9,604 get 6 mm. It moves only when the target is more than 10 %
  away, so the pack plan holds. The pick (radius + 2 cm, or 1.5 degrees if more), the focus
  ring, the selection marks and the labels read the same value. Links end at node
  centres and use no radius.
- **Label budget (D5).** Labels are chosen by priority, not proximity
  (`GraphScene._update_proximity_labels` in `scripts/graph_scene.gd`; the choice in
  `rust/src/title_pick.rs`; the numbers in `scripts/label_budget.gd`). Four times a second, never in
  the step that places the badges.
  - **Candidates.** For every visible, online volume, up to 192 of its own nodes within
    1.5 m, in that volume's frame. The class filter runs before the cap
    (`title_candidates`), so one volume's crowd cannot starve another's.
  - **Order.** Pinned nodes first (held, selected and hovered, in any volume; at most 4,
    with their detail line), then query variables, then the focused volume's nodes, then
    the other volumes in turn. Within a volume they are ranked (centrality, then degree,
    then id; greyed and unlabelled dropped). Nodes more than
    55° off the view direction are left out, and so is a title whose rectangle would
    print over one already chosen.
  - **Placement.** A title stands above its node's drawn sphere and level with the
    sphere's near face (`stand_off`), so its own node never covers it.
    Titles keep the depth test: a nearer node can still pass in front of one.
  - **Budget.** `DEFAULT_BUDGET` is 8 (`label_budget.gd`), against the desktop's
    40 + 40 + 100 (ADR-2186 D1). Legibility sets it: 1.9 cm titles crowd beyond about
    eight in the central field. The pool stays at 12 anchors. The fade runs from full at
    1 m to zero at 1.5 m, outline and letters together.
  - **One draw call.** A Label3D costs two calls, outline and letters, not one as this
    section used to say. `scripts/text_batch.gd` draws every Label3D of the group
    `batched_text` (node labels, agent badges, people's names, the selected node's name and
    the names over nodes somebody at a desk holds) in one, from a distance-field atlas of the
    HUD's font, which is Label3D's own with ✓, ⚙, → and other marks added. The nodes stay
    Label3Ds to the code that writes them. A text with even one letter that font lacks
    (Chinese, Devanagari, Thai, Georgian, an emoji) draws itself whole, with the system's fonts,
    at two calls, which the frame budget counts. The far texts come first in the call and the
    near ones over them, sorted again when the wearer has walked round.
  - **The atlas** holds 640 letters (10 MB). ASCII and the marks are drawn when the scene loads. Others
    are drawn on a worker thread, as one takes milliseconds: first those a text waits for, then
    Latin with its accents, Greek and Cyrillic, about 400 in the first seconds. A label whose new text has letters
    still to come shows its old text until then, unless it was hidden or has jumped to another
    node. When the atlas is full, letters that no text on show uses give up their room. A text
    that finds none draws itself, and is tried again every 90 frames.
  - **What is lost by one call.** It has one place in the order of see-through things, after
    the spheres' glow, the agents' beams, the memory cloud and the boxes. So a glow or a beam
    that stands in front of a text does not dim it: the text reads as if it were nearer. Solid
    things (nodes, bodies) still hide what is behind them. Drawing each text in its own place
    would take a call for each.
  - **Near the wearer.** No badge, person's name or node label fills more than 2.5° in the
    height of its letters or 25° in the length of its longest line: nearer than that it
    stops growing (`TextBatch.near_scale`). For a badge that is at 0.8 m, for a node title at 0.44 m.
    This holds for a text that draws itself too. Twenty letters at their full 2.5° are already
    about 19° wide; from about 26 the width decides. A long line never takes the letters under
    1.2°, so past about 40 letters it runs wider than 25°.
    An agent's task line fades out between 0.6 and 0.35 m; a line that says who somebody is does not.
  - **See-through.** Only pinned labels and those within 0.5 m
    (`LabelBudget.SPHERE_FADE_M`, the old proximity reach) switch their node to the
    30 % see-through pass, so a sphere at arm's length does not hide the titles behind
    it. The ranked hubs further out stay opaque.
- **Caps audit (P4).** The node readout sums the rendered instances in
  visible volumes. It includes near, far and fading nodes and excludes halos.
  - The near tiers (`NEAR_CAP` 80, `NEAR_EDGE_CAP` 96) are LOD: every node and edge
    is still drawn.
  - The memory cloud's 8 000 sprites and 32 hulls are already reported ("Memory:
    drawn of sampled") or bounded by design.
  - `HIGHLIGHT_MAX` 16 selection markers (`graph_scene.gd:241`); `TOP_LABELS_COUNT`
    10, `EXPAND_LIMIT` 25, `QUERY_PREVIEW_LIMIT` 24 and `PLANE_LIMIT` 24 bound
    menus and results, not the graph draw.
- **Evidence and what is unverified.** All evidence is headless GUT and Rust tests
  on agentbox (the container has no GL stack, so the CI Xvfb GL run was not
  reproduced): GUT 55/55 scripts, 640 tests, 637 passing, 3 GL-only pending; Rust
  697 passed, 0 failed. Headless Godot does not compile shaders.
  `tests/unit/test_overview_lod.gd` pins the shader uniform defaults against the
  GDScript mirror, but shader compilation, visual quality and the 90 fps budget with
  this path on are **unverified** until CI's GL run and a headset receipt.

### Desktop parity: domain colour, settings sync, cluster hulls (2026-10-07)
Three desktop behaviours ported under the existing invariants (audit WP1, WP2,
WP4). Rust owns every rule; `scripts/graph_parity.gd` is the only scene-side
owner and GraphScene forwards it two hooks (`handle_control`, `route_text`).

- **Domain palette (default).** `domain_palette.rs` is a deliberate copy of
  `client/src/features/graph/utils/domainColors.ts` (`DOMAIN_COLORS`,
  `getDomainColor` alias rules, fallback `#90A4AE`) plus the `GemNodes.tsx` hub
  lift (saturation `+min(cc/30, 0.1)` ≤ 0.95, lightness `+min(cc/40, 0.06)` ≤ 0.8;
  no authority term — the XR wire has none). The lift runs in three.js's
  *linear* HSL and is returned sRGB-encoded, matching what the desktop displays;
  ground-truth hexes come from the worktree's three.js 0.183.0.
  `tests/domain_palette_parity.rs` parses the TS file **and** `hud_legend.gd`'s
  `KEY_DOMAIN_SWATCHES` / `KEY_HULL_SWATCHES`, so the table, its desktop source
  and the Legend cannot drift apart. Domain comes from `initialGraphLoad`
  `metadata.domain ?? metadata.source_domain`. Precedence is unchanged: query
  mark, then agent status, then the base colour; the anomaly red blend applies
  in both modes (`render_store::anomaly_blend`). Show › Colours ›
  **Colour nodes by** switches the base colour.
- **Inbound settings and filter sync.** `settings_sync.rs` mirrors
  `textMessageHandler.ts`: `settingsUpdated` (ADR-2047) is dropped when its
  timestamp is ≤ the last applied for that category, or when `updatedBy` is this
  session's pubkey (`set_own_pubkey`); `nodeFilter` is applied to the render
  store's draw domain with the desktop `useGraphFiltering` predicate (linked_page
  gate, quality `quality_score ?? quality ?? qualityScore` else `min(1, degree/10)`,
  authority else 1.0, AND/OR — note the desktop/server OR mode admits everything
  when only one check is on); agents are never filtered. Since ADR-2188 D4 (2026-11-06) a node the filter
  excludes is **greyed out, not removed**: it stays drawn with its edges, which are
  drawn at reduced alpha, and it drops only from search hits, labels and hulls (see
  *Overview-first rendering*). `physics` triggers a `GET
  /api/settings/physics` whose body updates the HUD's tracked values (repelK,
  restLength, Hierarchy, shells, planes, 3D/Flat) — this closes the old one-way
  write, where a peer's change left stale button faces. The read waits while a
  local write is in flight. `graphUpdated` is coalesced by `RefetchGate` into
  `requestInitialData`, held to the server's 30 s per-connection cooldown
  (`position_updates.rs:382`) so the last change is never dropped. Receipt never
  writes back; writes stay on the HUD-press NIP-98 path (Invariant 6).
- **Community core hulls and labels (ADR-2206, not yet in XR).** The desktop now
  draws a community hull around its *core* members only (`coreIds` from
  `GET /api/analytics/communities/labels`) and names it at the core centroid.
  XR keeps the `cluster_id` / `communityFallback` rules below until a follow-up:
  it would fetch the same endpoint, take centroids from its 3,000-node subset
  (core members absent from the subset are skipped; a community with fewer than
  four resident core members gets a label chip only), and draw each label as one
  billboard from the existing label budget. Nothing in the endpoint is
  desktop-specific.
- **Cluster hulls.** `hulls.rs` follows `ClusterHulls.tsx`: group by
  `cluster_id` (V3 offset 36) when any node has one, otherwise — only in
  *Communities* mode, the desktop's opt-in `communityFallback` — by Louvain
  community; drop clusters < 4, keep the 32 largest; pad 15 % from the centroid;
  extrude flat clusters ±35 along the thinnest axis; desktop palettes
  (`GPU_CLUSTER_COLORS`, community HSL in linear space). Each cluster is reduced
  to its extreme points along 64 fixed directions, so a hull is ≤ 124 triangles
  and the layer ≤ 3 968; all hulls are one `ArrayMesh` surface under `GraphRoot`
  (**one draw call**), drawn by `materials/cluster_hull.gdshader` (unshaded,
  `blend_mix`, no depth write, double-sided, opacity 0.08 plus a fresnel edge —
  no post-process, no screen texture). Only drawn nodes are hulled. The scene
  polls at 2 Hz and Rust skips the build unless a drawn position moved ≥ 1
  server unit. HUD **Hulls: Off / Clusters / Communities** cycles the source;
  without a server clustering run, *Clusters* honestly shows nothing (ADR-031 D6).
  Measured on HP (Godot 4.6.1, opengl3, `perf/benchmark_scene.tscn` at the 32-hull
  cap): draw calls 6 → 7, triangles +926.

## Known divergences & open items
- **project.godot vs runtime.** `config/features` still says Godot 4.3 / Forward
  Mobile; the working build is 4.6.1-stable Compatibility. The header comment was
  corrected in text on 2026-10-07 (it now states the verified runtime). The array
  itself stays open: it is editor-managed metadata (4.6.1 `--import` on HP leaves
  the file byte-identical), and its renderer tag is the Quest renderer decision
  (`rendering_method.mobile` is now `gl_compatibility` under ADR-2242, which is only
  proposed), which still wants a headset receipt (Invariant 1). Documented in `xr-client/README.md:15-18`
  as well as here.
- **Benchmark triangle budget — Resolved 2026-10-07.** It failed at baseline
  (576 000 triangles for 1 000 gem nodes; 1.04 M at 13k nodes once edges were
  drawn). The halo quad layer and the node and edge LOD above bring every
  benchmark run under 100k with ≤ 6 draw calls.
- **Instance colour convention — Corrected 2026-10-07.** Version 0.1.4 said the
  gem material showed instance colours lighter than their sRGB swatch. That was
  inferred from the StandardMaterial flags, not measured, and it is wrong: on HP
  (Godot 4.6.1, Compatibility/opengl3) unlit `gem.tres` renders `#646b9f` as exactly
  `#646b9f` on both a SubViewport and the root window, with `vertex_color_is_srgb`
  off *or* on. Instance colours pass through unchanged, so the palette hexes, the
  Key swatches and the desktop's displayed colours already agree. The convention is
  "COLOR is used raw"; `tests/unit/test_instance_color_space.gd` renders the gem,
  the impostor and the hull shader under GL and compares pixels with the hex
  (pending under the headless dummy renderer, enforced in CI's Xvfb job). The OpenXR
  swapchain path is not measured here and needs a headset check.
- **GUT on Godot 4.6 — Resolved 2026-10-07.** GUT 9.3.x does not compile on
  Godot ≥ 4.5 (its `Logger` shadows the new native class), and GUT 9.7.x is the
  Godot 4.7 line (`godot_4_7` branch): on 4.6.1 it logs two Parse Errors
  (`godot_singletons.gd:5` names the 4.7-only `AccessibilityServer`;
  `stub_params.gd:16` returns null as `StringName`). GUT **9.6.1** — upstream tag
  `v9.6.1`, commit `c80954f4`, the Godot 4.6 line on `main` — is vendored in
  `xr-client/addons/gut/` (provenance in `addons/README.md`) and logs none. GUT
  skips a script that fails to parse and still exits 0 (shown on HP: a broken
  test file left GUT at exit 0), so `tests/gut_guard.sh` fails CI on any
  Parse/Compile Error in the import or GUT logs, or when GUT's `Scripts N` differs
  from the `test_*.gd` files on disk. On HP: 26/26 scripts, 182/182 under GL.
- **Quest 3 is unmeasured.** Quest 3 is the sole *ship* target
  (`project.godot:2`, README) but the APK is **unbuilt**. The arm64 library builds and the
  export reaches Gradle, which needs Android SDK packages the build host lacks
  (`xr-client/android-export-template-config.txt`).
  The 90 fps figure (13,164 nodes / 145,692 edges) was validated only on VIVE Pro
  + dual-RTX-6000 desktop OpenXR (README line 226). No Quest performance number
  exists. Legacy PRD-008 treats Quest as the primary; that is aspirational.
- **LiveKit / spatial voice incomplete.** (Calls between people. Hold to talk, ADR-2262, is separate and carries no voice to another person.) `SpatialVoiceRouter`
  (`webrtc_audio.rs`) owns only the routing maths and per-avatar position map;
  the livekit-android AAR media transport (PRD-008 §5.5) that would consume it is
  not wired on any built target (`webrtc_audio.rs:1-5`). Voice is design-complete,
  transport-absent. Proposed, not
  implemented: ADR-2160 (a space's call is a LiveKit room admitted by the presence
  handshake, spatialised on the client from `0x43` poses). **Deferred by the operator
  (2026-10-30): voice is not allowed for now; nothing of ADR-2160 is built.**
- **Query Execute is implemented; runtime acceptance remains open.**
  `query_builder.gd:EXECUTE_ENABLED` is true; `graph_scene.gd` posts to
  `/api/graph/query/pattern` and builds result planes. Server correctness and
  user-visible denied/error states require verification.
- **`?token=` — Resolved — ADR-2076 (2026-09-05).** The XR client no longer sends
  a query token: `with_token`, the `token` parameter of `spawn_graph_stream` /
  `graph_pump` / `connect_to_url`, and the `XR_GRAPH_TOKEN` plumbing in
  `graph_scene.gd` are deleted. `XR_NOSTR_SECRET` and the NIP-98 `authenticate`
  frame are the only graph-socket credential. The *server* still accepts the
  query form for other clients — that remains an open divergence owned by the
  wire/core domains (`docs/BASELINE-architecture.md:217`).
- **No development sign-in.** The headset signs with its own key (NIP-98) or sends no
  `Authorization` (ADR-2242). Without a key every server-routed HUD write
  (View 3D/Flat, Spheres and their distance, Spread, Motion, Planes, Radial, Layout Mode, Reset)
  is refused unless a developer's backend runs with `VISIONCLAW_DEV_MODE=1` (**ADR-2039**, off by
  default in every profile). The HUD says why and what to do; a standalone headset also says so
  when it connects.
- **Legend (2026-09-08).** A colour swatch key (`hud_legend.gd`)
  mirrors the live palette: community hue / anomaly / query marks
  (`render_store.rs`), agent status halo + Swarm dot (`SWARM_STATUS_COLORS`),
  edge tints (`edge_flow.gdshader`), wand ray + panel states, avatar states.
  The swatch constants are duplicated from their sources by design (same
  posture as `SWARM_STATUS_COLORS`); a palette change must update both. Since
  2026-10-07 the Key also lists the domain palette (default colour mode) and the
  hull palette, and those two tables are parity-tested from Rust.
- **Memory cloud — not yet seen in a headset.** The layers are exercised by
  GUT on Godot 4.6.1 (HP) and by screenshots in a desktop GL window
  (`tests/visual/memory_cloud_capture.gd`). Stereo agreement of the main-camera
  billboards, sprite legibility at fit scale, label reach and the route's
  additive brightness need a VIVE Pro session. The server relay of `memoryRoute`
  and the desktop sender are owned by the beat-clock relay work (WP5).
- **Legacy ADR status.** ADR-071 (Godot-rust replacement), ADR-136 (VIVE
  validation target), ADR-140 (swarm pillars), ADR-141 (constrained layout) are
  cited as evidence; treat this document as authority where they conflict.

## Menus of the headset (ADR-2270, proposed; sections shared by ADR-2189)

The desktop's settings are divided into seven sections, kept in `data/ia.json`, which
`client/scripts/emit-settings-manifest.ts` generates from the desktop's registry; never edit it by hand.
The headset reads it (`hud_ia.gd` `load_doc`, with a built-in copy if the file is damaged) but has six places
of its own (`PLACES`), each page of which names the sections its controls belong to.

  | Place | Pages | Desktop section |
  |---|---|---|
  | Show | In view · Boxes · Colours · Labels & size · Legend | Layers, Encode, Look |
  | Find | By name · Memory · Query · Questions (only where the server offers them) | Explore |
  | Agents | Now · Options | Agents & Governance |
  | Room | (one page) | System |
  | Layout | Arrange · Shape · Forces | Layout |
  | Settings | Comfort · Voice & beat · Server · Help · About | System, Look |

- **On every page.** Connection and room at the top; **Back**, **Fit view**, **Mute** and **Legend** below. The line beside them
  says what the control pointed at does, or what has just gone wrong and what to do. The Agents tab counts who waits for the wearer.
- **Back** (`back_history.gd`) undoes the last jump, Enter, Fit view or box brought to the front, made by hand or voice, up to twelve of them, always in
  the dark. It undoes only what that step changed: boxes moved or sized and a turn or scale made since stay, and a step that has been
  overtaken by hand is passed over (`tests/unit/test_back.gd`). The button's hint names the step a press undoes; should another way have
  overtaken it unseen, the press puts the hint right and moves nothing. Fitting a view that is fitted is no step. It is refused while a node is held or the view changes.
- **Names go with their node** (`same_node`, `tests/unit/test_stale_names.gd`). A node's number belongs to one topology, so whatever keeps a node for later keeps its
  name and page too, and shows and uses it only while the present graph has that node under that number: Back's hint, the rows of Find, marks,
  pins, the open page, notices, the node menu. The search in Find is asked again of each new graph. Another server clears all of it, and the cases and
  memory answers too.
- **For everyone.** Reset layout always takes two presses. Agent demo and Arrange round it take one only when the
  room has said that nobody else is in it, else two: while it is not connected or has not answered, others may be there, and the button, the
  header and the Room place say so. Layout mode, Rest when settled, rings and forces take one and say "for everyone".
- **Fit view** undoes the two-hand turn and scale, which Reset layout leaves alone, and refits the box in focus. It does not touch
  the physics layout. In a room it puts the room back to its own size and place, in the dark, and the ring keeps its own turn and scale.
- **A state** always looks the same: name left, sign and word right (☑ On, ☐ Off, a value, or a dash and why not). The chosen place and
  page have a bar under their word.
- **Agents › Now** lists cases to decide, then blocked agents, then those with no word for a while ("may be waiting for its user"),
  then those at work, idle and done.
- **Room** has who is there and the rooms by name: the main room, the one this headset is set up for, those joined since the start. No
  server or client keeps names of rooms, so others are called by the end of their id. An id is typed by its last twelve characters.
- **Scope.** The Layout pages show `ia.json`'s words for what is shared, "Changes the layout for everyone".
- **At a node** (`node_menu.gd`, `radial_menu.gd`): Open page above, Go there upper right, Relations lower right, Close below, Mark for query
  lower left, Pin left, Arrange round it upper left. An action that makes no sense leaves its place empty; one that is refused says why. The
  node stays visible in the middle, its name below it. The menu stands on the way to the node, at most 2 m off, always as large to the eye.
  Relations and the best-connected nodes are lists of whole names, six at a time.
- **Pins** are for everyone. The headset asks, shows "asking…" and believes the server's answer; after eight seconds without one it says so. It
  knows only the pins it set itself since it connected, because the server does not send it any others.
- **Find > Questions** (ADR-2282, proposed; `hud_candidates.gd`, `rust/src/candidates.rs`) is there only while the server offers it. It shows
  one possible gap in the graph at a time, worded as a question, blind until the wearer has given a verdict. The first verdict takes two
  presses, a revision one, and neither counts within 0.8 s of what it is about appearing. While a question is open its pages that are drawn
  carry a mark (`candidate_mark.gd`, one draw call, and one small pass per physics step while a question is marked, the wearer's or the room's): a ring broken in four places, a dotted row with a gap and a "?" where something may be
  missing, a "?" beside a recorded link in question. The mark is no link: it cannot be picked and is in no count, filter or path. Proposals,
  erasing one's verdicts and loading runs stay at the desk; the server refuses the last two to a headset's key. The mark is drawn over the titles, its "?" on a dark
  disc.
  In a shared room a fourth button shows the room that the question is open, and takes that back; closing the question, another question,
  leaving the room or losing the connection takes it back too, a verdict does not. Only its identifier goes out, and only to Editors who
  may see it. A question that somebody else shows is fetched with this headset's own key once it has stood for a moment, is marked, and is
  named with "Open the room's question"; if the server does not give it, nothing is said. A room can make a headset fetch 20 questions a
  minute (`ROOM_FETCHES`, `candidates/room.rs`); answers are kept for a minute after a question is taken back, and one more is named with "open it
  yourself to read it" until the minute is over. What the wearer opens is not counted. A verdict given in a room names the room. No
  headset evidence yet.
  While a node that stands for a page is selected and no question is open, a row of two buttons goes between all questions and those that
  name the page, with their number (ADR-2282, point 9). They are picked out of the list the headset has. Selecting, counting and
  narrowing send nothing to the server for this; opening a question and reading on send what they always sent, so the server sees which questions are
  opened and could notice that they share a page. "So far" says that the list was not read to its end. Next ends at the last question about the
  page; "More questions" beside the two buttons asks for the next 20 and opens nothing. It uses the usual ray press. A question that is not
  found makes the headset ask for the list once more: if that is gone too, so is the page.

### Sizes

Designed for the panel 1.0 m away: 1 px is 1.09 mm, 0.063 degrees. At 0.46 m for a bare hand it is 0.46 of the size, so the same to the eye.

  | | Here | Guidance |
  |---|---|---|
  | Main text | 28 px, 1.75° | Meta: 14 px at least, 18 px and more is comfortable |
  | Smallest text | 22 px, 1.4°; long hints down to 18 px, 1.1°. A longer notice is shown whole above the actions | the same |
  | Control | 64 px high, 4.0°, 32 mm at the finger, keys and names in a list too | Meta: 48 dp (22 mm), 2.5 to 3° for a hand's ray |
  | Distance | 1.0 m for a ray, 0.46 m for a finger | Meta: 1 m and more; 42 to 46 cm; not 0.5 to 0.8 m |
  | Contrast | 4.5:1 or more for all text, tested | Meta: 4.5:1, large text and signs 3:1 |

Guidance as read on 2026-12-24 at developers.meta.com/horizon/design (typography, hit targets, hands, accessibility). The degrees of text are worked
out here, not Meta's. No figure of Khronos for text or targets was found. Nobody has judged these sizes in a headset.

### What the controls do

- **New headset controls (audit finding 13).** All are handled in
  `graph_scene.gd:1991` and persisted in `xr_prefs.cfg` (`xr_prefs.gd:156`).
  - Label budget: 0–8 in steps of 2, never past the pool's ranked budget (ADR-2188 D5).
  - Label text size: 0.75–2×. It scales `Label3D.pixel_size` and the detail offset,
    and widens the label collision grid with the text.
  - Gaze dwell: 400–800 ms in 100 ms steps, set in the Rust selection arbiter
    (`rust/src/selection.rs:280` `set_dwell_ms`, clamped to its band).
  - Haptics on or off. It gates every controller pulse, including the beat-tap pulse.
  - The stored values are re-applied on boot (`graph_scene.gd:2236`).
  - Reduce motion, Low-cost visuals and the VisionClaw colour mode now persist too.
    An explicit `XR_REDUCED_MOTION` / `XR_VISUAL_QUALITY` launch value still wins.
  - Under GUT these view preferences are inert unless a test sets
    `XrPrefs.path_override`, so one test's toggle cannot change the next scene's
    defaults.
- **Not built, or decided otherwise.**
  - **Dials.** XR has Spread, Motion and, for
    Labels, "Overview labels". There is no Glow or Atmosphere stepper: the headset draws no
    bloom (Invariant 2) and none of the scene effects, so either would change only what
    others see. Whether to add them is open.
    A press of Motion moves speed, damping and temperature by a tenth of each one's range on the
    dial, and pressing back writes the numbers it started from (`physics_fields.gd`, ADR-2263).
    The rule and the ranges are the shared table's (`physics_fields::MOTION`, ADR-2272), which the
    desktop's dial reads too.
  - **Persistence.** The HUD position does not persist; there is no clean grab-release
    hook to save it from. Layout mode is deliberately not persisted: it POSTs
    `/api/layout/mode`, which is shared, so re-applying it on boot would change every
    viewer's layout.
  - **The desktop's five `xr.*` settings** (`enabled`, `quality`, `renderScale`,
    `enableHandTracking`, `enableHaptics`) were never read here. Haptics is now a
    headset-local preference. Render scale is a genuine headset concern, but it
    acts directly on the 90 fps budget, so it is left unwired until it can be
    measured on a headset.
  - **ADR-2189 §5 "Hide filtered nodes".** XR honours the server-side
    `nodeFilter.enabled` ("Filter on server (hides nodes)") by receiving fewer
    nodes. A received filter greys out what does arrive.

## Being implemented (ADR-2158, ADR-2159, ADR-2164; accepted 2026-10-30, not built): volumes, concurrent backends and code links

The operator accepted these on 2026-10-30 for implementation. Nothing below exists in `xr-client/` at `00669b7a2`. The Transport and Codescape sections and the Invariants above describe the current client, with one scene and one backend, and they stay correct until the code lands. Phase-1 file ownership and APIs are in `docs/proposals/spatial-rooms/XR-PHASE1-CONTRACT.md`.

- **Spatial volumes (ADR-2158).**
  - **The contract.** `SpatialVolume` is a GDScript contract modelled on `XR_EXT_spatial_container`. A volume has bounds, a `bounded` or `immersive` mode, and visible, interactable and closed states. Every change is a request, answered by a granted or denied signal, and the runtime may change bounds at any time.
  - **Emulated volumes.** `EmulatedVolume` works on every runtime, and every graph volume is emulated.
  - **Native container arm.**
    - Godot 4.8 exposes one main spatial container. When the arm is active, the whole arrangement of emulated volumes sits inside that container, and the container's bounds drive the arrangement's fit.
    - The arm is switched by `visionclaw/xr/native_spatial_container`: off by default, honoured only on Android exports, and never on desktop exports. Godot reads its own container setting when OpenXR initialises, so the arm is a build-time choice.
    - It falls back to plain emulated volumes immediately in any of these cases, and never leaves the session idle:
      - the setting is off;
      - the engine is older than 4.8;
      - the extension is missing or disabled;
      - the runtime lacks `XR_EXT_spatial_container`;
      - the container is not active within 3 s;
      - the container is closed.
    - No runtime we own supports the extension (SteamVR on the HP has no `XR_EXT_spatial_*`; Android XR only), so the arm ships unverified.
- **Trial E3.**
  - **Volumes.** There are three emulated volumes:
    - knowledge at −60°, split by node kind from the one VisionClaw stream;
    - ontology at +60°, from the same stream;
    - the Codescape estate graph at 0°, front centre, from a second connection.

    The memory cloud stays world furniture at 180°.
  - **Fit rules.** Scale by `min_i(bounds_i / content_i)`, ignoring any axis whose content extent is below 1e-6, over the content's full extent. Centre at the volume origin, keep 1:1 in immersive mode, and ease on `bounds_changed`.
  - **Acceptance.** These come from the plan:
    - **E7:** no node centre lies outside its box;
    - **E8:** 90 Hz on the VIVE;
    - **E9:** a Codescape `nodeDrag` is refused locally (a VisionClaw `nodeDrag`, from knowledge or ontology, is not: ADR-2172).
- **Volume interactions (UX contract, built 2026-10-30 on `xr/ux-wire`).** The wand acts on any box, not only the knowledge overlay. Precedence is decided by pure statics, so GUT covers it (`tests/unit/test_volume_ux.gd`).

  | Input | Target | Effect | Code |
  |---|---|---|---|
  | Teleport (top-labels list, swarm roster) | a node, in the box that draws it | refused while a node is held; a 0.5 s glide; with Reduce motion on, one cut while the portal dim is fully dark, refused during a room transition | `_teleport_to_node`, `SpacePortals.change_in_dark` |
  | Menu or A/X held 0.6 s | anywhere | brings the HUD 1 m in front of the eyes, upright; the panel never moves by itself. An approval or a page that opens while it is out of view ticks both hands and shows a line in the lower view for up to 8 s | `graph_scene.gd` `summon_hud`, `_cue_hud` |
  | Menu or A/X | node in any VisionClaw box | node menu, placed at the node in its own box; relations and expansion follow that box's connection. Empty space opens a list of the best-connected nodes to go to; a Codescape node says the menu is not available there | `graph_scene.gd` `_open_radial_on_target` |
  | Trigger (on at 0.7, off below 0.4, once per press) | HUD or radial menu | button press; never reaches the boxes | `graph_scene.gd` `_update_presses`, `resolve_trigger` |
  | Trigger | agent body (ray within 5 cm), nearer than any node or link | select the agent; the node behind is neither selected nor grabbed. With no node or link under the ray an agent is picked within 20 cm | `graph_scene.gd` `trigger_pick`, `selection.rs` |
  | Trigger | drawn link, nearer than any node | follow it: the far end's box (the end farther from the hit, `link_picker.gd` `far_end`) is focused, its node selected, the box brought to the front, the link and both ends highlighted | `graph_scene.gd:530` `apply_trigger` |
  | Trigger | node in any visible, online box | select it (in the knowledge box the node the Rust drag holds is the selection), focus its box, highlight it, its links and their counterparts; label from that box's own connection on the HUD status line and above the node | `graph_scene.gd:552` `select_volume_node` |
  | Trigger | node in a VisionClaw box (knowledge or ontology) | as above, and after 0.3 s or 5 cm (2 degrees when far) of movement (ADR-2263) the node drag runs for that hand, to that box's connection and through that box's Content transform (ADR-2172); a Codescape node only selects (E9) | `graph_scene.gd` `claim_blocks_drag`, `_begin_grab` |
  | Trigger | box frame, no node under the ray | focus the box (same as HUD `volume_focus:<id>`) | `graph_scene.gd` `trigger_pick` |
  | Grip squeezed near the HUD panel | HUD | carry the HUD (wins first). A hand already closed when it arrives does not, nor does any hand while a box grip is pending or held | `_update_hud_grab` |
  | Grip, one hand, held 0.15 s | corner handle (ray within 4 cm) | resize the box, symmetric about its origin | `graph_scene.gd:751` `begin_box_grip` |
  | Grip, one hand, held 0.15 s | box frame | move that one box with the grabbed ray point; it keeps its rotation and leaves its ring slot | `graph_scene.gd:788` `drive_box_grip` |
  | Both grips | anywhere, in the ring view and inside an entered room; not while the view is dark for a change, and not with grips closed since before a change of space, a dark moment, or the headset losing focus or being taken off: one must open first | move, turn and scale the whole arrangement, or the room with its portals; a held box blocks it, and a second grip inside the 0.15 s grace gives the press to it | `_update_two_hand_manip` |
  | Show › Boxes **To front** | focused box | eases to the 0° slot over 0.35 s (at once with Reduce motion on); the box there takes the vacated slot; unit scale always | `volume_arrangement.gd:208` `bring_to_front` |
  | Layout › Arrange **Reset layout** | all boxes | pressed twice (ADR-2263): any hold ends, ring slots and default bounds are restored (local, for any focused volume), then the gated physics reset | `graph_scene.gd:815` `reset_volume_layout` |
  | Show › Boxes **Enter** / **Leave** (ADR-2166) | focused box | **Enter**: that box becomes a room centred on the user, of the size set in Show › In view (60 × 30 × 60 m by default, ADR-2271), and the other boxes become portals on a ring outside it (swap if already inside another); **Leave** restores the ring exactly. Refused (nothing changes) when the native arm is active or the box is closed, hidden or offline | `graph_scene.gd:1695` `enter_volume_space`, `space_portals.gd:301` `enter` |

- **Node grab in any VisionClaw volume, with both hands (ADR-2172; headless GUT only, no headset run).**
  - **Pull a node closer.** Hold the trigger on a Knowledge or Ontology node. On the same wand, touch the lower half of the Vive pad or pull the stick back. Push forward to send it away. Lift your thumb or centre the stick to stop. Releasing the trigger returns the node to simulation. This is a normal shared drag.
  - **Orange text in the ontology trial.** Selecting a node shows one short phrase from another field below it, followed by the source page. It stays still while you read. With no confident match the line stays empty. The white name and HUD selection remain available.
  - **Local trial setup.** Run `python3 xr-client/tools/ontology_phrases.py chooser.json chosen.tsv > phrases.json` with the single-node trial's public-page chooser output. Set `XR_ONTOLOGY_PHRASES` to the absolute path on the headset host before launch. Refresh the snapshot when the public corpus changes. Keep it outside the repository. Unset the variable to disable the trial.
  - **Same nodes.** Knowledge and ontology are two filtered views of one `visionclaw` connection and one render store: a node has one wire id, sits in exactly one volume (class mask `0b0001` or `0b0010`), and is simulated once by the server. A drag therefore maps to the server exactly as before: `nodeDragStart/Update/End` for that id, on the volume's own connection. The server's drag handler takes only the id and a position, with no volume or class parameter.
  - **Per hand.** Each hand holds at most one node (`_grab_id`, `_grab_vol`, `_grab_dist`, `_grab_target`, index 0 left and 1 right); releasing one leaves the other held. One node cannot be held by both hands. The Rust `hunt_grabs` pins every held node to its hand each frame (optimistic echo); the single-node `hunt` is a wrapper over it.
  - **Which volume.** A trigger press that claimed a node or frame grabs in that volume only; an unclaimed press may catch one in any draggable volume of the ring (or only the entered volume inside a room), by the same rule the press was picked with. Either way the catch happens on the press's first frame or not at all. Candidates come from each volume's own pack slot, mapped through its drawn Content transform (`SpatialVolume.world_from_content`); the hand-to-server conversion inverts the same transform, so a grab works in the ring box and in a room whose content is scaled to room size.
  - **Refusals.** A link or HUD press, Codescape (no `DRAG`, E9) and a portal never grab (`grab_volume_allowed`: the entered volume, or any volume when none is entered). No grab starts during a room transition, and entering, swapping or leaving a space releases every held node (the Content transform snaps).
  - **Unchanged.** Double-click opens the node's document, the HUD and radial pointers do not grab, haptics are as before, and the two-hand graph gesture (both grips) still engages only on its own binding and never while a node is held, so two trigger grabs never start it.
  - **Overlays.** Labels are placed through the Content transform of each node's own volume. The focus and hover marker is placed through `focus_frame_for`: the Content transform of the volume holding the node, or the one the ray last targeted it in.
  - **Release rejoins the physics.** A drag release is no pin, and `BackendConnection.send_drag_end` records no pin either (the server releases the node). A pin is asked for in the node's menu (`nodePin`, `nodeUnpin`) and counts once the server has acknowledged it; the fold request's `?pinned=` names those, so a pinned node does not fold away.
  - **A held node never refits its volume.** The E7 refit excludes every held node (`render_aabb_ids(ids, exclude)`, `ConnectionVolumeSource.grabbed_ids`, written by `_begin_grab` / `_end_grab`); without that a hand held beyond the box face made the node, the box scale and the server target run away. The gdext must be rebuilt for the array signature.
  - **Locks.** No grab starts during a room transition or while an arrangement ease runs. While a node is held, a link press, the HUD Front action and a box grip on that volume move no volume. The double-click state is per hand. The catch offset from the aim axis is kept for the whole hold (no snap of up to 5 cm).
  - **Cost.** The unclaimed-press candidate merge is one native transform per volume (about 0.17 ms per hand at 13k nodes on the HP; the per-node loop it replaced was 8 ms).
- **Entered space and portals (ADR-2166; headless GUT only, no headset run).**
  - **State.** "Entered" is not `IMMERSIVE`. The entered box stays `BOUNDED` with the room's size (`RoomSize.bounds`, next point) through `set_runtime_bounds`, centred on the user's floor position, frame and handles hidden, not movable or resizable. E7 holds for it. The other open, visible boxes sit on a ring outside it, facing the user at eye height; the ring radius guarantees no portal box meets the room box. The ring stays the default layout, and E3's E7–E9 and the 90 Hz baseline are defined on it.
  - **Size (ADR-2271, proposed).** The width is `headset.roomWidthM` in the `visual` settings, 6 to 66 m in steps of 6, 60 by default, and the room is half as high. Range, step, default and words come from `headset_config.rs`; both panels load the emitted JSON. A size of one's own (Show › In view, `xr_prefs.cfg`) goes before the shared one (desktop: Look › Headset), which GraphParity reads at the start and on every `settingsUpdated` for `visual`. A failed read keeps the size, but the first one from another server gives the default. A change inside a room lands in the dark and drops what the grips did. The room's middle is at most 1.5 m above the floor. What follows the size is in `room_size.gd` alone: the portals' size, the reach of rays, of a held node and of a teleport, the ends of both grips, how far names are read, the pace of flight and the veil. `travel_tunnel.gd` darkens the edge of the view while flight is faster than 1.5 m/s.
  - **Portals.** A portal is the box's real content seen through a membrane (`materials/portal_membrane.gdshader`: rim and edge glow, near-clear centre, unshaded additive, no depth write). All membranes are one MultiMesh (one draw call) with a per-instance tint and focus highlight. There is no second camera, render-to-texture, stencil, or screen/depth read.
  - **Comfort.** Reduced motion on (the default): one dim over the whole view (0.12 s each way), an instant snap while dark, and the dim back; nothing around the user moves or scales by itself while visible, and the static membrane look does not pulse. The same holds when a portal appears, goes or resizes while entered, and when the room goes offline, hidden or closed: each lands in the dark. Reduced motion off: Enter and a portal re-layout ease the boxes over 0.5 s (smoothstep) in a room of 6 m, and dim in a wider one, and the rim pulses, but Leave and a swap always dim, because they shrink a room's content and E7 forbids an eased shrink. An arrangement that carries a two-hand transform always takes the dim path.
  - **Walk-through.** Off by default (`xr.portal_walkthrough` in `user://xr_prefs.cfg`): the head inside a portal box for 0.25 s enters it; it re-arms after the head has been 0.3 m outside every portal.
  - **By hand.** Both grips take the room as they take the ring. What they did is kept for each space for the session (`remember_by_hand`, `space_portals.gd`), relative to the floor point and heading of the enter, so a room entered from elsewhere stands to the wearer as it was left. The scanned scene's merged space has its own, and a step of its viewer scale keeps it. A room can be made 0.3 to 300 m wide, whatever size is set; the merged space 0.05 to 50 times its own. Turning and scaling are about the middle of the open boxes as they stand, so they stay where they are at any size; in a room wider than 6 m that point is nearer to the wearer (`hand_pivot`), so that a room made small ends within reach. Another server clears what is kept, and a room still stood in goes back in the dark (`forget_by_hand`). If the headset says "not worn" and never takes it back, both grips opened and then both closed, in focus and with both hands tracked, count as wearing it; that squeeze itself takes nothing. The panel, with an approval on it, and an open node menu stay where they are while the room moves; the ring round the menu's node goes with the node. A held talk goes on. The movement ends with the grips: nothing eases, and a portal swept over the head is not walked into. The rig, the panel and other people do not move (`tests/unit/test_grip_in_a_room.gd`).
  - **While entered.** Front is ignored, one-hand box grips are ignored (also during the dim back, until the ring is restored), Reset Layout leaves first (the one instant leave), and a room that is hidden, closed or offline ends the space through the dim. Walk-through enters use the same floor as HUD Enter, the XR origin's height. Codescape `nodeDrag` is still refused locally (E9). The frame budget is told to favour the entered volume (`set_volume_weights`, entered 1.0, others 0.15, when that method exists).

  A selection is one node in one box. It clears when its connection starts a new generation or drops, or when its box is hidden. There is no non-XR mouse pick path: the flat camera is a diagnostic view, and its only mouse events are those synthesised for the HUD. Desktop mouse picking is therefore not built.
- **Cross-volume links (ADR-2158 D6, ADR-2164).**
  - **What is drawn.** One link layer draws knowledge↔ontology bridges and code→concept links, and later federated data-space links. Its endpoints are resolved and packed in Rust every frame (`LinkPacker.pack` → `pack_links`, `render_store_pack.rs`), after the volumes move and the packs run: each end is the volume's content-to-world transform applied to the connection's `RenderStore::drawn_position_of`, the fold-aware answer the edge pack draws with (a link on a folded node ends on its representative, where its edges end; `node_position` answers the same way). `link_layer.gd` keeps the records, their order and the per-volume and per-connection state, and uploads the buffer. A link ends where its node is drawn that frame; there is no refresh timer.
  - **The switch.** Links are drawn only while `xr.cross_volume_links` is on. It is **on in debug builds (`OS.is_debug_build()`) and off in release**, toggled at runtime from the XR menu, and stored per device in `user://xr_prefs.cfg` under a key per build type (`cross_volume_links_debug` or `cross_volume_links_release`), so a dev-build choice never carries into release. Turning it off removes the geometry at once, and the switch never changes what any server sends.
  - **Budget.** One draw call, at most 512 **instances** and at most 6 144 triangles. The 512 counts links plus the deduplicated endpoint markers of highlighted links (`pack_links` skips a link whose markers would exceed it, `6b811f7a1`); 512 links is the input table, not the output bound.
- **Code links (ADR-2164).**
  - **The source.** An explicit `@ontology <iri>` comment in estate code. Today's KG, ontology and docs data hold no usable link.
  - **Delivery.** Codescape binds each annotation to its symbol, rolls it up to the file, and sends it on its file-tier `initialGraphLoad` as `metadata.ontology_refs` (`<iri>#L<line>`).
  - **Resolution.** The client joins those refs, per connection and per stream generation, against VisionClaw's `class_iri`, `page_iri` and `owl_class_iri`. Nothing is resolved server to server.
  - **Failure handling.** An unresolved IRI draws nothing and is counted. If either connection is down, the links involving it are dropped.
- **ADR-2135.** For the XR client only, the tri-layout triangle becomes the default arrangement of volumes. Units are settled by the per-volume fit. If the stream carries the server's per-population yaw, each volume cancels it, and whether it does is checked first. The `visionclaw-tri-layout` crate and its fixture do not change.
- **Frames.** A space descriptor's frame is the home's own. Each consuming node applies its own placement transform, and no cross-node frame is shared in v1 (ADR-2158).
- **Concurrent backends (ADR-2159).**
  - **One connection per source.** Each content source gets its own `BackendConnection`, which replaces the exclusive `_switch_backend`. It owns its `BinaryProtocolClient`, acknowledgement sequence, render store, `BackendCaps`, palette and stream generation.
  - **Federated sources.** A federated source is identified by (source node, dataspace), so two spaces of one node are two connections.
  - **Shared resources.**
    - Capability gating is per volume.
    - There is one presence socket per joined room.
    - The 100 000-triangle, 50-draw-call budget is split per visible volume.
  - **Precondition.** Two `BinaryProtocolClient` instances must share the gdext tokio runtime. This preflight is unverified, and it gates any wiring into `graph_scene.gd`.
- **Later (P6).** The native arm's first verified run on an Android XR device; per-device arrangement persistence keyed by room; marker-based colocation. No vendor anchor sharing.
- **Citation drift noted at `e74bcddc7`, not corrected here:** the Transport section cites `_connect_from_env` at `graph_scene.gd:1123`; it is at `:1515` (unchanged at `00669b7a2`).

## Questions for the owner — 2026-12-26

Open when work stopped on 26 December. Nothing below has been changed on an assumption. The register in VisionFlow (`docs/open-work/register.jsonl`; this repository's rows in [TODO-unified.md](TODO-unified.md)) keeps their state under the id given.

| Question | Today, and what is recommended | Id |
|---|---|---|
| When does the development trial take the ninth set of changes? | Server and headset change together. Waits for the owner's word. | VC-TRIAL-UPDATE-NINTH |
| How is a headset's key tied to its wearer? | See IDENTITY-authority-chain. | VC-HEADSET-KEY-PERSON |

## Invariants (must not silently change)
1. `gl_compatibility` / Compatibility (OpenGL 3) renderer — re-testing on Vulkan
   multiview (SteamVR/Linux/NVIDIA) is required before any change. An engine
   minor-version bump re-opens it: the Compatibility multiview stereo render must
   be re-observed on the VIVE before live sessions move (4.8-beta2 status under
   "Engine, renderer, and the multiview constraint").
2. Glow/bloom stay OFF; NVIDIA 580 open pinned; native X11.
3. Edge and beam MultiMesh stride = 16 floats/instance (matches
   `EDGE_STRIDE_TYPED`); never divide packed buffers by 12.
4. Every ray-driven button (HUD and radial menu) uses `ACTION_MODE_BUTTON_PRESS`.
5. Every page of the panel must fit the 532 px host (`test_hud_ia.gd` and the overflow guard are the tripwire).
6. `XR_NOSTR_SECRET` required for drag/pin/presence, and its key needs a role on the
   server to enter a room (ADR-2236); NIP-98 header URL must be the
   exact request URL incl. query.
7. DAG-rank detection ranks class subsumption only, decided by `owl_property_iri`
   provenance (`Edge::asserts_subsumption`), never by the `hierarchical` force label.
8. Work-layer embodiments have ONE pose writer (`agent_choreography.gd`); the
   proxemics arc, nudges or drifts must never write their transforms. Avatars
   and effects sit under unit-scale roots, never under `GraphRoot` (ADR-2109).
9. The demo enters only through the real registry door (`ingest`, from the server's `0x23`
   frames) and leaves through `retire_agents`; no scene-side demo rendering branch, no synthetic
   position frames, no client-side producer (ADR-2109, ADR-2142).
10. Microphone capture is opt-in per session, off by default, shows `● Mic on` in the header
    while active, and is never stored or logged (`permissions-required.md`). It has
    two uses. Beat sync (Hear the beat) analyses in memory and transmits nothing (ADR-2134).
    Hold to talk (Voice toggle) captures only while its control is held, at most ten
    seconds, and sends the audio only to the server the graph comes from (ADR-2262).
    The two never capture at once, neither captures while a reply is spoken, and while Mute is on neither captures at all.
11. `PeersRoot` is the shared room frame: it stays at the scene root's origin, unturned and at scale 1.
    A person's position leaves the headset only through `pose_pacer.rs`, and only for a room that admits by
    role or by list, unless its operator has opened it (ADR-2236, ADR-2237).

## Change process
Edit the affected `.gd`/`.rs` file, run `cargo test -p visionclaw-xr-gdext`
(479 headless tests — 361 library + 118 integration — as of 2026-10-07, no
headset/Godot/network needed; peer parity tests read `client/src`). GUT
(`tests/unit`, vendored 9.6.1; check with `bash tests/gut_guard.sh <gut.log>`) needs the
4.6.1 editor, a `--headless --import` pass and the native library built for the
host (`cargo build -p visionclaw-xr-gdext`); pass `--xr-mode off` (as CI does),
because the project enables OpenXR and a headless run otherwise probes the
installed runtime and crashes on HP when SteamVR is active (182 tests on HP,
2026-10-07: 182 pass under GL; headless 179 pass, 3 GL-only tests pending). Any change
to a render-constraint invariant (renderer, glow, driver, display) requires a
fresh on-headset bring-up on the VIVE Pro before merge and a note here. Bump
`version` on ratified change; record new divergences honestly rather than
deleting them.

## Estate closeout qualification — 2026-09-04

The [rendered-state review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md) records 218 passing Rust library tests and their limits: Godot-facing runtime classes are excluded by `cfg(test)`, and no headset/scene/shader test ran. Hover motion is implemented. Beam targets are fold-remapped and drawn-gated, while agent endpoints use local positions directly. This 2026-09-04 observation is superseded by the current freshness implementation: `xr-client/rust/src/render_store.rs:469,738-740,794-796,816-822` compares timestamps, rejects stale evidence and expires actions. Source-level precedence and expiry exist. Visible stale/error handling and authenticated action-to-render behaviour still require scene and headset evidence on each intended target (rechecked 2026-09-07).

## Renderer, HUD and hierarchy closeout — 2026-09-04

ADR-2032 retains its scoped desktop configuration; current headset/export/mobile acceptance needs separate receipts — that item stands. The other two are closed:
ADR-2033 stays **partial**, but for a different reason than the closeout gave — Corrected — ADR-2079 (2026-09-05). The source-inventory half now holds: `hud.gd` routes every ray-driven control through the single `_press_fire` helper (`hud.gd:262-264`), all eleven `Button`/`CheckButton` sites call it and no raw constructor remains, so the defect to grep for is a `Button.new()` not wrapped in `_press_fire`. What is still open is the **behavioural** half — press-to-dispatch, disabled controls, drag-off, controller jitter and duplicate actions have never been exercised on the target runtime (Godot is not installed in this environment). The receipt to fill is `docs/estate-closeout/2026-09-05/xr-export-runtime-revision-matrix.md` Column C.
The `hierarchical` label alone no longer ranks a node in the DAG — superseded by the ADR-2035 amendment of 2026-10-02. `Edge::asserts_subsumption` accepts an explicit `subclass_of`-family label, or `hierarchical` whose `owl_property_iri` is `rdfs:subClassOf`, and `ForceComputeActor::hierarchy_pairs` layers only those (tests `only_subsumption_provenance_ranks` and `folded_non_subsumption_predicates_do_not_rank`, `force_compute_actor.rs`). The ADR-2079 closeout of 2026-09-05 recorded the earlier behaviour, which accepted the bare label.
Still required for the ADR-2032 and ADR-2033 items: actual scene/headset evidence. See [estate XR review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#xr-control-coverage-and-hierarchy-semantics); source and helper results do not certify Godot execution.

## Remediation — 2026-09-05

- **ADR-2081** — the dead browser XR-mode surface is removed; the immersive client is the Godot app alone. `@react-three/xr` (declared, never imported) and every `isXRMode` / `xrSessionState` flag and setter are deleted; the WebXR *capability probe* is retained for telemetry.
- **ADR-2075** — `/ws/speech` authenticates with a post-upgrade NIP-98 `authenticate` frame, refuses every command-bearing frame until it arrives, closes after a 30 s deadline, and no longer reads a `?token=` query parameter or an unverified bearer. The browser voice client now sends that frame.
- **ADR-2076** — the XR graph socket drops query-token auth entirely (`with_token`, the `token` parameters, and `XR_GRAPH_TOKEN` deleted); `XR_NOSTR_SECRET` plus the NIP-98 frame is the only credential.
- **ADR-2077** — dead browser-client surfaces deleted: `interactionApi.ts`, the never-emitted `message:graph` bus event, the uncalled `WebSocketRegistry.closeAll()`, and the empty `contributor-studio/` and `workspace/` feature directories.
- **ADR-2079** — closeout narrative corrected: no HUD constructor omits press-mode any more (`_press_fire` centralises it across all eleven controls) and ADR-2035's predicate test agrees with its implementation. ADR-2033 stays `partial` because its behavioural half is unverified, and the ADR-2032 headset/export/mobile receipt item stands.
- **ADR-2100** — the browser client's two independent WebSockets to `VITE_JSS_WS_URL` are consolidated onto the single `podNotificationManager` (registry name `solid-pod`); the store's `solid-store` client is now a thin adapter over it, `state.solidSubscriptions` is a bookkeeping mirror rather than a second dispatch path, and one shared constant pair (`SOLID_MAX_RECONNECT_ATTEMPTS = 5`, `SOLID_RECONNECT_DELAY_MS = 1000`) replaces the divergent 10-vs-5 retry ladders.


## Semantic forces

Layout › Forces is for the physics `semantic` group. It shows the eight semantic forces one at a time (← and →), with that force's enable toggle and up to four `−` / `+` stepper rows. Everything shown comes from `data/semantic_fields.json`, the document emitted by the Rust definition (`semantic_config::FIELDS`) and loaded by the web registry too, so the labels, ranges and steps are identical on both clients and defined in one place.

- A press sends **one** nested field (`{"semantic":{"dag":{"levelAttraction":0.035}}}`); the server deep-merges it.
- A step snaps to the step grid and is held inside the stored range.
- Values are only ever ones read from the server (`GET /api/settings/physics`) or just written. Before the first read the rows show `…` and stepping or toggling does nothing; a PUT that cannot start (one is in flight) leaves the page unchanged.


## Codescape as a second server (ADR-2143, A6)

Codescape (the `codescape/` submodule, port 4100, or `/codescape/` on the dev nginx port 3001) is a
separate section of the estate that visualises a code graph rather than the knowledge graph. It emulates
this client's `/wss` contract, so the wire needs no change: point `XR_BACKEND_WS` at it, or choose it
under Settings › Server, and the client receives an `initialGraphLoad` text frame (file-tier
projection: directories and files, `node_type` is `file` or `directory`, `metadata.source_file`,
`metadata.community`, `metadata.tier`), then V5 position frames in the frozen 52-byte record and `0x23`
agent-action frames for agent activity delivered by the activity-sink hook. Field mapping on the record:
`community_id` is the Leiden community, `cluster_id` the crate or top-level directory, `centrality` the
importance in 0..1, `anomaly` the recent activity heat in 0..1, and the SSSP fields the hop distance from
the current focus. Code nodes carry no flag bits; actors (agents and humans) carry `0x8000_0000` and render
as agents. `0x34` acknowledgements pace the stream exactly as for the VisionClaw server.

Launch from a shell on the HP host (SteamVR restart included; add `XR_SKIP_STEAMVR=1` to relaunch only the
client): `XR_NEW_IDENTITY=1 XR_BACKEND_WS=ws://<host>:3001 XR_BACKEND_MODE=codescape ~/restart-xr.sh`. To keep the VisionClaw graph on `:4000` and run Codescape as a second volume, set only `XR_CODESCAPE_WS=ws://<host>:3001` (the HP's `~/restart-xr.sh` defaults to this since 2026-11-06).

**Capability table (`scripts/backend_caps.gd`).** The two servers share a wire but not a route table.
Codescape serves the graph stream, presence, voice, a read-only `GET /api/settings/physics` and
`GET /api/graph/settlement`, and answers 404 (405 for the physics `PUT`) to everything else by design; its
`/wss` honours only `authenticate`, `requestInitialData` and `ping`, so `nodePin`, `nodeUnpin` and
`nodeDrag` frames are logged and dropped. `BackendCaps.for_mode(mode)` therefore grants Codescape none
of: physics write, layout mode, radial shells, fold, cycles, the agent demo, the memory cloud and memory
search, pattern queries, the liveness canary, node relations and expansion, intervention decisions, pins.
An unknown mode is treated as VisionClaw. `GraphScene._gate(cap, label)` sits inside every request helper,
`graph_parity.gd` checks `backend_supports()` before its forces write and demo poll, and the pin in a node's menu
is gated the same way, so a server is never asked for a route it lacks. A refused
press reports "Not on Codescape: ..." in the HUD strip; background probes refuse quietly.

**HUD (`set_backend_capabilities`).** Affected buttons are greyed and say why, on the button or in the help line; nothing is
hidden, so every control keeps its place. Edge slice, node size, colour mode, hulls, type
filters, agent offsets, the beat and comfort controls stay live. Switching back restores every control.

**Switch hygiene.** `_switch_backend` cancels every in-flight `HTTPRequest`, clears pending and staged
physics, fold, cycles, query and demo state, drops the applied fold plan, the cycle overlay and the
query-result planes (bound to the old epoch's ids), forgets which nodes this headset had
pinned (they stay pinned on their server), has parity drop its polls and re-read physics, and re-points
the memory cloud and memory search at the live base (they were previously configured once at boot). The
cloud is folded away where its route is absent; the once-per-session canary latch is kept.

**Palette.** `ColorMode::Codescape` (wire code 2, `rust/src/domain_palette.rs`) ports the desktop
client's `communityRgb`: hue `(community * 83) mod 360`, HSL 0.68 / 0.56, no per-node fallback, so the
headset and the browser agree on every swatch; activity heat keeps the warm blend
(`render_store::codescape_community_color`). In VisionClaw's Community mode a node with
`community_id` 0 is neutral grey (`NO_COMMUNITY_RGB`). 0 means no community and nothing else: the server
numbers communities from 1 (`apply_modularity_gate`). The Key's row says "No community", and choosing the
mode while every id is 0 says that none was found. Nothing in the headset counts on the numbers being
without gaps or in order of size: colours are worked out from the number itself, and hulls are ranked by
how many members they have.
Colour nodes by cycles Domain, Community,
Codescape; `apply_backend_palette` selects the backend's default (Codescape 2, VisionClaw 0) at boot and
on every switch.

Known divergences from the VisionClaw server: actors are not listed in `initialGraphLoad`, so an agent's
hover label is empty (`render_store` `label_of` reads topology metadata); a dragged node springs back
because Codescape ignores `nodeDrag`; the `authenticate` envelope is accepted but not yet verified
(NIP-98 arrives with Codescape P6); Codescape's free-text query and search routes are not mapped onto the
pattern builder. The wire is pinned by `tests/codescape_wire.rs`, which decodes frames captured from a
running Codescape server with this crate's own parsers.

## Position stream and acknowledgement (ADR-2141)

The client does not subscribe to positions: the server streams them to every registered session in
chunks (only the nodes that changed since this client's last acknowledgement) and sends the next
chunk when this client acknowledges the last. After a chunk has been **applied** (accepted by the
freshness gate and written to the render store) the client sends `[0x34][u64 sequence][u32 nodes]
[u64 timestamp_ms]` over the same socket (`transport::Outbound::Binary`). A rejected (stale or
duplicate) frame is not acknowledged. The encoder is pinned to the shared wire fixture and to a
golden frame also asserted by the server and the web client. Because chunks are partial, the HUD
"nodes drawn of known" figure counts every node ever received, and the first sequenced frame after a
reconnect re-baselines the freshness gate.

## Visual extras and the budget layer (2026-10-31)

The headset's spare GPU is spent on a small set of **visual extras**, behind one controller
(`scripts/eye_candy.gd`, a child of `SpatialEnvironment`, so the scene needs no extra wiring) and one
budget layer (`rust/src/frame_budget.rs`, `allocate_with_extras`; ADR-2167). They change nothing in
Invariants 1 and 2: `gl_compatibility`, no glow, bloom or post-process, no MSAA in XR, no
`SCREEN_TEXTURE`, depth-texture read or `SubViewport` (`test_eye_candy.gd` greps the three new shaders and
the controller for these names).

**Tiers and cost.** Triangles are not free (every one the extras draw is one the graph's LOD does not get),
draw calls and per-pixel work are. The tiers are ordered by triangle cost, so that something still shows
when the graph has spent every spare triangle:

| Tier | Adds | Triangles | Draw calls | Per-pixel |
|------|------|-----------|------------|-----------|
| 0 | nothing | 0 | 0 | none |
| 1 | static observatory sky (`eye_candy_sky.gdshader`, a sky shader on a copy of the Environment: same colours, a faint horizon glow, about 2 000 fixed stars) | 0 | 0 | background pixels only, no overdraw |
| 2 | ribbon volume frames (`frame_ribbon.gdshader`; `emulated_volume.gd`): 12 camera-facing edge quads of constant angular width (0.15°) with a soft falloff, replacing the 1 px lines | 24 a frame | 0 (the frame's own call is counted by the scene, `overhead_draw_calls`) | alpha-blended, about 2–4 px wide |
| 3 | 128 ambient motes (`ambient_mote.gdshader`): one MultiMesh of single-triangle sprites, positioned once, animated only in the vertex shader | 128 | 1 | additive, ≈ 22 mm sprites |
| 4 | 512 motes (the same MultiMesh and call) | 512 | 1 | as tier 3 |

The sky ranks first although it touches the most pixels: the scene already draws a full-background
procedural sky, and the shader replaces that draw, so what it adds is the star hash and glow arithmetic, with
no new pass, no overdraw and no triangle. (The nodes already have rim shading, `gem.tres` and
`node_impostor.gdshader`; it was not touched.) The costs are `FrameBudget.extras_cost(tier, frames)`; GUT
checks the built meshes against them. At tier 4
with three volumes the extras are 584 triangles and 1 draw call (the motes'); the three frames' calls
are the scene's, with lines or ribbons.

**The layer.** `allocate_with_extras` holds back an **allowance** for the extras (owner decision of
2026-10-31, ADR-2167 amended), in this order: the hard minimums; the route, cloud, burst pool and hulls;
the allowance; then the graph's gem and cylinder share from what remains. The allowance is the cost of the
requested tier, capped at tier 4 (never a higher one), so a governor or comfort setting that pins a lower tier
reserves less and the difference stays with the near detail; a tier the 48-call guard refuses reserves nothing.
The cloud, route, burst and hull caps equal `allocate`'s, and the graph loses at most
`ceil(allowance / 288)` gems against the no-allowance caps (a Rust property test swept over 32 node counts).
When the minimums overrun, or the route, cloud, burst pool or hulls get less than they asked for, the
allowance is 0 (`caps["extras_allowance"]`) and the extras are the last claim as before: the highest tier the
graph's leftover pays for, the free sky when nothing is left. `XR_VISUAL_QUALITY=low` and `XR_EYE_CANDY=0`
request tier 0, so reserve nothing. Reduced motion does not change the tier or the cost: the motes still draw
(they hold still), so the same allowance applies. `FrameBudgetPass` carries the
request (`set_extras_demand`) and reads back `caps["extras_tier"]`; the controller draws only the grant and
reports what it drew (`set_extras_applied`), which the pass subtracts from the measured `other_tris`, or the
extras would be charged twice and revoked two seconds later. At production density (13 164 nodes) the
leftover alone is under one near-detail step, but the allowance buys the request: tier 4 is granted for two
gems (35 to 33); the 1k fixture is granted tier 4 at no cost.

**Is there GPU headroom? Measured, not assumed.** A steady 90 FPS on the headset is vsync-locked and proves
nothing about spare GPU time. `RenderingServer.viewport_get_measured_render_time_gpu` (switched on with
`viewport_set_measure_render_time`) **returns nonzero under `gl_compatibility`** on the HP (Quadro RTX 6000,
NVIDIA 580.178.04), Godot 4.6.1 and 4.8-beta2, windowed with XR off (`perf/gpu_time_probe.gd`): 0.016–0.019 ms
for an idle scene, 0.42–0.44 ms with 40 full-screen blended quads, so it follows load. A `--headless` run
returns 0 whatever the driver supports (dummy rasteriser), and the existing benchmark's `gpu_ms_p*` are
frame-time aliases, not GPU time; the benchmark now reports `render_gpu_ms`. **Not established:** that the
timer reads nonzero for the XR viewport on the headset (stereo, multiview, SteamVR). The controller
therefore probes at start-up on its own viewport and chooses its signal:

- *GPU timer works* (`signal_mode = "gpu"`): the governor steps on measured GPU ms.
- *It reads zero* (`"frame"`): a conservative static ceiling of tier 2 that steps on frame-time p95 (a
  missed frame is the only evidence).

**Benchmark** (`perf/run_benchmark.gd`, `XR_BENCH_CANDY=<tier>`, 20 s, windowed 960×720, **mono desktop on the HP, not stereo**; Godot 4.6.1, mean of two runs; 4.8-beta2 agrees to within noise at tiers 0 and 4: same calls and triangles, GPU p50 0.993 → 0.988 ms at 13 164 nodes and 0.296 → 0.293 ms at the 1k fixture). "No layer" is the benchmark as it was; tier 0 is the same scene with the two volume frames and a WorldEnvironment added and every extra off, which is the baseline for the tiers. The HP's GPUs carry other workloads (20–23 GB resident), and the two runs of a configuration differ by up to 0.012 ms GPU p50 at 13 164 nodes (0.002 ms at the 1k fixture); the extras' cost is below that noise at this resolution. Every row asserts at most 48 draw calls and 100 000 triangles measured, and passes.

| Graph | Extras | Granted | Gem cap | Allocator calls / triangles | Measured calls / triangles (max) | Frame p50 / p99 ms | GPU p50 / p99 ms |
|---|---|---|---|---|---|---|---|
| 13 164 nodes | no layer | 0 | 35 | 34 / 94994 | 34 / 94574 | 2.24 / 2.47 | n/a (timer off) |
| 13 164 nodes | tier 0 | 0 | 35 | 34 / 94994 | 36 / 94598 | 2.25 / 2.55 | 0.997 / 1.040 |
| 13 164 nodes | tier 1 | 1 | 35 | 34 / 94994 | 36 / 94598 | 2.26 / 2.57 | 0.992 / 1.016 |
| 13 164 nodes | tier 2 | 1 | 35 | 34 / 94994 | 36 / 94598 | 2.22 / 2.47 | 0.993 / 1.032 |
| 13 164 nodes | tier 3 | 1 | 35 | 34 / 94994 | 36 / 94598 | 2.24 / 2.62 | 0.993 / 1.017 |
| 13 164 nodes | tier 4 | 1 | 35 | 34 / 94994 | 36 / 94598 | 2.24 / 2.47 | 0.993 / 1.017 |
| 1k fixture | no layer | 0 | 80 | 34 / 47284 | 34 / 46866 | 0.65 / 0.72 | n/a (timer off) |
| 1k fixture | tier 0 | 0 | 80 | 34 / 47284 | 36 / 46890 | 0.67 / 0.77 | 0.296 / 0.299 |
| 1k fixture | tier 1 | 1 | 80 | 34 / 47284 | 36 / 46890 | 0.66 / 0.74 | 0.292 / 0.294 |
| 1k fixture | tier 2 | 2 | 80 | 36 / 47332 | 36 / 46914 | 0.66 / 0.73 | 0.291 / 0.293 |
| 1k fixture | tier 3 | 3 | 80 | 37 / 47460 | 37 / 47042 | 0.66 / 0.75 | 0.293 / 0.295 |
| 1k fixture | tier 4 | 4 | 80 | 37 / 47844 | 37 / 47426 | 0.66 / 0.76 | 0.294 / 0.295 |

The table above is the allocator **before** the allowance, which granted tier 1 (the sky) only at production density: 6 triangles were left under the 95 000 limit. With the allowance (owner decision of 2026-10-31) the allocator, fed the benchmark's production inputs (13 164 nodes, 20 000 edges, 32 hulls, `other_tris` 2 182 and 24 other calls as the benchmark measures them, 6 000 cloud rows, a 13-row route) with three volume frames (the benchmark builds two unless `XR_BENCH_CANDY_FRAMES=3`; `cargo test --lib frame_budget`, `production_shape_grants_tier_four_for_at_most_two_gems`), returns:

| Requested tier | Granted | Allowance (triangles) | Gem cap (was) | Cylinder cap (was) | Allocator calls / triangles |
|---|---|---|---|---|---|
| 0 | 0 | 0 | 35 (35) | 7 (7) | 37 / 94 994 |
| 1 | 1 | 0 | 35 (35) | 7 (7) | 37 / 94 994 |
| 2 | 2 (was 1) | 72 | 35 (35) | 4 (7) | 37 / 94 976 |
| 3 | 3 (was 1) | 200 | 35 (35) | 0 (7) | 38 / 94 984 |
| 4 | 4 (was 1) | 584 | 33 (35) | 6 (7) | 38 / 94 972 |

Tiers 2 and 3 are paid for in cylinder edges (the gem cap is unchanged); only tier 4 costs gems. The calls column includes the three frames' calls (the scene counts them) and, from tier 3, the motes' call; it is higher than the measured table above because that table has two frames and predates the frame-call hook.

These allocator rows are **not** re-measured in the renderer; the measured columns above still describe the earlier grant. The allocator-calls column above was taken before the scene counted the volume frames' calls, so at tiers 0–1 it is two calls short of the measured count and at tier 2 up the extras layer carried the frames' calls. Since the hook (`GraphScene._tick_frame_budget` adds each volume's `overhead_draw_calls()`; `extras_cost` tier 2 charges none; the benchmark passes `GRAPH_DRAW_CALLS + _other_dc + frames`) every tier counts the frames once, and the allocator's call count equals the scene's by construction at tiers 0–2; those cells are not re-measured here. The numbers do not cover fill rate in an HMD: two eyes of roughly 2 000 × 2 200 px are about 13 times the pixels of this run.

**Governor.** A window of one second; its p95 decides. Above the drop limit (GPU 8 ms, the PRD-008 §6
figure; frame mode 1.15 × the refresh interval): step down one tier at once and double the climb hold-off
(up to ×8). Below the climb limit (5.5 ms; 1.03 ×) for 8 s × hold-off (20 s in frame mode) of consecutive
windows: step up one tier. In between: hold. The hold outlasts the pass's 2 s peak hold so a new tier has
settled in the budget before the next step is judged. The governor never requests below tier 1: the sky replaces
the ProceduralSky draw and costs no pass, triangle or call, so dropping it would free nothing and swap the whole
background in both eyes in one frame. Only low cost and `XR_EYE_CANDY=0` take it away. GPU time is trusted only
if most of the 120 probe frames read nonzero; in GPU mode, about 2 s (more than 180 frames) of consecutive zero
readings switch the controller to frame time with the tier capped at 2. `XR_EYE_CANDY=auto|off|0..4` pins the request.

**Comfort.** Reduced motion is on by default and the extras are designed to look right with it on: the sky
is static (no `TIME`), the ribbons are static, the motes hold still (no drift, no twinkle; `motion = 0`).
With reduced motion off the motes drift a few centimetres and twinkle. `XR_VISUAL_QUALITY=low`
(`set_visual_comfort(_, true)`) turns every extra off: tier 0, line frames, the scene's own sky, the GPU
timer off; nothing re-enables them while it holds. The Environment is copied on write, as the node
materials are.

**Volume frames.** `emulated_volume.gd` keeps its line frame and gains the ribbon frame, switched for every
volume (existing and later) by `EmulatedVolume.set_ribbon_frames(tree, on)`. A frame is hidden while the
volume is hidden, immersive, a portal room (`portal_room`, ADR-2166) or `set_frame_hidden(true)` (a hook that
holds whatever the volume's other state). Focus keeps its colour state.
"One draw call" is per frame: each volume owns its frame, as before, and the scene counts it
(`GraphScene._tick_frame_budget` adds `overhead_draw_calls()` for every volume, tier 0 included).

**Portal weights.** `FrameBudgetPass.set_volume_weights({volume_id: weight})` (called by `graph_scene.gd` on enter and leave,
ADR-2166: entered 1.0, the others 0.15; all 1.0 on leave) makes the near-cap split
`drawn × weight` instead of `drawn`; the `GEM_MIN` floor holds for every visible volume, a missing id weighs
1.0, NaN and negatives weigh 0, and empty or all-equal weights give exactly the unweighted split
(`split_near_caps_weighted`). 1.0 is the neutral weight; all-1.0 is exactly `{}`. At production density the
floors are dealt before any weighting (35 gems, 7 cylinders), so the weights are mostly inert there; that is an
open owner decision (ADR-2167).

**Unverified.** Stereo (both eyes), the headset and fill rate in both eyes; the sky shader's behaviour under
multiview; whether the GPU timer exists on the XR viewport. The numbers above are mono desktop.

## Staged (ADR-2170, built 2026-11-04, off by default): Gaussian splat scenes

Built, but off unless `XR_SPLATS=1` or the `xr.splat_scene` pref is set. Show › Boxes › **Scanned scene** switches it and stores the pref, so the headset can do it without an environment variable; the buttons beside it enter it, merge it with the ontology box and scale it, and the line says why while it is loading or has failed (ADR-2170 HUD amendment). The code lives in `splat_volume.gd`, `materials/splat.gdshader`, `rust/src/splat_{governor,sort,loader}.rs` and `frame_budget.rs` (`allocate_with_splats`). The evidence is headless and unit tests only; no frame has been rendered on the HP or the headset. The Current State and Invariants above are unchanged.

- **Placement.** A splat scene is its own `splat` volume under the ADR-2158 contract and can be entered (ADR-2166), so that it becomes the environment while the graph volumes become portals. A node may link to a splat asset, but it never parents one: splat roots are never under `GraphRoot`. Transparent objects sort per object, not per fragment, so an un-entered splat volume's box never intersects a graph volume's box and shares the graph's transparent `render_priority`. An entered splat volume is a backdrop at a lower priority than every graph layer and portal, fitted to room scale (ADR-2166); splat content between the user and a portal is overdrawn by the portal (a named artefact). A 1:1 metric view needs its own amendment. Every layer of one graph shares one box, the graph's own (`connection_volume_source.gd`), so graphs and scanned scenes are ordered by their centres, and within a graph a sorting offset draws halos and work beams after the links (`GraphScene.tscn`).
- **Renderer.** The splat layer is built to stay within Invariants 1 and 2:
  - **Geometry and blending:** one MultiMesh of camera-facing quads per splat volume, `blend_mix`, `depth_draw_never`, at the priority set by the placement rule.
  - **Data:** static splat data lives in a data texture. Each sort uploads only a sorted index texture (4 B a splat), read with `texelFetch` by `INSTANCE_ID`. That this works under Compatibility multiview is unverified.
  - **Sorting:** a CPU radix sort in gdext on a worker thread.
  - **Overdraw and comfort guards:** a screen-radius cap and a 0.3 m near fade.
  - **Shader rules:** no compute, post-process, `SCREEN_TEXTURE`, depth-texture read or `SubViewport`.
- **Sort cadence.** One head-pose sort serves both eyes. A sort is triggered by 5 cm or 2° of head motion, at no more than 30 Hz, and is dropped if late.
- **Budget (owner accepted, 2026-11-04).** At 2 triangles a quad, splats cannot fit inside `TRI_LIMIT`, which the graph already fills (about 94.5k of 95k). The proposal is a separate splat account in `frame_budget.rs`, outside `TRI_LIMIT`:
  - its draw calls count against the 48;
  - its tiers are 0, 25k, 50k and 100k splats at SH 0;
  - the tier is stepped by the ADR-2167 governor thresholds, with frame time as the fallback (ceiling tier 2).

  This amends PRD-008 and ADR-2167 (see ADR-2167's amendment). Splat draw calls are reserved before extras are priced; splat triangles are `splat_tris`, outside `over_budget`; an un-entered volume is capped at tier 1; the governor floor is tier 1, and only low cost reaches 0.
- **Comfort.** Splat scenes are world-locked and static. Under reduced motion (the default), entering and tier changes use dim-and-snap. `XR_VISUAL_QUALITY=low` removes splats in the same frame.
- **Assets.** Assets are never committed. A manifest records the URL, SHA-256, author, licence and attribution. Assets are cached by `sha256-12` under `user://splat-cache/`, and attribution plus "modified" appear on the HUD credits line. Only licences that allow redistribution and adaptation are admitted.
- **Acceptance (targets).** On the VIVE Pro with ISS `xr-3` entered:
  - 90 Hz for 60 s with no more than 1 dropped frame, and p99 ≤ 11.1 ms;
  - GPU p95 ≤ 8 ms;
  - CPU sort of 100k ≤ 4 ms p95;
  - draw calls ≤ 48;
  - both eyes render.

  Measurements need the lead's approval and never run while the owner is in the headset.

## Staged (ADR-2178, built 2026-11-05, off by default): the merged splat space

Offered only for a splat asset whose manifest carries a `stage` (the Sentinel hangar), with the splat scene on. The Layout page's **Splat Scene** group gains **Merge with Ontology** and two scale steps (− and +). The code is `space_portals.gd` (`enter_merged`, `set_merged_scale` and the static layout maths), `splat_volume.gd` (`stage()`), `graph_scene.gd` (`toggle_merged_splat_space`, `step_merged_splat_scale`) and the `stage` field in `crates/visionclaw-splat` and `splat_loader.rs`.

- **Stage frame.** The asset is baked so that the start is the floor point at the origin, +Y is up and the start faces −Z; the manifest adds `metresPerUnit` and the `focus` point. Old clients ignore the field.
- **Room.** The splat volume is entered with bounds = content extent × viewer scale (so its fit scale is exactly the viewer scale), the stage start on the user's floor point and the stage −Z along their heading. Locomotion walks it.
- **Guest.** The ontology volume is a cube (1.2–3 m) on the sight line from the eye to the focus, at most 4 m out from the start (the wand ray is 5 m), at least 0.3 m off the floor and at most 1.5 m above the eye. No membrane; its nodes pick and grab (ADR-2172). Knowledge and Codescape are hidden until leave.
- **Scale.** Viewer scale = `metresPerUnit` × a multiplier (0.25 to 2, stored in `xr.merged_splat_scale`); a step re-scales about the user's floor point. Every change lands in full dark.
- **Artefact.** The graph's transparent layers draw over nearer splat content (the entered splat is the backdrop; ADR-2170 decision 2 is amended for this mode only).

## Retired code (ADR-2238)

Deleted code in this area (the browser headset probe, collaboration and VR modes, LiveKit voice, the first SpaceMouse controller) is indexed by feature,
with the commit to mine, in [ADR-2238](adr/ADR-2238-retired-code-is-deleted-and-indexed-by-commit.md).
