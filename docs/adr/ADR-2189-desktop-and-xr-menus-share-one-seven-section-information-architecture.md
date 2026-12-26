---
id: ADR-2189
title: Desktop and XR menus share one seven-section information architecture, generated from the settings registry
date: 2026-11-06
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [client/src/features/control-center/registry/placement.ts, client/src/features/control-center/registry/manifest.ts, client/src/features/control-center/registry/ia.json, xr-client/data/ia.json, client/src/store/settings/retiredPaths.ts, client/src/features/control-center/state/settingWrites.ts, client/src/features/control-center/integrationSlots.ts, client/src/features/control-center/drawer/RightDrawer.tsx, client/src/features/control-center/hooks/useExclusiveSidePanels.ts, client/src/features/control-center/macros/MacroBar.tsx]
relates: [ADR-2179, ADR-2180, ADR-2181, ADR-2182, ADR-2183, ADR-2184, ADR-2185, ADR-2186, ADR-2187, ADR-2188]
owner: jjohare
review_trigger: "The render and explore lanes land the ADR-2180..2186 settings; a new registry group is proposed; a headset session finds a control more than two levels deep."
repo: visionclaw
domain: XR-client
evidence_class: source+test
acceptance_boundary: "Accepted on operator instruction on 2026-11-06. Desktop implemented and verified by tsc, the full Vitest suite (189 files, 1801 tests), vite build, narrow cargo tests for the three removed server fields, and elementsFromPoint probes of a worktree dev build at 1280x900 and 1024x768 (0 occluded or off-screen controls, against 7 and 12 before; 0 of 31 at 1024x768 with a section open; 0 with the memory cloud on across the explore, memory and node drawer tabs at both sizes). The XR HUD is built and reads xr-client/data/ia.json (corrected 2026-11-06, see the 2026-11-06 amendment). Every server bucket is stored under a constant key, so server-saved settings reach every viewer; the UI says so. The render and explore lanes are merged and wired (requestFit, OverviewEdgeNotice, ExplorePanel, GraphLegend, clearAllFilters, useActiveFilterCount, hideFiltered)."
---

# ADR-2189 — Desktop and XR menus share one seven-section information architecture

> Accepted 2026-11-06 on operator instruction. Desktop implemented at `b018ca0f3`. The XR HUD is built and reads `xr-client/data/ia.json` (corrected 2026-11-06; an earlier version of this line said it was not built). See *Implementation (2026-11-06)* and *Amendment — 2026-11-06 (settings-integrity merge)* at the end.

## Context
- The desktop has 11 registry groups (268 fields). On top of those sit a dock with 5 macro dials, 11 group icons, 4 chips, a command palette, a keyword CommandInput, and a Memory explorer panel. The audit (`docs/audits/menus-2026-11-06.md`) found four structural problems:
  - 40 setting paths have no reader.
  - Up to four writers exist per setting.
  - Hotkeys 10 and 11 cannot fire.
  - The only Fit button is occluded.
- The grouping follows the legacy code tabs, not user tasks. "Filtering & Quality" mixes scoping, highlight filters, GPU gates and analytics.
- The XR HUD has 10 tabs. None of their names matches a desktop group, and only 4 XR preferences persist (`xr_prefs.gd`).
- ADR-2180..2186 add controls that have no home yet: fit scope, edge fade, LOD, emphasis bloom, colour-by/size-by/legend, crossfilter widgets and label budget. ADR-2188 §6 requires XR to expose "the same information architecture … within two levels".
- `physics.*` is one global document. Each write is pushed to the GPU and to every session (`src/settings/api/settings_routes.rs:602-606`), so the Density and Motion dials change the layout for every viewer.
- There is already a shared-JSON precedent: `data/semantic_fields.json` drives both `groups/semanticForces.ts` and the XR Forces tab (`graph_parity.gd`).

## Decision

### 1. One vocabulary: seven sections, in this order, on both clients

| # | Section | Answers | Hotkey (desktop) |
|---|---|---|---|
| 1 | **Layers** | What is in the scene? | `1` |
| 2 | **Explore** | Which part am I looking at? | `2`; `/` focuses search |
| 3 | **Encode** | What do colour, size, edges and labels mean? | `3` |
| 4 | **Layout** | Where do things sit? | `4` |
| 5 | **Look** | How does it render? | `5` |
| 6 | **Agents & Governance** | Who is acting, and what was decided? | `6` |
| 7 | **System** | How is the app running? | `7` |

**1. Layers** (what is in the scene)
- Populations (Knowledge, Ontology and Agents scoping)
- Memory cloud
- Cluster hulls
- Splat scene (XR)
- Codescape link

**2. Explore** (which part I am looking at)
- Search
- ADR-2185 widgets (timeline, histograms, category bars)
- Filters
- Grouping runs
- Memory query
- Query builder and Pins (XR)
- Ontology browser

**3. Encode** (what colour, size, edges and labels mean)
- Colour by
- Size by
- Legend
- Nodes, Edges, Labels (with the label budget)
- Emphasis colour
- Analytic overlays

**4. Layout** (where things sit)
- Mode
- Forces
- Semantic forces
- Shape (hierarchy, planes, radial, dual disc)
- Simulation
- Reset layout

**5. Look** (how it renders)
- Nodes (overview sprite size, gem LOD threshold, gem material)
- Edges (overview line, tube LOD)
- Lighting
- Emphasis glow
- Ambience (particles, wisps, fog)
- Animation
- Motion smoothing

**6. Agents & Governance** (who is acting and what was decided)
- Agent operations
- Agent appearance and colours
- Governance (case queue, attribution, gate chips, provenance timeline)
- KPIs

**7. System** (how the app is running)
- Performance (quality gates, edge memory budget, label cadence, renderer fallback)
- Connection
- Account & sync (auth, Sync toggle, Solid pod)
- Services (TTS voice and speed)
- Headset
- Developer (debug logging, the ADR-2187 route flag)
- Help & keys

Rules for the seven sections:
- Every control lives in exactly one section and one subsection: two levels, matching ADR-2188 §6.
- XR's ten tabs collapse onto the same seven:

| XR tab today | Section |
|---|---|
| Graph | split by control: Spread to Layout, Colour to Encode, Layers to Layers |
| Layout | Layout |
| Shapes | Layout |
| Forces | Layout |
| Query | Explore |
| Pins | Explore |
| Key | Encode › Legend |
| Swarm | Agents & Governance |
| Session | System |
| Help | System |

### 2. Registry-driven mechanism
- `GroupData` gains `section` (one of the seven ids above). The rail and dock render sections, and the old group ids become subsections.
- `buildManifest` (run by `client/scripts/emit-settings-manifest.ts`) emits a new `ia.json` (section → subsection → field keys and labels). It writes two committed copies: one beside `settings-manifest.json`, and one at `xr-client/data/ia.json`. `hud.gd` builds its tab bar from the XR copy.
  - The precedent is `semantic_fields.json`. Its two copies (`client/src/features/control-center/registry/semanticFields.json` and `xr-client/data/semantic_fields.json`, which are byte-identical today) are pinned to their Rust source by a test at `crates/visionclaw-domain/src/types/semantic_config.rs:659-660`.
  - `ia.json`'s source is the TypeScript registry, so its pin is a Vitest test instead. The test regenerates the document and asserts that both committed copies equal it. That way the two clients cannot drift apart silently.
- Each field gets a derived **scope** from `serverBucketFor`: `shared` (physics), `server` (other buckets) or `browser` (null). `SettingRow` shows it as a badge.
  - `shared` controls carry the text "Changes the layout for everyone".
  - The dock's Layout dials carry the same marker.
  - The XR HUD shows the same badge.
- Hotkeys are generated from section order (1–7), so every advertised hotkey can be typed. `?` opens a generated shortcut sheet that lists every binding and wires the dead `controlcenter:help` and `show-keyboard-shortcuts` events.

### 3. Dock (desktop) and wand HUD header (XR)
- **Left: Layout dials.** These are the shared dials.
  - **Spread** replaces Density. The semantics stay the same, but the name now matches the direction.
  - **Motion** stays.
  - Both carry the shared marker.
- **Middle: view dials.** These are browser-scoped.
  - **Labels** replaces Focus. It is retargeted to the ADR-2186 overview budget, 0→120 labels.
  - **Glow** replaces Luminosity. It is retargeted to ambient light plus ADR-2182 emphasis-glow intensity and no longer touches global bloom.
  - **Atmosphere** stays. It is now the only control with that name; the fog toggle becomes "Fog".
- **Then:** the Physics switch, **Reset layout** (with confirmation, and a toast for the result), **Fit** (split button with ADR-2180 scope: Focus body / Both graphs / Whole scene), **Legend** (toggle), and **Explore** (opens the ADR-2185 panel).
- **Then:** 7 section icons, Ask, and an overflow menu holding Codescape.
- Dials show `aria-valuetext` naming what each one changes (for example "Spread 60% — repulsion 256").
- At widths below 1180 px the dock collapses the dials into a single "Dials" popover. It never positions off-screen.
- XR gets Fit, Legend and Explore as header buttons on the HUD, plus the same five dials as ± steppers on Layout and Look.

### 4. Chips and overlays
- All fixed surfaces use one z-scale and one corner layout:
  - Bottom-left: Agents, then Governance.
  - Bottom-right: Status, then KPI. Fit moves into the dock.
  - Bottom-centre: the dock only. The layout-mode label moves into the Layout dial tooltip and the Status flyout.
  - Top-right: Explore, Memory explorer, and NodeDetailPanel as tabs of one right-hand drawer.
  - What a chip opens is pinned to its edge of the screen, above the dock, beside the settings panel or
    the drawer where one is open, and one is open per side (`CornerPanel`, 2026-12-26). What was typed in a panel
    that gives way is kept. KPI, Status, Governance and Headset signer opened from the chip itself: they lay on the dock's controls and
    pushed the other chips aside. Agents, which opens when its node is selected, does not take the place of an open panel.
- Warnings (voice and similar) go to a mounted toast region at the top-centre, never over controls.

### 5. Filters follow ADR-2183
- **Explore › Filters** (`nodeFilter.*`) and all ADR-2185 widgets write the highlight mask by default.
- A single "Hide filtered nodes" switch keeps today's server-side removal for users who want it.
- **Layers › Populations** (`nodeTypeVisibility.*`, XR `set_type_visible`) stays as scoping, which is the ADR-2179 P3 exception for population scoping. On the XR HUD the type toggle (Knowledge / Ontology / Agents) is in Layers › Populations; it hides nodes, with the hint "Show / hide" (`hud.gd:641-653`). It is not an Explore › Filters grey-out control.

### 6. Delete, merge and rename

Controls are deleted, merged or renamed as follows.

**Delete (37 paths, no reader)**
- `nodes.perNodeGlow`, `nodes.enableMetadataShape`, `ontology.ringTintByClass`
- `labels.textOutlineColor` and `textOutlineWidth`
- `qualityGates.maxNodeCount` and `gnnPhysics`
- `perplexity.*` (3) and `pocketTts.apiUrl`. The server reads its own config for these.
- The whole Immersion (XR) group, `xr.*` (5). Headset quality moves to System › Headset as read-only status from the XR client.
- `visualisation.graphs.visionclaw.{nodes.nodeSize,opacity,metalness,roughness; edges.*; labels.*}` (12)
- `agent.healthColors.*` (4), `agent.swarmTint`, `membraneOpacity`, `showHealthBar`
- The Decisions group (2)

**Replace (3)**
- `nodes.sizeScheme` is replaced by ADR-2184 Size by.
- `edges.widthByWeight` is replaced by ADR-2181 Edges › Width by.
- `edges.colorByType` becomes the "Relationship type" option of Edges › Colour by.

**Merge**
- The three edge colours (`edges.color`, `knowledgeGraph.edgeColor`, `ontology.edgeColor`) become one "Edge colour", stored per graph mode. Today `edges.color` is shadowed in both modes (`GraphManager.tsx:664-670`).
- `qualityGates.showClusters` and `showCommunities` become Colour by = cluster / community.
- The dock Physics switch and `physics.enabled` are one control in two places.
- The scrubber's Diff checkbox and `provenance.diffMode` are one control.
- The Memory explorer panel controls stay where they are but go through `useSettingField`. Their registry fields move to Explore › Memory, so the panel and the registry share one source.
- CommandInput keyword rules stop writing paths directly. Each rule becomes a `macro` or registry call, so magic numbers live in one place.

**Rename**

| Old name | New name |
|---|---|
| Density | Spread |
| Focus | Labels |
| Luminosity | Glow |
| Atmosphere toggle | Fog |
| Bloom Glow | Emphasis glow |
| Max Edges Ceiling | Edge memory budget |
| Node Color | Fallback node colour |

Enum options get display labels, for example "Graph distance (SSSP)" and "File size". Technical force names keep their label but gain a plain subtitle, for example "FA2 Scaling Ratio — how far clusters push apart".

### 7. Where each existing subgroup goes

This table is the subgroup-level map. The per-path table, all 268 rows, is Appendix A of the audit and is generated by the script named in Verification.

| Old group › subgroup | New home |
|---|---|
| Motion › Core Forces, Repulsion & Spacing, Constraints | Layout › Forces |
| Motion › Simulation, Bounds | Layout › Simulation |
| Motion › Layout Forces | Layout › Shape |
| Motion › Layout | Layout › Mode |
| Motion › Semantic: * (8 subgroups) | Layout › Semantic forces |
| Motion › Smooth Movement | Look › Motion smoothing |
| Look › Nodes | Encode › Nodes (colour-by, size-by) and Look › Nodes (size gain) |
| Look › Edges, Graph-Type Visuals | Encode › Edges |
| Look › Lighting & Rendering | Look › Lighting. `maxEdgesCeiling` and `softwareFallback` go to System › Performance. |
| Look › Selection | Encode › Emphasis |
| Look › Bloom / Glow | Look › Emphasis glow |
| Look › Gem Material | Look › Nodes (close-up gems) |
| Labels › Labels | Encode › Labels. `labelLayoutEvery` goes to System › Performance. |
| Filtering › Node Types | Layers › Populations |
| Filtering › Node Filtering | Explore › Filters |
| Filtering › Run Grouping | Explore › Grouping |
| Filtering › GPU & Quality Gates | System › Performance |
| Filtering › Cluster Visualisation | Encode › Colour by and Analytic overlays |
| Filtering › Cluster Hulls | Layers › Cluster hulls |
| Effects › Scene Particles, Energy Wisps, Atmosphere/Fog | Look › Ambience |
| Effects › Animation | Look › Animation |
| Effects › Embedding Cloud | Layers › Memory cloud |
| Effects › Memory Explorer | Explore › Memory |
| Immersion (XR) | deleted; System › Headset (status) |
| Intelligence (AI) | System › Services (voice and speed only) |
| System › Renderer | System › Performance |
| System › Authentication | System › Account & sync |
| System › Network | System › Connection |
| System › Debug Logging | System › Developer |
| Agents › * | Agents & Governance › Agent appearance, Agent colours, Agent operations |
| Decisions | deleted |
| Provenance › * | Agents & Governance › Governance |
| Panels Solid Pod / Ontology | System › Account & sync / Explore › Ontology |

### 8. Where the ADR-2179..2188 controls go

| Control | Home |
|---|---|
| Fit scope (2180) | Dock Fit split button; persisted per client under System › Account & sync |
| Edge fade px thresholds, minimum alpha, width by (2181) | Encode › Edges |
| Dropped-edge notice (2181) | In-canvas notice. Budget under System › Performance. |
| Overview node pixel size min/max, gem LOD threshold, gem budget (2182) | Look › Nodes |
| Bloom scope (2182) | Look › Emphasis glow |
| Grey-out strength, highlight colours (2183) | Encode › Emphasis |
| Colour by, Size by, palette, legend (2184) | Encode, plus the Legend dock toggle |
| Timeline, histograms, category bars, search (2185) | Explore |
| Label budget tiers 40/40/100, priority column (2186) | Encode › Labels, plus the Labels dial for the overview tier |
| cosmos.gl `/overview` flag (2187) | System › Developer |
| XR overview size, edge count, label budget (2188) | The same sections on the HUD |

## Consequences
- **Discoverability.** A user can say where any control lives from its section name. XR and desktop share one map, so documentation and help are written once.
- **Registry migration.** The dead groups and fields go away (37 deletions, 8 merges). The registry tests that pin group count, hotkeys and `fieldCount` (`registry/__tests__`) and the e2e test ids built from group ids must be updated in the same change. Test ids derived from paths do not change.
- **Persisted state.** Deleted paths stay in users' persisted `graph-viz-settings-v2` and in server stores. Add a one-way migration in the settings-store `merge` to drop them, and remove them from `defaults.ts`, `settings.ts` and the Rust config structs in a follow-on change. Removing the Rust fields affects the wire, so it is recorded in `docs/PROTOCOL-registry.md`.
- **Rebuilt surfaces.**
  - CommandInput must be rewritten as a thin layer over macros and the registry.
  - The dock needs a responsive layout.
  - The chips need one shared corner and z-index scheme.
- **XR work.** `hud.gd` must read `ia.json` and persist its view preferences (colour mode, layout mode, Reduce motion, Low-cost visuals, HUD position) to `xr_prefs.cfg`.
- **ADR-2181 premise.** ADR-2181 §2 says edge colour "keeps today's `colorByType`". Today that toggle does nothing: type colouring and weight-based width are both applied unconditionally (`useEdgeBufferComputation.ts:130-135`). The "Colour by" and "Width by" selects defined here make that behaviour visible and adjustable.
- **Governing doc.** No governing document is amended by this proposal. On acceptance, the IA and the scope badges are added to `docs/XR-client.md` and to the desktop governing document in the same change, as AGENTS.md requires.
- **Retargeted dials.** Labels and Glow change meaning. Users with saved dial positions will see a different result after upgrading. This is accepted: the old targets are superseded by ADR-2182 and ADR-2186.

## Verification
- Implementation evidence at `b018ca0f3` (desktop):
  - `npx tsc --noEmit`: clean. `npx vitest run`: 181 files, 1750 tests passed. `npx vite build`: built.
  - Registry tests (b)–(b5): seven sections, one placement per field, the 40 removed paths absent, scopes derived from buckets, both `ia.json` copies equal to `buildIa()`.
  - Old-blob tests: `client/src/store/__tests__/adr2189OldBlob.test.ts`, `client/src/api/settings/__tests__/adr2189ServerStrip.test.ts`; Rust `quality_gates_with_retired_keys_still_deserialise`, `node_settings_with_retired_metadata_shape_still_deserialise`, `a_retired_key_path_is_accepted_and_ignored`.
  - Shell tests: every advertised hotkey opens its section; `?` and `show-keyboard-shortcuts` open the sheet; a collapsed dock is `inert`; dials expose `aria-valuetext`.
  - Occlusion probe on a worktree dev build: 0 of 23 dock and chip controls covered or off-screen at 1280x900 and at 1024x768 (before: 7 and 12). With the Encode section open at 1024x768, 0 of 31 controls, including the panel rail, search and close button. At 800 px the dials fold into one menu.
- Proposal evidence: the audit at `c360202db`.
  - Dead-control scan: `node dead.js <worktree> readers.json`, with the script in Appendix B of the audit and per-path greps listed in §4.
  - Occlusion: `elementsFromPoint` probes in the live app.
  - Global physics scope: `settings_routes.rs:602-606`.
- Mapping table: generated from `settings-manifest.json` by a subgroup → section map with per-path overrides. It has 268 rows and 0 unmapped (K 213, D 37, M 8, R 6, W 4).
- **Acceptance checks for the implementation:**
  - Every manifest field has a `section`.
  - A Vitest parity test shows both committed `ia.json` copies equal the regenerated document. A GUT test shows the HUD tab list equals `ia.json`'s sections.
  - Each hotkey in an aria-label fires its handler (unit test).
  - At 1024x768 and 1280x900, `elementsFromPoint` at the centre of every dock, chip and Fit control returns that control.
  - The dead-scan script reports 0 paths with no reader.

## Implementation (2026-11-06)

Desktop built on `feat/gv-menus` (rebased onto the integration branch; final wiring at `b018ca0f3`).

**Built as decided**
- Seven sections and hotkeys 1–7 from `registry/placement.ts`; every field placed once, and the registry test fails on an unmapped field.
- `ia.json` emitted to the client and to `xr-client/data/`, with a Vitest test that both copies equal a fresh `buildIa()`.
- A scope badge on every row; the shared dials and Reset layout carry the "changes the layout for everyone" marker.
- The 40 removed paths (37 dead, 3 replaced) are gone from the registry, defaults and types. Old blobs load on both sides: the client strips them on rehydrate and at the settings API boundary, and the server ignores them in stored documents and path updates. There are tests for each.
- One write path (`state/settingWrites.ts`) for settings rows, dials and the Ask box.
- The dock layout from §3, the corner layout from §4, the generated shortcut sheet and `/` from §2.

**Scope wording corrected**
- §2 assumed non-physics server settings follow the account. They do not: `settings_routes.rs` stores each bucket under a constant key (`physics`, `visual`, `quality_gates`, `node_filter`; rendering lives in the settings actor), so every viewer loads them.
- The scope text is therefore "Changes the layout for everyone" (physics), "Saved on the server for every viewer" (other server buckets) and "This browser only".
- A dial's scope is derived from the paths it writes. Glow, Labels and Atmosphere are server scope, not browser scope.

**Placement changed from the tables above**
- `graphView.fitTarget` sits in Explore › Camera, not System › Account & sync: it chooses what you are looking at.
- `graphView.overviewEdges.*` (width, fade, minimum opacity, glass up close) sit in Look › Edges, not Encode › Edges: they set how edges render, not what they mean. Encode › Edges keeps the edge colours.

**Not built yet**
- ~~The XR HUD reading `ia.json`, its GUT parity test, and persisting the XR view preferences.~~ Built; see *Amendment — 2026-11-06 (settings-integrity merge)*.
- §5 filter behaviour: built by gv-explore. Filters grey out by default, and Explore › Filters › "Hide filtered nodes" (`graphView.explore.hideFiltered`) removes them instead. The older server-side node filter stays, labelled "Filter on server (hides nodes for every viewer)".
- §4 warnings region: the voice-support warning became a dot on the Status chip and a note in its flyout, not a top-centre overlay (at 1024 px a top-centre warning covered the settings panel header). Toasts are transient and sit at the top centre.

**Integration (wired at `b018ca0f3`)**
- `control-center/integrationSlots.ts` re-exports the lane APIs and nothing else imports them:
  - render: `requestFit`, `OverviewEdgeNotice`;
  - explore: `ExplorePanel`, `GraphLegend`, `clearAllFilters`, `useActiveFilterCount`, `HIDE_FILTERED_SETTING_PATH`.
- Dock Fit frames the stored `graphView.fitTarget`; its chevron saves a scope and fits to it.
- Explore (the dock button "Explore panel", or `/`) opens `ExplorePanel` in a right-hand drawer that ends above the dock. Esc closes it. The panel's own Clear filters calls `clearAllFilters()`; the dock button shows `useActiveFilterCount()` as a badge.
- `GraphLegend` is always mounted, because it installs the colour/size encoder. It renders only while Encode › Show legend is on.
- `OverviewEdgeNotice` is mounted in the canvas container outside `<Canvas>`, at the top centre.
- New setting `visualisation.graphView.explore.hideFiltered` (default false) sits in Explore › Filters.
- The Labels dial drives the ADR-2186 budget. The Glow dial's readout names the bloom scope it applies to.
- `knowledge.labels.desktopFontSize` lost its reader in the render merge, so it was retired with the other removed paths (41 in all).
- The probe on the wired build found 0 controls covered at 1280x900 (60 controls, explore drawer open) and at 1024x768 (23 controls, drawer open, dials folded into the Dials menu).

**Drawer and merges (closed 2026-11-06, `d3f132049`)**
- One right-hand drawer (`control-center/drawer/RightDrawer.tsx`) holds the explore panel, the Memory explorer and node detail as tabs. Before, the Memory explorer (absolute, top-right) and node detail (fixed, z 1100) covered the explore drawer and each other with the memory cloud on.
  - Tablist with arrow, Home and End keys. Esc inside the drawer closes the active tab, and only that: the capture-phase hotkey handler leaves Esc to the drawer when focus is inside it. The open drawer is a scene occluder, so Fit frames the graph in the space it leaves free. Focus moves in when a control opens the drawer and returns to that control on close.
  - A node selection opens the Node tab without taking focus and is announced in a polite live region. This closes the NodeDetailPanel part of audit finding 15. Closing the Node tab deselects the node and returns to the tab shown before it.
  - The Memory tab exists while the embedding cloud is on. It is shown when the cloud is switched on and the drawer is closed.
  - Each tab panel has its own error boundary. The live probe found that an agent-marker selection (no `neighbors`) made NodeDetailPanel throw, and inside the control centre that took the dock down. The payload is now normalised, and both cases have tests.
- The Memory explorer writes through `useSettingFieldGroup`, the group form of `useSettingField` on the one write path. Its inner Explore tab is now Browse, so it does not clash with the drawer tab.
- The timeline Diff checkbox writes `provenance.diffMode`, and the timeline store follows the setting from either surface. Both surfaces are labelled "Timeline diff".
- Merges (`store/settings/retiredPaths.ts` `MERGED_PATHS`; 44 removed paths in all):
  - One edge colour per graph mode: `graphTypeVisuals.{knowledgeGraph,ontology,agent}.edgeColor`. The generic `graphs.knowledge.edges.color` only ever showed in agent mode. It is retired and its stored value moves to `agent.edgeColor` (`RENAMED_PATHS`), without overwriting an existing value.
    Since 2026-12-26 the three per-mode colours are retired as well, and `RENAMED_PATHS` with them: every edge is written the colour of its relationship type, so none of them was ever seen (ADR-2238).
  - `qualityGates.showClusters` and `showCommunities` coloured nothing. They are retired, and Encode › Colour by = Cluster / Community (`graphView.explore.colorBy`, ADR-2184) is the control. The Ask box's "show clusters" now sets Colour by = Cluster. The colour scheme keeps its own Cluster and Community options, but GemNodes skips knowledge nodes for them (`GemNodes.tsx:576,582`), so Colour by is the one that works on the whole graph.
  - `showClusters` defaulted to on, which alone kept analytics ingestion running. The ingestion gate in `nodeAnalyticsStore.ts` now names the real consumers (the ADR-2186 label budget and ADR-2184 explore columns), with a test.
  - The renderer reads to delete went to gv-render as file:line lists: GemNodes.tsx:707-708 and :950, ClusterHulls.tsx:222-226, GraphManager.tsx:713-719 (agent branch), GlassEdges.tsx:349/389/396/415/449/459, GlassEdgeMaterial.ts:127.
  - gv-render removed those reads in `f6ab77deb`. The retired fields then left the client types and the eager-load path list (`84a4744ef`).

**XR placements recorded (corrects a phase-2 coordination note)**
- The HUD type toggle sits in **Layers › Populations**: population scoping that hides nodes (§5), with the hint "Show / hide". An earlier lane message placed it in Explore › Filters as "Show / grey out"; that was wrong, and this record supersedes it.
- The HUD's "Edges N of M drawn" badge (`EdgeBadge`, `hud.gd:466`) is a status readout in the HUD header, not a setting, so it has no section. Its desktop counterpart is `OverviewEdgeNotice`.

**Narrow widths (`f6b68521f`)**
- `hooks/useExclusiveSidePanels.ts`: the settings panel and the drawer never overlap. When both fit, they stay open together. When they do not, the one opened last wins. They stop fitting below about 830 px at default widths, or at any width with the panel dragged wide (it goes up to 900 px).
  - Opening a drawer tab closes the panel.
  - Opening a section, or dragging the panel wider, hides the drawer and keeps its tab, without deselecting.
  - A window resize that stops them fitting closes the panel.
- Live probe: at 800x700, each of four open sequences showed one surface at a time, with 0 controls covered. At 1024x768, both stayed open side by side (0 of 57 covered). Dragging the panel to 700 px hid the drawer (0 of 54 covered).
- The probe also found that the DOM width lags the store during a drag, which first left the drawer over "Close settings". Widths now come from the store.

## Amendment — 2026-11-06 (settings-integrity merge; re-verified at `809a859aa`)

**The XR side is built.** Earlier text in this record said the XR HUD was not built, and that is wrong. The acceptance boundary, the status line and the "Not built yet" list are corrected to point here.
- `xr-client/scripts/hud_ia.gd` reads `res://data/ia.json` (`:19`, `load_doc` `:88`). It falls back to a built-in seven-section list when the file is missing or malformed (`:24-35`).
- `hud.gd` preloads it (`:271`) and builds the tab bar and per-section rails from it (`:510`, `:1922-1961`).
- The GUT parity tests are in `xr-client/tests/unit/test_hud_ia.gd`: the committed document parses as the seven sections (`:29`), the fallback matches it (`:38`), and every XR subsection is the desktop's or listed as headset-only (`:68`).
- The XR view preferences persist in `user://xr_prefs.cfg` (`xr_prefs.gd:17`, `:83-98`; `75c94eeda`).
- The two `ia.json` copies are byte-identical (same SHA-256).

**Edges moved from Encode to Look (`2bd1cbc1b`).**
- Encode's subsections are now `Colour & size`, `Labels`, `Emphasis` and `Analytic overlays` (`client/src/features/control-center/registry/placement.ts:44-48`). `look|Edges` and `look|Graph-Type Visuals` map to `['look', 'Edges']` (`:123-126`).
- Look › Edges holds edge width, the three per-mode edge colours, the overview-edge controls, and Edge Opacity, which `PATH_BEFORE` places directly before the long-edge fade floor (`placement.ts:199-201`).
- The *Implementation* note's sentence "Encode › Edges keeps the edge colours" and the §-tables that put edges in Encode are superseded by this placement.
- XR mirrors it: Encode's page groups are `Colour & size` and `Labels`, and Edges is a group of the Look page (`hud_ia.gd:51-53`, `:60-62`).

**Retired in the same merge** (`client/src/store/settings/retiredPaths.ts`):
- Dead paths (`:25-28`): `graphs.knowledge.nodes.opacity` (no renderer reads it), `qualityGates.ruvectorEnabled`, `auth.enabled` and `auth.required`.
- Replaced paths (`:83-87`): `visualisation.bloom.{enabled,intensity,strength,threshold,radius}`. The legacy bloom group defaulted on and overrode the Emphasis glow controls, so `visualisation.glow.*` is now the only glow source.
- Neither `bloom.*` nor `nodes.opacity` appears in either `ia.json`.
- Removed paths now total 53 (41 dead, 9 replaced, 3 merged; `ADR_2189_REMOVED_PATHS`, `:116`), against 44 before.

**Scope (`7800b213f`).** `maxEdgesCeiling`, `softwareFallback` and `labelLayoutEvery` tune one machine's GPU and CPU, so they have no server bucket. They are scoped "This browser only" and stay in System › Performance. (`labelLayoutEvery` was removed on 26 December 2026: since ADR-2186 nothing read it.) The agent colours stay shared.

**Unchanged.** `visualisation.graphView.explore.hideFiltered` sits in Explore › Filters (`placement.ts:191`), as recorded above. The seven sections, their hotkeys and the generated-from-registry rule (the Decision) hold.

Re-run: `git diff c7c78c88d..809a859aa -- <verified_paths>`. I checked this by reading that diff and the XR scripts cited; Vitest and GUT were not re-run for this stamp.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `809a859aa`:
- `2e804b86d` retires `labelDistanceThreshold`. ADR-2186 labels are a fixed, priority-ranked budget with no distance cull. The field leaves both `ia.json` copies, and `visualisation.graphs.<graph>.labels.labelDistanceThreshold` joins `client/src/store/settings/retiredPaths.ts`.
- `ce5bf3f6b` adds **Edge Budget** (`overviewEdgeBudget`, path `visualisation.graphView.overviewEdges.capacity`, a `select`, server scope) to both copies, as the desktop counterpart of the headset Edges limit (ADR-2181 D4).

The two copies are still byte-identical: `client/src/features/control-center/registry/ia.json` and `xr-client/data/ia.json` have the same SHA-256. The seven sections are unchanged. **Decision unaffected.** Re-run: `git diff 809a859aa..7bd25427e -- <verified_paths>`. Checked by reading that diff and hashing both files; the registry and `test_hud_ia` tests were not re-run for this stamp.

## Amendment — 2026-11-10 (ADR-2192, `7a6adcc83`)

Governed-path change: `placement.ts` maps the new source subgroup `quality|Ontology Pipeline` to System › Services. `ia.json` (both copies) is regenerated by `npm run gen:manifest`. New controls:
- Layout › Forces › Communities & constraints: Reasoner Constraints and Reasoner Constraint Strength (shared physics).
- System › Services: Run Ontology Reasoner, Domain Root Nodes and Write Inferred Edges (quality gates, applied at the next sync).
- Explore › Filters: Max Nodes (server removal), and a readonly Nodes Shown line (`readout: 'nodeFilterCount'`, a transient localKey field, never a stored path).

Section counts are now explore 30, layout 82 and system 27, pinned in `registry.test.ts`. The seven-section structure and the two-level rule hold (`(b2)`, `(b5)` pass). **Decision unaffected.**

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 7a6adcc83..b188b0397 -- client/src/features/control-center/registry/ia.json xr-client/data/ia.json`. Both copies gain the same two toggles under Layers > Cluster hulls (`clusterHullLabels`, `clusterHullBridges`, ADR-2206, `scope: server`); the document still has seven sections, so the seven-section architecture holds, and the two committed copies stay identical. The "11 groups, 268 fields" in the Context is the pre-change audit and is not restated. The Vitest test that regenerates `ia.json` and compares both copies was not run (no npm in this pass); the two diffs were compared by eye and are identical.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `RightDrawer.tsx`: a node opened from search results has a "Back to results" button that restores the scroll position, and its label follows an edit to the node. The seven sections, their order and the two-level rule are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Amendment — 2026-12-23 (advanced subsections start folded on the desktop)

The desktop panel shows 20 subsections folded until someone opens them: the advanced forces, semantic forces and simulation tuning in Layout, close-up node, glow, animation and motion tuning in Look, agent colours and the governance timeline, and services and developer logging in System. Layout opens with 23 controls showing instead of 82. The divider becomes a button that says how many settings are inside, and the choice is kept in the browser (`controlCenter.unfoldedSubsections`), not in the stored settings.

- The list is `client/src/features/control-center/registry/advancedSubsections.ts`. `placement.ts` and `ia.json` are unchanged, so the headset menu is too.
- Search still covers every section, and jumping to a setting from the command palette unfolds the subsection it is in.
- Tests: `advancedSubsections.test.tsx`, `shell.test.tsx`. Not tried in a running browser.

## Re-verified 2026-12-23 (`9b98f7f38`, one HTTP client)

`MacroBar.tsx`: the layout reset goes through `UnifiedApiClient` instead of `axios`. No section, control or placement changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed (2,365 tests).

## Re-verification — 2026-12-23 (`ec724b979`)

`RightDrawer.tsx`: when the memory cloud is on, a visitor who cannot use it (signed out, or refused by the server) is shown Explore rather than Memory; the Memory tab stays (ADR-2243, proposed, amending §3). One drawer, three tabs, no occlusion change. **The decision holds.** `RightDrawer.test.tsx` passes.

## Re-verification — 2026-12-23 (`cc2c20111`)

`RightDrawer.tsx`: closing a node no longer returns to a Memory tab the drawer had opened by itself and the server has since refused (ADR-2243). `SettingsPanel.tsx` marks itself as an overlay while open, so the camera and the labels keep clear of it. The tabs, sections and their order are unchanged. **The decision holds.** `RightDrawer.test.tsx` passes.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

`RightDrawer.tsx` is as checked at `cc2c20111`. No section or its order changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree; the client suite passed (2,490 tests).

## Re-verified 2026-12-24 (`e48fe44e3`)

`MacroBar.tsx`: the button that opens Explore has a magnifier and, unless the dock is compact, the word "Explore", in place of an unlabelled funnel. What it opens, the sections and their order are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed (2,769 tests).

## Re-verified 2026-12-24 (`628f51b63`)

`MacroBar.tsx`: the Fit button shows in words what it frames, and its menu uses the same names; what it does is unchanged. `RightDrawer.tsx`: the title of a selected demo agent says so. Sections, order and placement are unchanged. **The decision holds.** Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`b00727da4`, the desktop after a reconnect)

`RightDrawer.tsx`: an update may say that the selected page has another number now. Tabs, sections and what opens the drawer are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`3ad9e187a`, sign-out and withdrawn pages)

`RightDrawer.tsx`: the text read out is cleared when a node is closed, and the tab's title when its page is no longer shown. The sections, their order and the keys are the same.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed.

## Note — 2026-12-24: the headset gets places of its own (ADR-2270, proposed)

The panel no longer shows the seven sections as tabs. It has six places in plain words, each mapped to these sections, and four actions on every page; ADR-2270 has the rule and its reasons. That replaces, for the headset only, the table of XR tabs in part 1, "`hud.gd` builds its tab bar from the XR copy" in part 2 and the HUD's header buttons in part 3. The sections, their order, `ia.json` and its generator, the scopes, and all of the desktop stay as decided here. `hud_ia.gd` still reads `ia.json`, and a test fails when a section has no place in the headset.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

The physics sliders are built from the server's table, the manifest names a slider's track, the hierarchy's three shapes stand under Layout > Hierarchy, three controls that moved nothing are gone from the panel, and `retiredPaths.ts` holds the visual keys whose unit changed. Seven sections, their order and the generator are the same.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`MacroBar.tsx` hands the arrow keys to the Spread dial as steps; `settingWrites.ts` moves the two stored node sizes of ontology and agents together, behind one row under Look. Seven sections, their order and the generator are the same.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`d63370f06`, the size of a room is a setting)

The desktop gains one row, Look › Headset › Room Size, in its shared section, and both copies of `ia.json` carry it. The seven sections are unchanged.

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

**Note 2026-12-25: the dock is flat in a low window.** In a window of at most 800 px height the five dials fold into the "Dials" menu, as they do in a narrow one (`useDockCompact`), and the Physics switch has its word beside it if the window is wide enough. In a narrow one the Fit button has only its sign, which leaves room for the last buttons. The dials open in a dialog and no longer in a menu, narrow windows included: a menu keeps Tab and the arrow keys to itself, so no dial could be reached by keyboard. On a laptop of 1366x768 the two bottom rows took 138 px; they now take about 100.

## Re-verified 2026-12-25 (`7426466f4`, feat(client): the dock is flat in a low window)

In a window of at most 800 px height the five dials fold into their menu, as in a narrow one.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`166f7d5b7`, fix(client): the folded dials by keyboard, and every dock control on screen)

From the review of 959e88569: a dialog in place of the menu, which kept Tab from the sliders; in a
narrow window the words give way; capitals by one rule for every reader; tests for both changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`2175efee9`, feat(client): page and ontology nodes shine in their own colour)

The glow was a fixed blue or violet, dimmed by quality, age and authority; it hid the colour
scale. Gem Glow and Gem Pulse act now, four controls without effect are gone, and Gem IOR is
called Edge Reflection, since it acts on edges alone (ADR-2273).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`4260f9274`, fix(client): one glow for pages and ontology nodes, and a touch that shows on every colour)

From the review of 12d882001: the strength of the glow follows Gem Glow and Gem Pulse alone, the
brightening by an agent's touch is no longer capped, five controls nothing reads are gone, and
GemNodes and GlassEdges have tests that catch the reviewer's plants.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`f1c1a64fb`, Merge main (node colours, #170) into desk-names)

Text conflicts only, in CHANGELOG and ADR-2189: both sides kept.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3519d59f4`, feat(client): Fit frames what a filter leaves)

While a clause of Explore is active the dock's button reads Fit matches and frames the nodes that pass.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`d9c8c4511`, fix(client): the dock measures anew at another height, and the dials stay above their button)

From the review of 492f14dc4: a dock that had folded for width stayed so after the window became low, and
the open dials kept their place when the window changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`793521f42`, fix(client): Fit matches frames the rows the Explore panel counts)

From the review of 216e4ed8a: the camera followed a changed filter, a shown path or an all-passing clause
left the button without effect, and the tests did not notice an inverted mask.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`3170d10ce`, fix(client): a setting without a value shows what acts)

Edge memory budget showed 0 while the renderer used 65,536. Label Layout Cadence is removed: nothing has read it since ADR-2186.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`70451c019`, fix(client): a deletion that runs cannot seem to be cancelled)

Back to results keeps keyboard focus. New data for the node being read moves neither the page nor focus.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`c644887f6`, docs: the guide says whom a dial changes)

Glow, Labels and Atmosphere are saved for every viewer. Buckets, the status chip and the sign-in are described as they are.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`32872641c`, fix(settings): colour rows show the colour drawn; four that did nothing are gone)

A kind of agent without a set colour shows its own colour, not white. "Default / Other" colours every kind without one. The three edge colours per mode and the agents' base colour had no effect.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 12 clauses hold, 11 differ, 0 cannot be shown from the source, 4 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

21 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Headset, Help, the Codescape link, KPIs and the case queue are in other places than the section table says. (VC-MENUS-PARTLY-BUILT)
- The headset shows the badge for shared settings on the Layout pages only. (VC-MENUS-PARTLY-BUILT)
- The dials fold when the dock is too narrow for them, not at 1180 px. (VC-RECORDS-WORDING)
- Of the five dials the headset has Spread and "Labels at once". (VC-MENUS-PARTLY-BUILT)
- The Layout dial's tooltip does not name the layout mode. (VC-MENUS-PARTLY-BUILT)
- There is no read-only headset status. (VC-MENUS-PARTLY-BUILT)
- Command rules still hold paths and values of their own (`CommandInput.tsx`). (VC-MENUS-PARTLY-BUILT)
- The list of folded subsections has 19 entries, not 20. (VC-RECORDS-WORDING)
- There is no "Width by" for links. (VC-MENUS-PARTLY-BUILT)
- Developer has no route flag; its record, ADR-2187, is archived. (VC-RECORDS-WORDING)
- The headset does not keep the position of its panel. (VC-MENUS-PARTLY-BUILT)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- S1: seven sections in fixed order, desktop hotkeys 1-7, every control in exactly one section and one subsection (`client/src/features/control-center/registry/placement.ts:35-115`, `registry/ia.json`)
- S2: ia.json is generated from the registry, two committed copies kept equal, pinned by a Vitest test (`client/scripts/emit-settings-manifest.ts`, `client/src/features/control-center/registry/ia.json`)
- S2: derived scope (shared / server / browser) shown as a badge on every SettingRow; dock layout dials carry the shared marker (`registry/manifest.ts`, `SettingRow.tsx`)
- S2: hotkeys from section order, '?' opens a generated shortcut sheet, controlcenter:help and show-keyboard-shortcuts are wired (`control-center/hooks/useControlCenterHotkeys.ts`, `help/controlCenterBindings.ts:30`)
- S3: five dials Spread, Motion, Labels (0-120), Glow, Atmosphere, with aria-valuetext saying what each changes (`registry/macros.ts`, `MacroDial.tsx`)
- S3: Glow drives ambient light and emphasis glow only, not global bloom **But:** unless "Glow scope" is set to the scene. (`registry/macros.ts`, `registry/groups/graphView.ts:53`)
- S3: Physics switch, Reset layout with confirmation and result toast, Fit split button, Legend, Explore, seven icons, Ask, overflow with Codescape (`client/src/features/control-center/macros/MacroBar.tsx:152`)
- S4: one z-scale, one corner layout, dock alone at bottom-centre, one right-hand drawer with Explore/Memory/Node tabs, one corner panel open per side, Agents does not displace an open panel (`drawer/RightDrawer.tsx`, `primitives/CornerPanel.tsx:23`)
- S4: warnings go to a toast region at top-centre (`client/src/features/design-system/components/Toast.tsx:16-17`, `client/src/app/App.tsx`)
- S5: filters write the highlight mask by default; one 'Hide filtered nodes' switch, off by default, removes; Populations is scoping (`useGraphFiltering.ts`, `features/graph/explore/filterRegistry.ts:97`)
- S6: Timeline diff and Memory explorer share the registry's setting path (`TimelineScrubber.tsx:80`, `MemoryExplorerPanel.tsx:599`)
- S6: technical force names gain a plain subtitle; enum options get display labels (`registry/groups/motion.ts:49`, `registry/types.ts:56`)

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

Four rows join Forces > Advanced in both copies of `ia.json`, which stay equal. Sections and levels are the same.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

Both copies of `ia.json` gained the same four rows, for repulsion by domain, with shared scope; the two files are identical. The clauses hold, with the differences listed earlier.
