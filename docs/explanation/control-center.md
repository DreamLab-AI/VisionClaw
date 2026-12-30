---
title: Control Center
description: Why the VisionClaw settings UI is a glass DOM overlay with progressive disclosure over a hero 3D canvas, rather than a docked tabbed panel — the registry SSOT, the macro/group/palette interaction model, and the frozen backend contract that makes it testable.
---

# Control Center

> [VisionClaw Docs](../README.md) · [Visualisation System](../visualisation/README.md) · [Explanation](README.md)

The VisionClaw client used to dock a 360px tabbed panel (`IntegratedControlPanel`,
nine tabs: graph, physics, effects, analytics, quality, system, xr, ai, developer)
permanently against the graph canvas. It carried 168 settings fields (grown to
**245 fields** in the current `registry/settings-manifest.json`) plus the
Solid Pod and Ontology panels, but gave every field equal visual weight regardless
of how often it was touched, and its `buttonKey` tab-shortcut badges were dead —
nothing bound the keys they displayed.

`client/src/features/control-center/` replaces it
with a re-imagined shell: the canvas is the hero, controls are a glass DOM overlay
that appears on demand, and the fields are organised by **user intent** instead
of by implementation area. This page explains the design thesis, the component map,
and the registry that keeps it honest against the backend. The seven sections, the dials and
the drawer follow [ADR-2189](../adr/ADR-2189-desktop-and-xr-menus-share-one-seven-section-information-architecture.md); the shell itself
goes back to [ADR-129](../archive/adr/ADR-129-control-center-reimagination.md).

VisionClaw now has **three** control surfaces, and this page covers all three: the
React desktop Control Center below (the bulk of the page); the **desktop graph-
interaction trio** — click-to-focus/fit, the node page-card panel, and additive
predicate expansion — that turns the canvas itself into a control surface
([§Desktop graph-interaction trio](#the-desktop-graph-interaction-trio)); and the
**XR HUD control centre**, the headset's own Six Places world-anchored equivalent
([§XR HUD control centre](#the-xr-hud-control-centre)). The desktop trio and the XR
HUD both descend from the Graph2VR-class interaction programme
([ADR-139](../archive/adr/ADR-139-immersive-interaction-adoption-programme.md)) and the XR
agent-swarm work ([ADR-140](../archive/adr/ADR-140-xr-agent-swarm-visualisation.md)).

## Design thesis

Three commitments shape every part of the rebuild:

- **The canvas is hero.** At rest, nothing but the graph is visible except a
  bottom-center dock and its flanking badge chips (**Agents**, **Governance / ACSP**,
  **Headset Signer**, and **People and roles** on the left; **Room**, **KPIs**, and
  **StatusSurface** on the right) — no permanent side panel claims screen width.
  Everything else is summoned and dismissed.
- **Glass DOM, not canvas UI.** Every control is a real HTML element (native
  `<input type="range">`, Radix `Switch`/`Select`) styled with a translucent
  `backdrop-filter` recipe (`.cc-glass`, `styles/control-center.css`), never a
  WebGL/R3F element. This is what makes the whole surface keyboard-navigable and
  automatable — a native range input gives `aria-valuemin/max/now` and a `.value`
  for free.
- **Three-layer progressive disclosure.** L1 (five macro dials, always visible in
  the dock) covers the common case with one twist of a dial. L2 (seven
  sections in a slide-out panel) covers deliberate tuning. L3 (the single field
  rows inside a section, or any one of them via `Ctrl+K`) covers the rare precise
  edit. Nobody has to wade through every row to change the glow.

None of this touches the write path or the physics engine. Edits still flow
`control → store.set(path) → zustand (immer) → autoSaveManager.queueChange` (500ms
debounce → bucketed `PUT`s), and R3F still reads positions and settings through the
existing subscription/trie paths — see [Client Architecture](client-architecture.md)
and [Physics & GPU Engine](physics-gpu-engine.md) for that machinery, which is
unchanged.

### Glass elevation discipline

Because the canvas is hero and everything is summoned, glass surfaces routinely
stack — a status flyout over its own badge chip, the settings panel over the busy
graph, the Solid/Ontology pods nested *inside* that panel. A single translucent
recipe for all of them let the lower layer bleed through the upper one, which read
as clutter. `GlassPanel` therefore carries an `elevation` prop (`styles/control-center.css`,
§5.1) with three tiers, so the blur treatment is driven from one primitive rather
than per-surface hacks:

| Tier | `cc-glass` class | Treatment | Applied to |
|---|---|---|---|
| `base` (default) | `.cc-glass` | `blur(14px)`, `card/0.62` tint — lightest, the graph reads clearly around it | The dock shell, the badge chips (Status/Agents/KPIs/ACSP/Ask), the dock collapse toggle |
| `overlay` | `.cc-glass--overlay` | `blur(28px)` + `card/0.9` tint — partially obscures whatever sits beneath while saturate/brightness keep enough colour bleeding through to still read as depth | Every summoned panel that stacks over another glass surface or floats over the dense graph: `SettingsPanel`, `StatusFlyout`, the Agents/KPI/ACSP flyouts, the Ask `CommandInput` |
| `inset` | `.cc-glass--inset` | drops the backdrop-filter entirely for a flat, faintly lifted card — re-blurring an already-blurred parent only muddies it | Glass cards nested inside another glass panel: `SolidPanel`, `OntologyPanel` inside `SettingsPanel` |

`overlay` overrides only background/backdrop-filter/border, so it composes with the
`accent` ring (the `SettingsPanel` gets both). A `@supports not (backdrop-filter)`
block raises every tier's tint toward opaque so occlusion still holds where the
filter is unsupported or defeated by a filtered/transformed ancestor — only the
frosted-depth cue is lost, never the legibility. Surfaces outside the `cc-glass`
system are left alone: `CommandPalette` already draws a full-screen `backdrop-blur`
scrim; on desktop `NodeDetailPanel` renders embedded inside the right-hand
`RightDrawer` using `.cc-glass`.

## The frozen registry — single source of truth

The previous panel's `unifiedSettingsConfig.ts` is gone, but every dot-path string
it carried survives verbatim. Backend routing in `client/src/api/settings/endpoints.ts`
prefix-matches on these strings, so renaming one silently breaks server sync —
the rebuild's hardest constraint was to restructure *presentation only*.

`registry/manifest.ts` is the icon-free data spine (pure data, no React/lucide
import, so the `ts-node` manifest emitter can import it without a bundler);
`registry/settingsRegistry.ts` attaches Lucide icons on top of it for the browser
build:

| Export | What it is |
|---|---|
| `GROUP_DATA` | The source groups in `registry/groups/`, where a field is declared |
| `REGISTRY` | The seven sections people see, in rail order (hotkeys `1`–`7`). `registry/placement.ts` says which section and subsection each field stands in |
| `ALL_FIELDS` / `ALL_PATHS` | Every field, and every frozen backend path, flattened |
| `testIdFor(field, groupId)` | Deterministic `data-testid`: `setting-{dot.path}` for path fields, `setting-{groupId}.{key}` for transient/action fields |
| `serverBucketFor(path)` | Mirrors `endpoints.ts`'s prefix routing, so the manifest can assert a field lands on its correct `PUT` bucket |
| `buildManifest()` | Flattens the registry into the committed `registry/settings-manifest.json`, which also holds the number of fields |

`registry/__tests__/registry.test.ts` is the zero-drift gate: every field is placed in exactly
one section, and against `registry/__tests__/legacy-paths.fixture.json` (captured from the old
`unifiedSettingsConfig.ts` before it was deleted) no path is added or dropped without being named
in the test: the dead, replaced and merged ones each stand in a list of their own.
`npm run gen:manifest` (`client/scripts/emit-settings-manifest.ts`) regenerates the
committed manifest from the registry, and `ia.json` for the headset; CI fails if it has drifted.

### Endpoint bucket routing

`serverBucketFor()` replicates (does not import) the same prefix rules
`endpoints.ts` uses to route a `PUT`:

| Path prefix | Bucket |
|---|---|
| `visualisation.graphs.*.physics.*` | `physics` |
| `visualisation.rendering.*`, the fields the server's `RenderingSettings` has (lights, shadows, background and the like) | `rendering` |
| `qualityGates.*` | `qualityGates` |
| `nodeFilter.*` | `nodeFilter` |
| `constraints.*` | `constraints` |
| `visualisation.rendering.maxEdgesCeiling`, `.softwareFallback` | `null`: budgets of this device, kept in this browser |
| any other `visualisation.*`, `rendering.agentColors.*` too | `visual` |
| everything else (or no `path` — a `localKey`/`action` field) | `null` — client/localStorage-only |

The manifest's `server`/`clientOnly` fields let the browser-automation coverage
pass assert a live network trace hits the field's correct bucket — catching a
path-prefix regression at the moment it happens, not weeks later.

## The seven sections

Each section answers one question. A field keeps its path wherever it stands; the generated
`registry/settings-manifest.json` lists every field with its section.

| Key | Section | What it answers | Subsections |
|---|---|---|---|
| `1` | Layers | What is in the scene | Populations, Memory cloud, Cluster hulls |
| `2` | Explore | Which part you are looking at | Camera, Filters, Grouping, Memory, Ontology |
| `3` | Encode | What colour, size and labels mean | Colour & size, Labels, Emphasis, Analytic overlays |
| `4` | Layout | Where things sit. One shared document: a change moves the graph for every viewer and the headset | Mode, Forces, Shape, Hierarchy, Semantic forces, Simulation |
| `5` | Look | How it renders | Nodes, Close-up nodes (gems), Edges, Lighting, Emphasis glow, Ambience, Animation, Motion smoothing, Headset |
| `6` | Agents & Governance | Who is acting and what was decided | Agent operations, Agent appearance, Agent colours, Governance |
| `7` | System | How the app is running | Performance, Connection, Account & sync, Services, Developer |

Two bespoke panels open from a launcher in their section: the **Ontology browser** in Explore ›
Ontology (`panel-ontology`), and the **Solid Pod** in System › Account & sync (`panel-solid`).

Of the agents' look, the panel offers a colour per kind of agent (`visualisation.rendering.agentColors.*`,
in the `visual` bucket; while none is set, a row shows the colour the kind is drawn in), and trails, action beams and nameplates (`visualisation.graphTypeVisuals.agent.*`).

## Component map

`client/src/features/control-center/` — see the directory itself for the full
file list; the load-bearing seams are:

| Path | Role |
|---|---|
| `ControlCenter.tsx` | Root overlay. Mounts the dock, the slide-out panel, and the right drawer/legend layout offsets; wires hotkeys and palette reveal. *(SpacePilot orbit handoff belongs to `SpacePilotSimpleIntegration` inside the canvas, and status/SpacePilot UI lives in `StatusSurface`.)* |
| `primitives/GlassDock.tsx`, `GlassPanel.tsx`, `MacroDial.tsx` | The three genuinely new primitives — a translucent dock shell, a translucent panel shell, and a radial dial control. Every other control composes existing design-system Radix primitives. |
| `macros/MacroBar.tsx`, `useMacro.ts`, `registry/macros.ts` | The L1 dock row: five dials, the physics switch, Reset layout, Fit, Legend, Explore, and the seven section launchers (it maps `REGISTRY`). When it does not fit, the dials fold into one menu. |
| `panels/SettingsPanel.tsx` | The L2 slide-out: a left rail of the seven sections and a body that renders a `GroupSection` or a bespoke panel, with a search over every section by label, key, description, path or subsection. |
| `status/StatusSurface.tsx` + `StatusFlyout.tsx` | Dock-anchored status badge (bottom-right of the badge cluster). A cheap collapsed chip (health dot + agent count + SpacePilot dot) expands into a glass flyout rebuilt in modern primitives, reading its data sources directly. Hooks: `useConnectionTelemetry.ts` (WS lifecycle + honest layout-motion), `useSpacePilot.ts` (SpaceDriver + WebHID/secure-context). |
| `echo/*` | Echo Pulse — a single-draw-call R3F ring that pulses from the affected node on a slider/dial *commit* (not per-tick), mounted once in `GraphCanvas.tsx`'s scene root. Feature-flagged and reduced-motion-gated. |
| `state/useControlCenterUI.ts` | Ephemeral UI state (open panel, active group, dock collapsed, echo-pulse flag, resizable panel width) — deliberately separate from the settings store so none of it can leak into the frozen path contract. |

### Macro dials (L1)

Five dials write to *existing* frozen paths through a transfer function over
`t ∈ [0..1]` and read them back for their at-rest position — no macro introduces
a new path:

| Dial | Drives | At `t=1` | Whom it changes |
|---|---|---|---|
| Spread | what the layout mode reads: repulsion and spacing, or repulsion ratio and centre gravity (`registry/spread.ts`) | Looser, more spread-out layout | The layout, for everyone |
| Motion | `registry/motion.ts` (`motionWrites`): moves `globalSpeed` when Adaptive Speed is on, or `damping` when Adaptive Speed is off | Faster, livelier simulation | The layout, for everyone |
| Glow | `visualisation.glow.intensity` (0→1.5), the gems' own glow and pulse, ambient light | Brighter scene; what glows is Look › Emphasis glow | The picture, saved on the server for every viewer |
| Labels | `visualisation.graphView.labels.budget` (0→120) | More of the most important nodes carry a label | The picture, saved on the server for every viewer |
| Atmosphere | `…sceneEffects.particleOpacity` and wisps (0→0.8), fog (0→0.12) | Denser particles, wisps, fog | The picture, saved on the server for every viewer |

## Interaction model

At rest, only the **GlassDock** (bottom-center: five dials, physics switch, reset,
Fit, Legend, Explore, seven section launchers, an "Ask" button opening `CommandInput`,
and a **More** menu linking **Codescape** and **Keyboard shortcuts**) and its
flanking corner chips (**Agents**, **Governance / ACSP**, **Headset Signer**,
**People and roles** on the left; **Room**, **KPIs**, and **StatusSurface** on
the right) are visible.

| Key | Action |
|---|---|
| `1`–`7` | Open the slide-out panel at that section |
| `/` | Open Explore and put the cursor in its search |
| `Ctrl/Cmd+.` | Toggle the dock between expanded and a single collapse pill |
| `Esc` | Close the corner panel that has the focus, else the slide-out panel, else the drawer. An open dropdown or dialog closes first (a capture-phase listener checks for it) |
| `Ctrl/Cmd+K` | **Not bound in the Control Center**: owned by the existing `CommandPalette`; `registry/paletteCommands.ts` registers one "reveal setting" command per field, searchable by label or dot-path |
| `?` | Open the shortcut sheet (`help/ShortcutSheet.tsx`) |

Digit, `/` and `?` hotkeys are suppressed while a text input, `<select>`, or
content-editable element is focused, so typing in the Ask box or a text field
never triggers them.

### Palette reveal flow

```mermaid
sequenceDiagram
  participant User
  participant Palette as CommandPalette (Ctrl+K)
  participant Bus as window (CustomEvent)
  participant CC as useRevealSetting (in ControlCenter)
  participant Store as settingsStore

  User->>Palette: types a label or dot-path
  Palette->>Bus: dispatch controlcenter:reveal {group, testid}
  Bus->>CC: handler receives the event
  CC->>CC: openGroup(group)
  CC->>Store: ensureLoaded(group.loadPaths)
  Store-->>CC: hydrated (fail-open on error)
  CC->>CC: scrollIntoView + 650ms highlight ring + focus()
```

### Resizable panel

The slide-out `SettingsPanel` defaults to 380px and is user-resizable between
320px and 900px via a drag handle (`primitives/useResizable.ts`); the width is
clamped and persisted to `localStorage` only (`controlCenter.panelWidth`), never
sent to the backend — a UI preference, not a settings path.

## Hydration model

`coreSlice.ensureLoaded()` existed before the rebuild but nothing called it, so
most of the 245 manifest fields outside `ESSENTIAL_PATHS` read `undefined` on a
cold `localStorage`. The rebuild wires it at every entry point instead of
fetching everything at boot:

- **`MacroBar` mounts** → `useEnsureMacroPathsLoaded()` hydrates the subtrees the
  five dials derive from (several sit outside `ESSENTIAL_PATHS`).
- **A group opens for the first time** → `GroupSection`'s `onFirstMount` calls
  `useEnsureGroupLoaded()` → `ensureLoaded(group.loadPaths)`. `ensureLoaded` is
  itself idempotent (filters already-loaded paths), so re-opening a group is a
  no-network no-op.
- **Palette reveal** → `useRevealSetting` hydrates the target group before
  scrolling/focusing.
- **`CommandInput` (the Ask box) gains focus for the first time** →
  `ensureLoaded(ALL_PATHS)`, so the settings-assistant LLM context has live
  values across all fields, one-time and intent-driven rather than at boot.

Every `ensureLoaded` call is wrapped fail-open: a hydration miss leaves a row on
its default value rather than throwing.

## CommandInput compatibility

`CommandInput.tsx` (the Ask box's underlying component, ported unchanged) reads
`Object.values(UNIFIED_SETTINGS_CONFIG)` for its LLM-context builder.
`registry/commandInputCompat.ts` reshapes `GROUP_DATA` into that exact legacy
shape as a drop-in replacement for the deleted `ControlPanel/unifiedSettingsConfig`,
so the Ask box's behaviour is unchanged — only its import path moved.

## Status surface

`StatusSurface` is the single, unified system-status surface — a dock-anchored
badge in the bottom-right of the badge cluster (symmetric with the Agents badge
bottom-left and below the KPIs badge), so status reads as part of the ONE
control interface rather than a detached top-right HUD. It replaces the old
free-floating `StatusCluster` pill **and** the standalone `SpaceMouseStatus`
banner, both now deleted.

At rest it is a slim glass chip — a health dot driven by the real WebSocket
lifecycle, the agent count, and a SpacePilot dot that appears once a device
connects. All three inputs are event-driven store/service reads (no polling), so
the collapsed chip is cheap. Clicking/focusing it mounts `StatusFlyout`, which
carries — rebuilt in the modern glass primitives, **not** by importing the old
widgets — four sections:

- **Connection telemetry** — WebSocket / metadata / MCP state, live inbound
  frame rate, the graph-type populations (agents are not graph nodes and are
  counted in their own section), ontology rigour (classes / axioms / inferred
  edges / active GPU forces), and the settings-sync telltale (all the data
  sources the deleted `SystemHealthIndicator` surfaced). A person whose settings
  the server does not take (signed out, viewer, editor) reads that instead.
- **Agents summary** — count / links / active / tokens from `useBotsData`, with a
  *Manage* link to the Agent Ops surface. There, *Stop this agent* ends the task of the selected
  agent and of no other, and *Start a new agent* starts another agent with the text: no agent
  already at work receives an instruction from the panel. The multi-agent lifecycle affordances
  ported out of the deleted `BotsStatusPanel` live here: **Initialize** (the only
  entry point to `MultiAgentInitializationPrompt`), offered while the server reports no agents.
  Starting or stopping an agent takes the Editor role. After a timeout or a failed server the panel says that it is
  not known whether the order was carried out, and an order is not sent twice by itself. The box
  for commands says the same of a request to the settings assistant. Orders outlive the panel: one
  that is opened again shows the start or stop that is still out. An agent that has left the task
  list may still be running, because the list does not outlive the service that keeps it. Limits:
  a reload forgets a start that is still out and allows a second one, two tabs can each start an
  agent, and one failed question about a new agent's state ends the watch on it and frees the form.
- **SpacePilot** — connection state, device name, the Connect button
  (`SpaceDriver.scan`), and the WebHID-unsupported / insecure-context guidance
  that used to live in the standalone `SpaceMouseStatus` banner (folded in here,
  so that banner is gone).
- **Physics settlement & layout motion** — `StatusFlyout` (`physicsState.ts`) polls
  `GET /api/graph/settlement` to show the server's authoritative **Physics**
  settlement status (`running`, `settled`, `standing still`, `engineMissing`,
  `engineFailed`) alongside the client-inferred **Layout** motion readout derived
  from real inbound position-frame throughput.

The heavy hooks (`useConstraintStats` polling, inferred-edges refresh, the
motion sampler) live in `StatusFlyout` and mount only on expand, so nothing
polls while collapsed. Everything is read directly from stores/services, so
`ControlCenter` no longer threads status or SpacePilot state as props.

**Deleted in this consolidation:** `status/StatusCluster.tsx` (+ its test),
`components/SpaceMouseStatus.tsx` (+ its MainLayout mount), and the three legacy
`ControlPanel/` widgets — `SystemHealthIndicator`, `BotsStatusPanel`,
`SpacePilotStatus`.

## Test hooks and dev handles

- **`data-testid` convention**: path fields → `setting-{dot.path}` (dots kept);
  transient/action fields → `setting-{groupId}.{key}`; groups → `group-{id}`;
  panels → `panel-{id}`; macros → `macro-{id}`; status → `status-surface`
  (collapsed chip) / `status-flyout` (expanded body).
- **`registry/settings-manifest.json`** (committed, `pnpm gen:manifest`-generated,
  CI freshness-checked): the machine-readable map of every field's testid,
  control type, group, and server bucket, consumed by the browser-automation
  coverage pass.
- **DEV-only globals**: `window.__settingsStore` (the Zustand settings store) and
  `window.__controlCenterUI` (the shell's UI store), set only under
  `import.meta.env.DEV`, for CDP-driven test automation.

## The desktop graph-interaction trio

The glass overlay above configures the scene; a second, distinct control surface
lives on the canvas itself, letting the user *navigate and grow* the graph by direct
manipulation. Three co-operating affordances make up the trio, all riding the
node/expand/relations REST routes documented in
[reference/rest-api.md](../reference/rest-api.md) rather than re-implementing wire
shapes:

- **Click-to-focus / fit.** Clicking a node (or a search hit, or a transcript line)
  dispatches the established `visionclaw:search` CustomEvent; `useGraphSelection`
  consumes it to set the pulsing wave-scale highlight and ease the camera along
  `flyToTargetRef`. The coordinate-free bridge is `cameraFocus.ts`
  (`focusNodeById` masks the wire id and dispatches; `resolveNodeWorldPosition`
  is the shared SAB position lookup GraphManager also uses for beam targets), so
  HTML panels outside the R3F canvas can fly the camera without importing any
  Three.js internals.
- **Node panel.** `NodeDetailPanel.tsx` shows a node's definition, type, source
  and last change, its page quality, and its connections grouped by relation and
  direction, each marked asserted, inferred, derived or not recorded (said once when
  no link has an origin). What agents did to the node since the page was opened is
  listed too. Distance, paths and pins fold into one line above the connections, and
  open by themselves when a path or a distance is shown. The panel is built
  from the loaded graph and contacts no other site; "Open full page" is a click.
  Choosing a neighbour re-fires the focus event, so the panel doubles as a navigator.
  `visionclaw:node-selected` (a node was chosen, or chosen again) opens the drawer's Node tab;
  `visionclaw:node-updated` (new data for the same node) only refreshes it.
- **Results table.** `ResultsTable.tsx` in the Explore tab lists the nodes that pass
  the filters, whatever node is selected. Arrow keys move the row, Enter opens it,
  and "Export CSV" saves the rows.
- **Pins.** `pins/pinStore.ts` sends `nodePin` and `nodeUnpin` from the panel and the
  node menu, and changes state only on the server's acknowledgement. After a lost
  connection the page no longer claims its earlier pins are held.
- **Additive predicate expansion.** `NodeContextMenu.tsx` follows the Graph2VR
  "predicate-count-first" model: it first `GET`s `/api/graph/node/{id}/relations`
  to ask *what relations this node has and how many of each*, then a chosen
  item `POST`s `/api/graph/node/{id}/expand` for just the neighbours along that one
  predicate/direction and **additively merges** the returned nodes/edges into the
  live graph — no reload, no re-layout thrash. The typed client wrapper is
  `client/src/api/graphExpandApi.ts`. The same routes back the XR client's radial
  expansion ([XR Architecture §4](xr-architecture.md)), so desktop and headset grow
  the graph through one contract.

*(Note: the interactive visual triple-pattern **query builder** calling `POST /api/graph/query/pattern` and the **Fold ladder** calling `GET /api/graph/fold` are XR-only surfaces today — see [Building Graph Queries](../how-to/features/natural-language-queries.md) and [XR Architecture](xr-architecture.md).)*

## The XR HUD control centre

The headset has its own world-anchored control centre (`xr-client/scripts/hud.gd` + `hud_ia.gd`, [ADR-2270](../adr/ADR-2270-the-headset-shows-six-places-mapped-to-the-shared-sections.md)), driven from the same desktop-generated `ia.json` manifest ([ADR-2189](../adr/ADR-2189-desktop-and-xr-menus-share-one-seven-section-information-architecture.md)) with zero per-frame GDScript. It organises controls into **six top-level places** (`Show · Find · Agents · Room · Layout · Settings`), each with a two-level rail (`<= 532 px` tall per page, buttons firing on press per [ADR-2033](../adr/ADR-2033-hud-buttons-fire-on-press.md)) and persistent top/bottom bars (**Back**, **Fit view**, **Mute**, **Legend**):

| XR Place | Sub-pages | Desktop equivalent | Role |
|---|---|---|---|
| **Show** | `In view` · `Boxes` · `Colours` · `Labels & size` · `Legend` | Layers, Encode, Look | Populations, spatial volumes/splat merge, colour schemes, cluster hulls, quality filter, cycles, label budget |
| **Find** | `By name` · `Memory` · `Query` | Explore | Name search, Memory cloud explorer, XR visual triple-pattern query builder (`POST /api/graph/query/pattern`) |
| **Agents** | `Now` · `Options` | Agents & Governance | Embodied agent roster, blocked-agent badges, NIP-46 remote-signed governance decisions, server Agent Demo |
| **Room** | *(single page)* | System (Room) | NIP-98 signed room status and desk/headset colleagues list |
| **Layout** | `Arrange` · `Shape` · `Forces` | Layout | All 8 layout modes, Spread/Motion, **Rest when settled**, Fold L0–L3, Spheres/Planes/Radial rings, 8 semantic force groups (with shared-scope banner) |
| **Settings** | `Comfort` · `Voice & beat` · `Server` · `Help` · `About` | System, Look | Comfort tunnel & reduced motion, Hold-to-Talk voice & beat sync, TLS TOFU cert pinning, live control cheat-sheet |

Full XR detail — spatial volumes, portals, dual-node grabs, bare hands, and the Rust `RenderStore` offload — lives in [XR Architecture](xr-architecture.md) and [Immersive XR Controls](../how-to/features/immersive-controls.md).

## See also

- [VisionClaw Visualisation System](../visualisation/README.md) — unified desktop & XR feature hub.
- [XR Architecture](xr-architecture.md) — the immersive client, its Six Places HUD, and embodied agent choreography.
- [Client Architecture](client-architecture.md) — the overview-first renderer, columnar Explore layer, and V5 binary position pipeline.
- [Physics & GPU Engine](physics-gpu-engine.md) — what the Layout section's fields actually drive on the GPU.
- [Agent Control Surface](agent-control-surface.md) — the ACSP governance-panel protocol, a separate concern from the client-side agent status/spawner surface described here.
- [ADR-2189: Seven-section shared IA](../adr/ADR-2189-desktop-and-xr-menus-share-one-seven-section-information-architecture.md) and [ADR-2270: Six XR places](../adr/ADR-2270-the-headset-shows-six-places-mapped-to-the-shared-sections.md)
  — the desktop trio and the XR HUD control centre (including the Swarm tab).
- [ADR-141: Constrained-layout engine programme](../archive/adr/ADR-141-constrained-layout-engine-programme.md)
  — the layout modes the HUD Graph tab and the Layout section both drive.
- [ADR-046: Enterprise UI Architecture](../archive/adr/ADR-046-enterprise-ui-architecture.md)
  — a historical, superseded-by-removal (ADR-103) enterprise sidebar proposal;
  unrelated to this rebuild but referenced here because it describes the same
  `IntegratedControlPanel` this page replaces, as it stood in 2026-04.
