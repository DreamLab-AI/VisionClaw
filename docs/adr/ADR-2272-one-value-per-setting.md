---
id: ADR-2272
title: A setting is one stored value, applied as stored, with its range stated once
date: 2026-12-25
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
owner: jjohare
review_trigger: a new scale, cap or fallback between a stored setting and its effect, or a second place that states a range
repo: visionclaw
evidence_class:
acceptance_boundary:
---

# ADR-2272 — A setting is one stored value, applied as stored, with its range stated once

## Context
ADR-2140 took the scale factors out of the physics forces. The owner asks for the same everywhere
(2026-12-25): no scale or factor in code; the stored setting, its range and default, and every panel
that shows it are adjusted instead. An inventory found the ranges of the physics settings stated in
up to five places that disagreed (server check, a second server schema, desktop panel, headset,
desktop store), defaults typed twice, and visual settings multiplied on their way to the screen.

## Decision
This amends ADR-2140 and extends its first decision to all settings.

1. **Range, step and default are stated once.** For physics that is `physics_fields::PHYSICS_FIELDS`
   (and `semantic_config::FIELDS`). The server's check walks the table; the JSON emitted from it is
   what the desktop panel, the desktop's defaults and the headset read. No other place types them in.
2. **The table holds two ranges: the one normally moved in and the one the server takes.** The slider
   spans the first, so that its useful part is not a hair's breadth at the foot; the number beside it can
   be typed over and reaches the second, as does a number asked for in the chat. The server is never made
   narrower than what an existing document may hold, and has no bound where it never had one. A number
   already stored outside its range does not block the write of another setting, not even from a client
   that sends the whole document back. One the simulation cannot run at all (a rest length of 0) is
   another matter: the force actor takes all of its parameters or none, so it ran on its built-in defaults
   whatever else was stored. At the start the store is made to say that: every setting the force actor
   reads becomes its default, and the others (physics on or off, auto-pause, the detector, the ontology
   constraints, the position stream) stay. Mending the one number alone would let the rest begin to act and
   change the picture. The row as it was is kept under `physics.archive.adr-2272`, and the old numbers are
   in the log. No row is replaced unarchived: neither by the start (a moved layout mode or constraint
   strength and a row that cannot be read included) nor by the first write or layout reset after it, which
   is refused and changes nothing. Two limits. A process that was already running
   when such a number got in went on with the last set it had taken; that set is stored nowhere, and any
   restart ended it, so the defaults are what the store can say. And the damping the orchestrator lends the
   layout while it settles was refused with the rest and is now taken: the way to rest differs, the
   settings do not.
   The dock's two physics dials are in the table too (`SPREAD`, `MOTION`): what each moves, and by
   what or between which numbers, for the desktop and the headset alike.
3. **A log track places the thumb only.** The scaling ratio, whose useful values span four decades, is
   spread by ratio. The number shown is the number stored.
4. **No scale between a stored value and what is drawn.** Where code multiplied or bent the number, the
   stored number takes that up. Its unit changes, so it gets a **new key**; the table is
   `visual_conversions::VISUAL_CONVERSIONS`, emitted for the browser as `visualConversions.json`.

   | Old key | New key | Now means | Default |
   |---|---|---|---|
   | `labels.maxLabelWidth` | `labels.maxWidthEm` (x 2.5) | ems | 12.5 |
   | `edges.opacity` (stays, tubes only) | `graphView.overviewEdges.opacity` (0 to 0.15 became 0 to 0.6, 0.15 to 0.3 became 0.6 to 1) | opacity of the overview lines | 0.6 |
   | `clusterHulls.opacity` (stays, fill only) | `clusterHulls.outlineOpacity` (x 10, at most 0.85) | opacity of the outline | 0.8 |
   | `embeddingCloud.cloudScale` | `embeddingCloud.radiusInGraphs` (x 2) | cloud radius in graph radii | 10 |
   | `embeddingCloud.pointSize` | `embeddingCloud.pointSizeInCloud` (/ 5) | the cloud's own units; world size = stored x placement scale, at least 0.5 | 1.5 |
   | `embeddingCloud.rotationSpeed` | `embeddingCloud.rotationRate` (x 60) | rad/s, on a screen of any rate | 0.03 |
   | `glow.edgeGlowStrength` | `glow.edgeEmission` (min(g/3, 1) x 0.15 g) | emission of a tube at rest; no control | 0.0045 |
   | `animations.waveSpeed` | `animations.waveRate` (x 3) | rad/s | 3 |
   | `nodes.nodeSize` (stays, ontology and agents outside the largest set) x `knowledgeGraph.globalScaleMultiplier` | `knowledgeGraph.nodeSize` | world size of the smallest knowledge node | 1.0 |
   | the same product | `nodes.largestSetSize` | world size of the smallest ontology or agent node while they are the largest set | 1.0 |
   | `glow.intensity` (stays, bloom) x inner glow x `knowledgeGraph.glowStrength` | `knowledgeGraph.gemGlow` | emission of a gem at rest | 0.375 |
   | `glow.intensity` x agents' breathing x `animations.pulseStrength` (all stay) | `knowledgeGraph.gemPulse` | what the pulse adds at its height | 0.1 |

5. **The old key is read once and never written.** The server fills a missing new key from the old one
   when it serves the visual document and keeps it with the next write; the browser does the same for its
   own copy and for an imported file. A write of an old key is left out by the server. A key that lives on
   for something else (`edges.opacity`) no longer moves the new one.
6. **A cap on a stored value is its validated range, not a second one in the kernel's caller**: the clamp
   and the 0.0001 threshold on `clusterStrength` are gone (0 is off).
7. **A control that moves nothing is taken off the panels; its stored value stays.** `physics.iterations`
   (no solver reads it), `gemMaterial.emissiveIntensity` (no gem that is drawn reads it; Gem Glow does it) and
   `semantic.maturityLayout.verticalSpacing` (the kernel spaces stages by `stageSeparation`). With them went
   the desktop store's `updatePhysics` and `GPUPhysicsParams`, a second way to write physics with ranges of
   its own that nothing called; last present in `eb2da94bd`, `client/src/store/settings/physicsSlice.ts`.
   Glow Threshold stays and says that it is read only while the whole scene glows.
8. **0 still means the layout mode's default (ADR-2140); the panels show the number that acts.** The
   table's `zeroIs` is emitted from `resolve_mode_defaults` itself.
9. **The hierarchy's shapes stand together under Layout › Hierarchy, named for what one sees**: *Spheres*
   around the middle (`dagBiasK`, `dagLevelDistance`), flat *Floors* (`layerBiasK`, `layerSpacing`) and flat
   *Levels* whose nodes push each other apart (`semantic.dag`). The words come from the table, so the desktop
   and the headset say the same (the headset has no Floors; its *Rings* are another thing, the radial
   constraint). Each distance names the switch that makes it act and is shown idle while that is off; the
   layout mode's own pull counts as on. The three use the same ranks. Spheres and Floors pull against each other; Levels, where on, decide the
   height alone (ADR-2256). With two on, the panel says so and offers a button for each that keeps it alone. Nothing is switched unasked. None is
   removed here. **`layerBiasK` should survive `semantic.dag`**: both draw a node to rank x spacing on the
   y axis, but `layerBiasK` is what the hierarchical layout modes set, and it needs no level computation of
   its own. What only `semantic.dag` has is the repulsion between nodes of one level, and since 26 December 2026
   that it decides the height alone (ADR-2256); both would have to
   move first.
10. **The headset's Spread moves what the desktop's Spread dial moves**: with LinLog on, the scaling ratio
   and the centre pull; `repelK`, which it moved before, is not read then.
11. **Left as they are**: the route glow in the memory explorer sets eight strengths, each with an offset
   of its own, and has no single value to take them up; the pulse depth of the edge tubes is the shape of
   the animation; the 0.5 floor of a memory point keeps it visible.
12. **The factors of the repulsion by domain, which stood in the force kernels, are stored settings too**, with the values the code had, under
   Layout › Forces › Advanced. They reach the kernels in a device global of their own, since `SimParams` is
   frozen at 212 bytes. None is a new multiplier: each stood in the code and is now seen.

   | Setting | Was in the code | Filled with | Slider |
   |---|---|---|---|
   | `repulsionSameDomain` | x 0.1 for two nodes of one domain | 0.1 | 0 to 2 |
   | `repulsionCrossDomain` | x 3 for two different domains | 3 | 0 to 30 |
   | `repulsionOneWithoutDomain` | charges 1.2 x 0.6 | 0.72 | 0 to 10 |
   | `repulsionBothWithoutDomain` | charges 1.2 x 1.2 | 1.44 | 0 to 15 |

   The server takes any number from 0 up. Still in the code: the spring of isolated nodes (0.01,
   `execution.rs`), and thresholds and world bounds in `data/dev_config.toml`.

## Consequences
**An export from before** is converted when it is imported and gives the same picture. **An old browser
tab** still finds its keys and draws its last picture; what it writes to a retired key is not kept.
**An old headset** never read these settings (its cloud constants are compiled in), so it draws what it
drew. The Glow dial also writes the gems' two values, so it does what it did. Asked in the chat for an
edge opacity of 50 %, both sliders go to their middle; before, that number went through the tubes' slider
and drew the lines at 60 %.

**The largest set, when it is ontology or agents** (1000 nodes or more), is drawn as before: its gems and
dots were always sized by their links and by the product above. Its edges and labels were not; they
followed the other formula, so an edge ended inside a gem or short of it and a label sat at another height.
One value cannot give both, so they now follow the gem. For a class of d links and no file size an edge ends
0.6 + 0.08 x sqrt(d) world units further out, at the distance it keeps from a knowledge gem.

The panel has one row for it, "Node size: ontology and agents". It shows the stored number that acts on the
graph in view (`nodes.largestSetSize` while ontology or agents are the largest set, else `nodes.nodeSize`),
and any client write of one of them moves the other in the same proportion, so both populations grow
together, on this graph and on the next.

Which set is the largest is now read from the whole graph delivered, not from what a client-side filter
leaves, so filtering no longer changes a size. A step remains at one place: when a graph delivers a
different largest set (another graph, growth past 1000 classes, or knowledge nodes overtaking them),
the classes change between the two formulas. Without links or file size that is 0.4 against 1.0, as it
always was for the gems. Removing it would move one of the two pictures at rest.

**Spread** (the desktop's dial and the headset's buttons) moves the stored numbers by a ratio and never
puts them on a curve, by one table (`physics_fields::SPREAD`): a tenth of a turn, or one press, multiplies
the repulsion that acts by 1.58 (LinLog) or 1.26, the rest length by 1.20 and the centre gravity by 0.87,
and the opposite press writes the very numbers the last one began with (from another device, or after a
restart, to the sixth figure). When one of them would pass its end, a press is
refused for all, and a drag stops for all. Before, the dial wrote its curve's centre gravity, so a stored
0.13 was lost by one press, and the headset's minus was not the inverse of its plus. With LinLog off the
dial's place is now even by ratio (a stored repulsion of 120 stands at 48 %, before at 22 %), and the
headset's presses move the centre gravity too. In a layout mode that brings its own spheres the headset's
Spheres button writes nothing, since its strength is below the mode's. A number
stored beyond an end of the dial only comes back; what the dial has brought in it may take out again, as far as
it was, for as long as nobody else has written it.

**Reset All Settings** writes the default of every physics setting that a panel shows, and leaves the
others as stored.

An export or an old tab may still carry the values of item 7; they are stored and move nothing, as before.

A new physics number needs one row; tests fail when a panel's copy, the reference page or the client's
defaults depart from it. Widened sliders reach values that were only possible through the API.

**The factors in the kernels.** An older server ignores the new keys, runs its built-in numbers, and drops
the keys with its next write of the physics; a newer one then fills them again. An older browser or headset
sends the settings it knows, which are merged into the stored ones, and shows no control for the rest.

## Verification
`cargo test -p visionclaw-domain physics_fields`, `cargo test --lib settings_routes`, the registry's
Vitest suite (`physicsSettings.test.ts`) and `test_physics_fields.gd`. For the conversions
`cargo test -p visionclaw-domain visual_conversions` and `oneValuePerSetting.test.ts`, which hold the old
formulas against the new values at both ends, the default and between.
