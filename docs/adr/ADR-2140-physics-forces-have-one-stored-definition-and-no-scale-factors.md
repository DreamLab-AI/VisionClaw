---
id: ADR-2140
title: Physics forces have one stored definition, applied as stored — no scale factors, caps or shadow state
date: 2026-10-13
decision_status: accepted
implementation_status: partial
activation_status: staged
evidence_class: source+test
acceptance_boundary: local runs only, not deployed to any running server or headset. The GPU receipt (adr_2140_layout_mode_gpu_tests) drives merge_physics_patch, not the HTTP handler, because apply_physics_patch needs a live AppState; no test builds an AppState, so the quality-gate handler's decision is tested as a pure function (layout_mode_to_forward) and reset_layout's as reset_document_for, not through the HTTP handlers. The boot path is tested at the repository load (load_all_settings against a store holding only the physics row, and one with frozen leaves) which is what the settings actor calls at startup; OptimizedSettingsActor and AppState::new are not booted. The client round trip is pinned by unit tests, not a browser against a live backend; the removed sssp/params routes are shown absent by a routing test, not by a deployed 404.
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/handlers/layout_handler.rs, src/actors/gpu/force_compute_actor.rs, src/actors/gpu/physics_restore.rs, crates/visionclaw-domain/src/types/layout.rs, src/utils/unified_gpu_compute/execution.rs, src/adapters/sqlite_settings_repository.rs, src/handlers/api_handler/analytics/sssp_handlers.rs, src/settings/api/settings_routes.rs, crates/visionclaw-domain/src/types/physics_config.rs, src/models/simulation_params.rs, crates/visionclaw-domain/src/models/simulation_params.rs, docs/reference/physics-parameters.md]
owner: jjohare
review_trigger: any new force, any new place that holds a physics value, any multiplier or clamp between the settings store and the GPU
repo: visionclaw
---

# ADR-2140 — Physics forces have one stored definition, applied as stored

## Context
- The semantic-force kernels were never launched: their FFI entry points were no-op C stubs, the parameters lived in a separate actor with its own all-enabled defaults, and CPU twins mutated `GraphData` behind a `gpu_available()` check. `gpu_available()` reported the cargo feature, not the link.
- Values could be changed without reaching the GPU: the settings gate compared a hand-kept field list (ten GPU fields were dropped while the PUT answered 200), the route and the actor validated differently, the shallow physics merge replaced a nested patch's whole group, and an "advanced weights" path multiplied stored values in place on every call.
- Measured (9.5k nodes, live field median |f| 36, p95 50): at their old defaults the DAG force had median 91 / p95 351 and collision median 56, enough to flatten the layout.

## Decision
1. **Every physics parameter has one stored definition**: the central physics settings document (`physics.*`; the semantic forces are `physics.semantic`). Everything else derives from it. No actor, endpoint or client holds a second copy, and no value is built from `Default` downstream.
2. **A value is applied exactly as stored.** There is no scale factor, multiplier, clamp or cap between the store and the GPU. What bounds a force is its validated range in the schema.
3. **One write path**: client control → settings store (deep-merged, validated once by the same validator the actor uses, finiteness checked explicitly) → `SimulationParams` → GPU. The idempotency gate compares everything the GPU would receive differently, including the semantic group.
4. **Each force has its own `enabled` flag in the store.** There is no master multiplier. A failure to set a force up (metadata, PTX, upload) is an error in the log and leaves that force off for the graph; there is no CPU fallback.
5. **The group's controls are described once**: the Rust field table emits `semantic-forces-fields.json`; the web registry, the client defaults and the XR HUD load it; tests pin each copy to the Rust definition and every slider range to the validator's accepted range.
6. **Defaults are calibrated by measurement** and recorded where they are defined. Forces that work by pulling nodes onto planes (`dag`, `maturityLayout`) ship off.

## Consequences
- Removed: `SemanticForcesActor` and its supervision, `Configure{DAG,TypeClustering,Collision}`, the stub FFI bridge and semantic stubs, the CPU twins, the quality-gate copies of the DAG/type-cluster parameters, `UpdateAdvancedParams` and its baseline*weight mechanism.
- A control cannot silently do nothing: the web client nests semantic paths into the PUT, and the server deep-merges, so one slider changes one field.
- Every force costs GPU time (each O(n²) kernel ≈ 1–1.7 ms at 9.5k nodes); disabling a force in the store removes it from the step.

## Layout lock
The host writes the device config as flat 32-bit word images. `semantic_forces.cu` carries `static_assert`s for every size and offset the image assumes (140 bytes; per-group offsets; the 4108-byte relationship table), so a layout the compiler does not give fails the build. The group's types reject unknown keys (`deny_unknown_fields`): a misspelt or snake_case key is a 400, never a quiet no-op.

## Not yet done (recorded, not hidden)
- ~~The layout MODE and its bias priming (`fill_mode_defaults`) still live in the compute actor; the store holds a different vocabulary (`qualityGates.layoutMode`).~~ Closed 2026-10-31 (item 1; see the second Close-out).
- ~~`POST /sssp/toggle` patches the persisted parameters but does not write the toggle back to the store.~~ Closed 2026-10-31 (see Close-out).
- ~~`GET /analytics/sssp/params` (`sssp_handlers.rs`) still hard-codes `useSsspDistances:false, ssspAlpha:0.5`, and `POST /analytics/sssp/params` is a no-op answering `success:true`. Both contradict `/sssp/status` and the store (default `true` / `1.5`). They predate this change and the client calls none of the `/sssp/*` endpoints; the fix is to read the store in the GET and route the POST through `apply_physics_patch`, or delete both.~~ Closed 2026-10-31: both deleted (see the third Close-out).

## Verification
- `the_stored_settings_document_is_what_the_device_holds` (GPU): JSON as stored → actor parameters → device constant memory, read back through the device's own struct view.
- `every_slider_range_is_exactly_the_validators_range`, `the_committed_json_copies_are_current`, `a_nested_patch_changes_only_the_field_it_names`, `semantic_parameters_are_validated_up_front_by_the_one_central_validator`.
- `semantic_force_magnitudes_against_the_live_force_field` (ignored measurement) produced the calibration table.

## Amendment — 2026-10-19

First verification, at `b4a175412`. The structural decisions hold in code; the "no clamp, cap or multiplier" rule is narrower than its wording, and the governing reference was still describing the removed actor. Governing doc updated in the same change: `docs/reference/physics-parameters.md` (the "Semantic forces" section is rewritten from the stored definition).

**Holds (opened and checked):**
- Decision 1 and 3: one stored group, `PhysicsSettings.semantic` (`crates/visionclaw-domain/src/types/semantic_config.rs`, header `:1-23`); the PUT deep-merges and validates once (`src/settings/api/settings_routes.rs:1280` merge, tests `a_nested_patch_changes_only_the_field_it_names` `:1788` and `semantic_parameters_are_validated_up_front_by_the_one_central_validator` `:1845`).
- Decision 4: every force has its own `enabled` flag (`semantic_config.rs:45`, `:72`, `:96`, `:123`, `:148`, `:172`, `:197`, `:225`) and `refresh_semantic` (`force_compute_actor.rs:4045`) logs an error and leaves semantics off, with no fallback.
- Decision 5: `docs/reference/semantic-forces-fields.json` exists and tests pin it (`the_committed_json_copies_are_current`, `every_slider_range_is_exactly_the_validators_range`, `semantic_config.rs`).
- Decision 6: `dag` (`:55`) and `maturityLayout` (`:206`) default to `enabled: false`.
- Removals: `SemanticForcesActor`, `Configure{DAG,TypeClustering,Collision}`, `UpdateAdvancedParams` and the stub FFI bridge have no remaining reference in `src/`, `crates/` or `client/src` (a commented-out legacy test in `tests/stress_majorization_integration.rs` still names `UpdateAdvancedParams`; it is dead and should be deleted); `src/actors/gpu/mod.rs` no longer registers the actor.
- Layout lock: `static_assert`s at `semantic_forces.cu:139-162` (140-byte `SemanticConfig`, 4108-byte `DynamicRelationshipBuffer`); `#[serde(deny_unknown_fields)]` on every force type and the group (`semantic_config.rs:31`, `:62`, ..., `:242`); GPU read-back test `the_stored_settings_document_is_what_the_device_holds` (`src/utils/unified_gpu_compute/semantic.rs`).
- "Not yet done" is still accurate: `fill_mode_defaults` is still in the compute actor (`force_compute_actor.rs:4261`, called `:2432`, `:2606`), and `toggle_sssp` still patches live parameters via `UpdateSimulationParams` without writing the store (`src/handlers/api_handler/analytics/sssp_handlers.rs:55-90`).

**Drifted: the scope of decision 2.** "There is no scale factor, multiplier, clamp or cap between the store and the GPU" is true of the *semantic group* and of every stored force parameter. It is not true of the compute path as a whole, and was not when written. Three code-held constants remain, none of them a stored parameter:
1. Defensive divergence backstops after read-back: position clamp `MAX_COORD = 100_000`, velocity `MAX_VELOCITY_MAGNITUDE = 1_000`, kinetic-energy trip `MAX_KINETIC_ENERGY = 1e9` (`force_compute_actor.rs:39-50`, clamp at `:2206-2212`). They only act on runaway frames.
2. Per-node derived inertia and repulsion: class mass `min(0.5 + 2w, 5.0)` from normalised degree weight (`force_compute_actor.rs:1231`) and the per-domain repulsion charge 1.2 / 0.6 (`src/actors/gpu/domain_charge.rs:25-27`), both computed on upload.
3. The display Z compression clamp (`display_projection.rs:78`).
The rule therefore reads: *stored force parameters are applied as stored; derived per-node weights and divergence backstops are code constants, documented where they are defined* (`physics-parameters.md`, "Degree-weighted gravity" and "Semantic forces"). These are not a violation of the single-definition rule, but they are a second place a repulsion value lives (`domain_charge.rs`); moving it into `physics.*` is the follow-up if the charge ever needs tuning.

## Close-out 2026-10-31

`implementation_status` stays **partial**: two of three recorded gaps are closed, the layout-mode move is not.

**Gap 3 — dead legacy test: already closed at HEAD.** `tests/stress_majorization_integration.rs` no longer exists; `ec65631d6` ("clear the residues the verification found") deleted it (686 lines). `grep -rn UpdateAdvancedParams` over `*.rs`/`*.ts` returns nothing.

**Gap 2 — `POST /sssp/toggle` writes the store: closed.**
- `PhysicsSettings.sssp_enabled` (`ssspEnabled`, alias `sssp_enabled`, serde default ~~**true**~~ **false** since ADR-2191, 2026-11-10) holds the toggle. Both conversions read it: `From<&PhysicsSettings> for SimulationParams` (`use_sssp_distances`) and `for SimParams` (`ENABLE_SSSP_SPRING_ADJUST` set only when on). They used to hard-code on.
- The body of `PUT /api/settings/physics` is now `apply_physics_patch` (deep merge, both central validators, store, GPU actors, SQLite, broadcast); the PUT and `toggle_sssp` both call it. `sssp_patched` and `live_params` (a SQLite-only second read path) are deleted. `GET /sssp/status` reads the stored value.
- Behaviour changes: alpha is bounded by the central validator (0..=5) instead of the route's own 0..=1; the toggle persists whether or not a GPU actor exists; the response echoes the stored alpha.
- Review follow-ups, same change: `apply_physics_patch` now returns 500 "GPU update failed: …" when the GPU actor answers `Err` (as the pre-refactor toggle did); this also makes `PUT /api/settings/physics` stricter than before (it used to log and answer 200). `/analytics/sssp/toggle` is wrapped in `RateLimit::per_minute(60)`, like `/api/settings/*`, because one toggle is now a full physics write. `GET /analytics/feature-flags` reports `sssp_integration` read-only from the stored `physics.ssspEnabled`; the `FEATURE_FLAGS` write in `toggle_sssp` and the fallback in `/sssp/status` are gone, and a body that sets `sssp_integration` is ignored. `PhysicsSettingsDTO.sssp_enabled` defaults to ~~true~~ the document default, off since ADR-2191.
- Known limitation (closed by Gap 1): in DAG modes the device can run SSSP on while the store, and so `/sssp/status`, says off (see Gap 1, quality-gate propagation).
- Compat: ~~a document without `ssspEnabled` loads as enabled (test `a_document_stored_before_sssp_enabled_existed_loads_enabled`)~~. Amended by ADR-2191: a document without `ssspEnabled` loads the default, off; a stored value is honoured (test `sssp_spring_adjust_is_off_by_default_and_a_stored_value_is_honoured`).
- Tests: `sssp_patch_tests` (6, in `sssp_handlers.rs`) cover patch shape, only-SSSP-fields-change, omitted alpha, stored toggle reaching both GPU conversions, out-of-range alpha refused.

**Gap 1 — layout mode into `physics.*`: not done.** Read at this head, it is a design, not a move:
- `fill_mode_defaults` primes `dagBiasK`/`dagLevelDistance`/`layerBiasK`/`layerSpacing` from code constants (`RADIAL_DEFAULT_*`, `HIERARCHICAL_DEFAULT_*`) when the stored value is `<= 0`. Under decisions 1 and 2 each is a stored per-mode value, which needs a ruling on what the stored `0` ("off") means per mode.
- Three vocabularies must be mapped: `qualityGates.layoutMode` (`force-directed`, `dag-topdown`, `dag-radial`, `dag-leftright`, `type-clustering`, `spectral`, `clustered`, hand-listed in `settings_routes.rs`), the `LayoutMode` enum (6 variants, `visionclaw-domain/src/types/layout.rs`) and `POST /api/layout/mode`; `dag-leftright` and `type-clustering` have no enum variant.
- The quality-gate propagation (`settings_routes.rs:1224-1226`) overrides the *device* value in DAG modes (including a `max(0.5)` floor on `ssspAlpha` and `max(0.1)` on centre gravity); it does not write the store. With `ssspEnabled=false` stored, a DAG layout runs SSSP on while `/sssp/status` reports off, until the next physics write drops the overlay. `settings_handler/physics.rs:102` is unreachable (only called with `None`; routes unmounted) and is dead code to delete.
- The CPU one-shot modes (Spectral/Temporal) are placed by the layout handler, not the GPU; the stored field must say what they do.
- The client writes `qualityGates.layoutMode` (`GraphManager.tsx`) and calls `layoutApi.setMode`.
Needed: the per-mode stored-value ruling, a `physics.layoutMode: LayoutMode` field with an explicit migration from the quality-gate strings, `POST /api/layout/mode` through `apply_physics_patch`, the actor's preserve-override and `fill_mode_defaults` removed, the two override blocks removed, and the client control re-pointed, with a GPU receipt.

**Commands (worktree `adr-sprint/w3`, `CARGO_TARGET_DIR=/home/devuser/workspace/project/target`):**
- `cargo test --lib` (full) → 1695 passed, 0 failed, 9 ignored; `cargo test --lib adr_20` → 43 passed.
- `cargo test --lib sssp` → 7 passed, 0 failed. The idempotency gate compares the whole GPU image, so a stored toggle is not swallowed (`a_stored_toggle_changes_the_gpu_image_the_actor_gate_compares`, in `sssp_handlers.rs`).
- `cargo test -p visionclaw-domain` → 301 passed, 0 failed, 1 ignored (lib; plus 5 passed in `vault_fixtures`).
- `cargo test --lib -- settings_routes simulation_params settings_handler physics` → 110 passed, 0 failed.
- `cargo clippy --lib -p visionclaw-server`: no warning in the touched code after the fix (baseline warnings elsewhere are unchanged).
- `cargo run --bin generate_types` → completes; no tracked client file changed. Generated types are gitignored (`client/src/types/generated/settings.ts`, which does carry `ssspEnabled: boolean`) and regenerate at build; the hand-written client types (`client/src/api/settings/types.ts`) and the control-centre manifest do not carry `ssspEnabled`. The client neither sends nor reads it, and the deep merge preserves the stored value on client physics PUTs. No client test consumes the generated physics keys.

Re-stamped to `b06d44613` (2026-10-31) after the review follow-ups. Re-run: `git diff --stat 5a2723831 b06d44613 -- docs/reference/physics-parameters.md src/handlers/api_handler/analytics/sssp_handlers.rs src/settings/api/settings_routes.rs` → `physics-parameters.md | 5 +++--`, `sssp_handlers.rs | 17 ++++++++++-------`, and the `apply_physics_patch` GPU-`Err` hunk in `settings_routes.rs`. Claims re-checked: the toggle still writes through `apply_physics_patch`; `/sssp/status` and `/analytics/feature-flags` both read the store. Verified binaries: `cargo test --lib sssp` → 9 passed; `cargo test --lib adr_20` → 46 passed; `cargo test --lib -- settings_routes simulation_params settings_handler physics feature_flags` → 113 passed; `cargo test -p visionclaw-domain` → 301 passed, 1 ignored.

## Close-out 2026-10-31 — item 1, the layout mode moves into `physics.*`

`implementation_status` stays **partial**, for one reason that is not item 1: `GET/POST /analytics/sssp/params` (third "Not yet done" bullet) still answer from hard-coded values. Item 1 is closed. When that endpoint pair is routed through the store or deleted, this record can close with `evidence_class` and an `acceptance_boundary` that reads "local runs, not deployed". `activation_status` is unchanged (`staged`).

**Owner rulings, 2026-10-31 (binding, implemented as stated):**
1. *A stored 0 means "use the mode default".* `dagBiasK`, `dagLevelDistance`, `layerBiasK` and `layerSpacing` keep that meaning. The resolution left the compute actor and now happens in `SimulationParams::resolve_mode_defaults`, called by `From<&PhysicsSettings> for SimulationParams`, the one place stored physics becomes device parameters (`SimParams::from(&PhysicsSettings)` goes through it too). The store keeps the 0; existing documents behave as before.
2. *`dag-leftright` and `type-clustering` are `LayoutMode` variants of their own* (`DagLeftRight` = GPU 6, `TypeClustering` = 7, appended; the first six are not renumbered). Nothing is dropped or remapped, no kernel was added. Each does what its string did: `dag-leftright` ran the `hierarchical` layer spring plus the DAG defaults (there is no orientation code, and `DagLeftRight` does not invent one); `type-clustering` ran the force-directed baseline with `clusterStrength` raised to 0.01.

**What changed, with the behaviour each preserved:**
- *Field and migration.* `PhysicsSettings.layout_mode` (`layoutMode`, alias `layout_mode`, default `forceDirected`; `physics_config.rs`). All seven strings map to distinct modes (`LayoutMode::from_quality_gate_str`, `layout.rs`); `temporal` has no string. Write is strict: `merge_physics_patch` refuses an unknown or non-string mode with a 400 before the merge, and stores the serde name for either vocabulary. Load is lenient: the field deserialiser logs and defaults, so one bad value does not drop the document. A stored document without the field takes the mode from the stored `quality_gates.layoutMode` at boot (`migrate_layout_mode`, `physics_restore.rs`, used by `app_state.rs` and `load_saved_physics`) and is written back once; an unknown string is a logged default.
- *Endpoint.* `POST /api/layout/mode` applies `{"layoutMode": …}` through `apply_physics_patch` (`layout_handler.rs`). It now needs an authenticated user (an anonymous viewer gets a 401 on mode changes and loses the spectral and temporal one-shot placement; the desktop client signs NIP-98 when logged in, the XR client already signs) and carries `RateLimit::per_minute(60)`, like `/sssp/toggle`. A request for the already-stored mode writes nothing (the client repeats the call on every page load), so a repeat does not rewrite the store, broadcast or resume physics. `GET /layout/modes` and `/layout/status` read the stored mode, and `dagLeftRight` and `typeClustering` are advertised. A legacy `PUT /api/settings/quality-gates` that names a mode is forwarded through the same path, and `GET` reports the quality-gate string from the stored mode.
- *Removed from the actor:* the `SetLayoutMode` message and handler (it also cleared the opposing bias term on a switch), the preserve-override in `UpdateSimulationParams`, `fill_mode_defaults` and its three tests, and the duplicate defaults in `SetRadialLayout` (now the domain constants; it still primes the shells on the device only, as an action, whichever mode is stored).
- *Removed override blocks:* the quality-gate propagation overlay (`settings_routes.rs`, formerly `:1224-1226` and its `type-clustering` arm) and `propagate_physics_to_gpu_with_layout` (`settings_handler/physics.rs`, formerly `:102`, dead).
- *Two seams found in review, both corrected after the second review (R13).* `reset_layout` sent `PhysicsSettings::default()` and so reset the device mode, which the actor's preserve-override used to prevent; it now keeps the mode of the stored document (`reset_document_for`, tested with a stored non-default mode). The stored `physics` row is now the single source of truth, as decision 1 requires, in two places. (a) At startup the settings actor loads through `load_all_settings`, which overlays the `physics` row (with `migrate_layout_mode`) onto the snapshot's physics wholesale (`seed_physics_from_blob`, `sqlite_settings_repository.rs`); the row is read by key, so a legacy `physics.*` leaf cannot leak into it, and a frozen `visualisation.graphs.knowledge.physics.*` leaf can never win. That makes the row the merge base of `apply_physics_patch` at startup (see the follow-ups below for the two cases where they can diverge). (b) `stored_physics()` (`settings_routes.rs`) reads the same row first, so the no-op skip in `POST /layout/mode`, `GET /layout/modes`, `GET /layout/status`, `/sssp/status`, the quality-gate echo and `reset_layout` all read the document the device was given at boot. The first version of this seam (`fill_layout_mode`, which filled only the mode and only when a leaf object existed) was a no-op against the live store, which holds the `physics` row and no leaves: after a restart the snapshot held defaults and the first partial write merged onto them. It is deleted. The other `UpdateSimulationParams` senders that build from `Default` (`ActixPhysicsAdapter`, `actix_physics_adapter.rs:322/:454`) are reachable (`POST /api/physics/start` and `/parameters` are mounted through `PhysicsService`, `main.rs:855`, `:1172`) but cannot reach the device: `initialize` starts a private `PhysicsOrchestratorActor::new(SimulationParams::default(), None, …)` whose `gpu_compute_addr` is `None`, and nothing sends that actor `StoreGPUComputeAddress`, so its forward (`physics_orchestrator_actor.rs:1380`) never fires. The no-op skip's safety depends on that.
- *The quality-gate echo.* `qualityGates.layoutMode` on the wire is a read-only echo, and a client that GETs the gates, flips one toggle and PUTs the object back sends it along. The handler forwards a `layoutMode` to the physics write only when it differs from what the stored document would echo (`layout_mode_to_forward`); the echo itself writes nothing, so a gate toggle can no longer reset `temporal` (which has no quality-gate string, so its echo is the persisted string) or any other mode, and no longer costs a physics write and broadcast. The client's `updateQualityGates` also drops the echoed field from its merged body.
- *Unmounted write path.* `settings_handler` (`api_handler/mod.rs:122` is commented out) still carries a physics write path, `propagate_physics_to_gpu` (`settings_handler/physics.rs`, called from `physics.rs` and `enhanced.rs`), that builds device parameters without reading the stored mode. It is unmounted and so unreachable. It would reset the layout mode if it were ever remounted. It is not deleted in this change.

> Note 2026-11-21: the `settings_handler` module, including `propagate_physics_to_gpu`, has since been deleted (SETTINGS-HANDLER-DEAD): nothing mounted or called it. The unmounted write path described above no longer exists. Two other statements in this record are dated by the same deletion: the `PhysicsSettingsDTO` serde default (`settings_handler/types.rs`) named under "Default change, deliberate" is gone, leaving the `PhysicsSettings` serde default and the store read as the readers of `SSSP_SPRING_ADJUST_DEFAULT`; and the `settings_handler` term in the recorded `cargo test --lib -- ... settings_handler ...` filters now matches no test, so those counts are historical.
- *Spectral and Temporal* are CPU one-shot placements by the layout handler. The stored field says "place once"; no GPU term reads the mode (the kernel only carries the field in `SimParams`), so the store and the device cannot disagree. (The stored `temporal` mode used to be clobbered by a quality-gate PUT; the echo rule above closes that.)

**Booleans and floors, exactly (floors: owner-confirmed 2026-11-01).** The ruling's "0 = default" does not cover a boolean, so booleans are never touched by a mode: `ssspEnabled` is applied as stored in every mode (a document without it loads ~~`true`~~ `false` since ADR-2191), and no mode forces a toggle. The three numeric floors the overlay applied are now stored-0 defaults. This extends ruling 1, which names only the four bias fields, to three more fields; **the owner confirmed all three on 2026-11-01**, as the same rule as ruling 1. Removing the `max()` between store and device is required by decision 2 either way. The `typeClustering` cluster strength is nearly forced by ruling 2 (otherwise that mode equals `forceDirected` bar a discriminant no kernel reads); the centre-gravity and SSSP-alpha floors only act on a stored 0 and are inert for default documents. The cost: in the DAG modes a user cannot switch centring or SSSP strength fully off with 0 (0.0001 or `ssspEnabled=false` do), and in `typeClustering` cluster strength cannot be 0. The extension is: in `hierarchical`, `radial` and `dagLeftRight`, `centerGravityK <= 0` → 0.1 and `ssspAlpha <= 0` → 0.5; in `typeClustering`, `clusterStrength <= 0` → 0.01. A positive stored value is applied as stored. `/sssp/status` reports `enabled` and `alpha` from the same conversion, so it reports what the device holds.

**Behaviour changes to accept (the rest is unchanged):**
1. A stored `ssspEnabled=false` is obeyed in DAG modes (the overlay used to force SSSP on).
2. A stored positive `centerGravityK` below 0.1, `ssspAlpha` below 0.5 or `clusterStrength` below 0.01 is obeyed in its mode; the overlay used to raise it. Default documents are unaffected (0.2, 1.5, and 0 → 0.01).
3. No opposing term is cleared on a switch: an explicit positive `layerBiasK` stays in `radial`. Default documents have 0 there.
4. The overlay used to apply only after a quality-gate PUT and was dropped by the next physics write; the mode and its defaults now hold on every write and at boot. A document that stored `qualityGates.layoutMode` but no `physics.layoutMode` boots into that mode instead of `forceDirected`.
5. The direct enum names `hierarchical` and `radial` now carry the DAG defaults (before, only the `dag-*` strings did); the client only ever sent the strings.

**Client.** The control (`motion.ts`), `GraphManager.tsx`, `GraphCanvas.tsx`, `CommandInput.tsx` and the settings helpers read and write `visualisation.graphs.knowledge.physics.layoutMode`; the control's options are the server's names (`forceDirected`, `hierarchical`, `radial`, `dagLeftRight`, `typeClustering`, `spectral`, `clustered`). `layoutApi.ts` posts the name verbatim; the quality-gate-to-engine remap (which folded `dag-leftright` into `hierarchical` and `type-clustering` into `forceDirected`) is deleted with its test. `qualityGates.layoutMode` stays on the wire as a deprecated read-only echo. `cargo run --bin generate_types` ran; the generated files are gitignored (`client/src/types/generated/settings.ts` carries `layoutMode`).

**Tests (worktree `adr-sprint/2140-layout`, `CARGO_TARGET_DIR=/home/devuser/workspace/project/target`; every count read from a copied binary whose `--list` showed the new tests):**
- Fail first: with the new tests added and none of the field, constants or resolver present, `cargo test -p visionclaw-domain --lib` did not compile (`E0560 no field named layout_mode`, `E0425` for the seven default constants). They pass at `412849582` (code), `1a95ead2b` (tests tidied for clippy, no behaviour change) and `93302275e` (docs).
- At `db3ab82fa`: `cargo test --lib` (full) → 1727 passed, 0 failed, 9 ignored (main: 1702 − 3 deleted `mode_default_tests` + 28 new, among them 3 GPU). `cargo test -p visionclaw-domain` → 317 passed (main: 301), 1 ignored.
- *GPU receipt* (`adr_2140_layout_mode_gpu_tests`, `execution.rs`, run with `--nocapture`, no `SKIPPED` line): a patch is merged with `merge_physics_patch`, validated with `validate_for_gpu`, pushed through `execute_physics_step_with_bypass`, and `c_params` is read back from device memory. For all seven strings the device holds its own discriminant, `ssspEnabled=false` leaves the SSSP bit clear, and `/sssp/status`'s value equals the device bit; stored zeros read back as 1.0/60 (radial), 1.0/60 (layer), 0.1, 0.5, 0.01; a stored 0.05/0.3 reaches the device unchanged; switching back to `forceDirected` leaves nothing of the previous mode. The receipt drives `merge_physics_patch`, not the HTTP handler, because `apply_physics_patch` needs a live `AppState`.
- Client: `vitest run` → 1460 tests across 139 files pass after the registry test was updated and the round trip pinned (`physicsPatch.test.ts`: the registry path is a flat physics patch and the server document reaches the same path on read) (the frozen fixture is untouched; the old path joins `RETIRED_PATHS`, the new one is asserted independently); `tsc --noEmit` exits 0.

Re-stamped to `db3ab82fa` (2026-10-31; feature at `58b05852d`). Re-run: `git diff --stat 75b72416b db3ab82fa -- src/handlers/layout_handler.rs src/actors/gpu/force_compute_actor.rs src/settings/api/settings_routes.rs src/adapters/sqlite_settings_repository.rs crates/visionclaw-domain/src/models/simulation_params.rs crates/visionclaw-domain/src/types/layout.rs docs/reference/physics-parameters.md`. `cargo build` (shared target) finished clean; `cargo clippy --lib --tests -p visionclaw-domain -p visionclaw-server` exits 0 with no warning in the touched code.

## Close-out 2026-10-31 — `/analytics/sssp/params` deleted; record complete

**Callers, first.** `git grep -i 'sssp/params\|sssp_params\|SsspParams'` over `client/`, `xr-client/`, `scripts/`, `tests/`, `test/`, `sdk/`, `codescape/` and `src/` finds none outside the handler, its route line and two reference docs. The `GET` handler was never routed at all (only `POST /sssp/params` was), and the `POST` ignored its body and echoed it back with `success:true`. So option (b): delete.

**Second-path check.** `git grep` for `use_sssp_distances`, `sssp_alpha`, `useSsspDistances` and `ssspAlpha` under `src/` (tests excluded) finds the store, its validator and conversions (`settings_routes.rs`, `simulation_params.rs`, `settings_handler/conversions.rs`), the actor's reads of the already-converted parameters (`force_compute_actor.rs`, `physics_orchestrator_actor.rs`) and `/sssp/status`/`/sssp/toggle`; none sets the fields from a source other than the store. `xr-client`, `sdk`, `scripts`, `tests` and `codescape` contain no `sssp` REST call (the `.gd` files included).

**Removed.** `update_sssp_params` and `get_sssp_params` (`sssp_handlers.rs`), the route and the re-exports (`analytics/mod.rs`). No second read or write path remains: the stored document is read by `GET /analytics/sssp/status` (the device conversion) and written by `POST /analytics/sssp/toggle` (`apply_physics_patch`, rate-limited). `physics-parameters.md` and `rest-api.md` updated.

**Test, fail first.** `sssp_params_removed_tests::the_sssp_params_path_is_not_routed` (`analytics/mod.rs`) sends an authenticated-looking `POST` and a `GET` to `/analytics/sssp/params` and wants 404. On the code before the delete it failed (`left: 401, right: 404`: a route answered, where no route answers 404); after, it passes. `the_probe_reaches_a_route_that_exists` runs the same probe at `/analytics/sssp/compute` and wants anything but 404, so a 404 above means "no route" rather than "broken probe". The `GET` half passed before the delete (never routed) and is kept only to pin that.

**Verified (local, binary copied out of the shared target and `--list` checked, 1738 listed).** `cargo test --lib` → 1729 passed, 0 failed, 9 ignored (W12's 1727 + 2). `cargo test -p visionclaw-domain` → 317 passed, 1 ignored. No client file changed. `implementation_status` is **complete** because no "Not yet done" bullet is left; `activation_status` stays `staged` (nothing here is deployed).

Re-stamped to `347f03407` (2026-10-31). Re-run: `git diff --stat 1b8335c4c 347f03407 -- src/handlers/api_handler/analytics docs/reference/physics-parameters.md docs/reference/rest-api.md` → `mod.rs | 66`, `sssp_handlers.rs | 48 +---`, `physics-parameters.md | 5`, `rest-api.md | 2`.

## Close-out 2026-11-01 — second review (R13) blockers fixed

R13 found two blockers and one untested fix; all three are fixed and each test failed first. `implementation_status` stays **complete**: F1–F3 are fixed and tested.

- **F2, the store is the single source of truth.** `load_all_settings` overlays the `physics` row (with `migrate_layout_mode`) onto the settings actor's snapshot (`seed_physics_from_blob`); `stored_physics()` reads the same row; `fill_layout_mode` is deleted. Tests: `layout_mode_snapshot_tests::the_actor_load_of_a_blob_only_store_sees_the_blob` and `a_frozen_leaf_never_wins_over_the_row` (repository, the real load path, an in-memory store holding only the row), and `stored_document_is_the_merge_base_tests::a_blob_only_store_is_seen_whole_and_survives_a_partial_patch` (stored `radial` and `repelK` 321 are seen by the load and by `load_saved_physics`, and `{"layoutMode":"radial"}` and `{"ssspEnabled":false}` both keep `repelK` at 321). Fail first, on `55361686d` plus the new tests (equivalent to `347f03407` for `src crates client` but for an unrelated sssp route move in `analytics/mod.rs`): `left: (ForceDirected, 120.0) right: (Radial, 321.0)`.
- **F1, a quality-gate PUT no longer rewrites the mode.** `layout_mode_to_forward` forwards `layoutMode` only when it differs from the stored echo; the client drops the echo (`endpoints.ts`). Tests: `quality_gate_echo_tests` (stored `temporal`, echoed `force-directed`: nothing is forwarded; every mode's echo writes nothing; a different named mode still changes it) and `qualityGatesEcho.test.ts`. Fail first: with the decision naively forwarding whatever the body names (the behaviour at `347f03407`), the temporal test failed (`left: Some("force-directed") right: None`); the client test failed on the unfixed `endpoints.ts`. The server tests exercise the decision function, not the HTTP handler, which needs an `AppState` (see `acceptance_boundary`).
- **F3, `reset_layout`.** The selection is `reset_document_for(stored)`; `the_reset_takes_its_mode_from_the_stored_document` stores `temporal` and `repelK` 321. Mutation (replacing the body with `PhysicsSettings::default()`, in a `git archive` copy with its own target): the test failed (`left: ForceDirected right: Temporal`); a mutation of the handler's call site would not be caught, because the handler is not run.
- **Text.** The two-seams paragraph, the `layout_handler.rs` comment and the acceptance boundary are corrected (F4, F5); the three floors are recorded as owner-confirmed on 2026-11-01; the discriminant note is in `layout.rs` (F6); the anonymous 401 and the how-to example are updated (F7); the unmounted `settings_handler` write path is recorded (F8).

**Commands (worktree `adr-sprint/2140-layout`, shared target, test binary copied out and `--list` checked, 1743 listed):** `cargo test --lib` → 1734 passed, 0 failed, 9 ignored; `cargo test -p visionclaw-domain` → 317 passed, 1 ignored; `adr_2140_layout_mode_gpu_tests --nocapture` → 3 passed, no `SKIPPED` line; client `vitest run` → 140 files pass, `tsc --noEmit` exits 0.

Re-stamped to `a71b2608d` (2026-11-01). Re-run: `git diff --stat 347f03407 a71b2608d -- src/handlers/layout_handler.rs src/settings/api/settings_routes.rs src/adapters/sqlite_settings_repository.rs crates/visionclaw-domain/src/types/layout.rs` → `layout.rs | 5 +`, `sqlite_settings_repository.rs | 197`, `layout_handler.rs | 6 +-`, `settings_routes.rs | 197`.

## Follow-ups from the third review (R14, 2026-11-01)

Not reachable on the live store (one full `physics` row, written whole by `AppState::new` and `apply_physics_patch`), and no worse than `main` in either case; recorded so `complete` stays honest.

- **N1, Medium.** `load_all_settings` deserialises the leaf tree (`sqlite_settings_repository.rs:697`, `?`) before `seed_physics_from_blob` (`:708`). A malformed `physics` row or a partial older-schema leaf set fails that step, so the seed never runs and the actor keeps `AppFullSettings::new()` defaults, which is `main`'s behaviour. The seed's doc comment ("the load never fails because of it") is therefore false on that path. Fix: seed a defaults instance in the `Err` branch (or strip `physics` from `root` before the tree deserialise), with a `load_all_settings`-level test for a malformed row and for a readable row plus a partial leaf set.
- **N2, Low.** `apply_physics_patch` updates the actor first and persists the row last, warning on failure. Readers now read the row while the merge base is the actor, so a failed persist leaves the device and actor on new values and the readers and the next boot on old ones. Pre-existing and unrun: whole-snapshot read-modify-write handlers (`update_rendering_settings`, `constraints_handler.rs:73`) can race a physics patch. Fix: merge onto `stored_physics()`, persist before the actor update, and return 500 on a failed persist.
- **N5, Info.** With `temporal` stored, a deliberate quality-gate PUT of the echoed mode is indistinguishable from the echo and is dropped. No live caller sets `qualityGates.layoutMode` deliberately.

## Amended by ADR-2169 (2026-11-01)

Item 2 ("applied exactly as stored") does not apply while a node is held or for the 2 s settle window after a release: ADR-2169 floors `global_speed` at 2.0 for that span (owner-accepted 2026-11-01). `damping` is never overridden; the owner dropped the settle-window damping cap on 2026-11-01. `get_layout_status` now reports the GPU actor's iterations, settled flag and kinetic energy. While a node is held the spring term also runs with `spring_k` and `max_force` multiplied by `HOLD_SPRING_GAIN` (20) and the Verlet integrator, and through the settle window Verlet alone; the springs end at release so a dropped node is placed (ADR-2169 items 8 and 9, owner 2026-11-01). The held gain is not only a raised cap: `max_force` is also the coefficient of the hard overlap push and the boundary force, so while a node is held those are multiplied by the gain too, and in Hooke mode so are the stored springs. Constraints are untouched by a hold: they act at their stored strength through holds, the settle window and warm-up (ADR-2173). The stored document is untouched. Re-verified at `e2afd65d6` for the paths ADR-2169 and ADR-2173 changed (`force_compute_actor.rs`, `layout_handler.rs`, `execution.rs`).

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

## Re-stamp — 2026-11-01 (`e2afd65d6`)

Re-verified after the phys/integrate branch: the governed-path changes since `f1fa1862c` are the branch's hold-spring and constraint-index work plus the change-only constraint upload. This record's claims are unchanged apart from the wording in "Amended by ADR-2169": the held gain also scales the overlap push, the boundary force and, in Hooke mode, the stored springs, and constraints are not part of the hold. Re-run: `git diff --stat f1fa1862c e2afd65d6 -- src/actors/gpu/force_compute_actor.rs src/utils/unified_gpu_compute/execution.rs`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `e2afd65d6`:
- **`bounds_size` default 400 → 1600** (`b11d8cba1`, `crates/visionclaw-domain/src/types/physics_config.rs:112-114` and `:548`). The reason is measured on main, as Decision 6 requires: a 10k-node graph had its p5/p95 pinned at ±400 and read as an edge slab, and at 1600 the layout settled into a round cloud. The commit records the measurement, and ADR-2181 carries the note. The value is still applied as stored, with no scale factor. **Drift, reported, not fixed here:** the calibration comment beside the default (`physics_config.rs:546-547`) still says the graph sits "well inside the ~400u soft-cube bounds". The commit also raised the client default and the registry slider by hand (`client/src/api/settings/defaults.ts`, `registry/groups/motion.ts`, `settings-manifest.json`). Those are copies of the default, not stored values, so Decision 1 is not breached, but nothing outside the Rust test pins them to the Rust value.
- `src/actors/gpu/force_compute_actor.rs` (`7c58d3e6e`, `ab05ee9d6`, `405edcfe1`): `GetCurrentPositions` skips unmapped GPU slots (`slot_node_id`, `:3226`), and the refusing `RunCommunityDetection` stub is deleted. No parameter path changes.
- `src/settings/api/settings_routes.rs`, `src/adapters/sqlite_settings_repository.rs` (`0cf6e0848`, `30b1e8de2`, `f93b560dd`, `bd170e81a`): rendering settings persist in their own `rendering` row (`RENDERING_ROW`); the node filter gains `serverRemove`, `minConnections` and `minMaturity` (validated); `maxNodeCount` leaves the quality-gate log. The physics write path is unchanged: `apply_physics_patch` is still `settings_routes.rs:617`.
- `src/handlers/api_handler/analytics/sssp_handlers.rs` (`61115d43e`, `84ccd9aaa`): access gating and one shared error reply. `src/handlers/layout_handler.rs`: the layout is placed over the caller's view.

**Decision unaffected.** Re-run: `git diff e2afd65d6..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-07 (`adf382ea4`)

**Governed change:** `crates/visionclaw-domain/src/types/physics_config.rs` (`adf382ea4`): a comment-only change in `PhysicsSettings::default`. The note said the graph sits "well inside the ~400u soft-cube bounds", but the default has been `bounds_size: 1600.0` since `b11d8cba1`. It now says the ~45u centroid measurement was taken under the earlier 400u bounds and that the cube is 1600u (`:547-550`). No value or parameter path changed. **Decision unaffected.** Re-run: `git diff 7bd25427e..adf382ea4 -- crates/visionclaw-domain/src/types/physics_config.rs`. Checked by reading that diff; server `cargo test -p visionclaw-server --lib` 1972 passed, 0 failed, 15 ignored at `adf382ea4`.

## Amended by ADR-2191 (2026-11-10, code at `212465a0d`, stamped at `5589cfec2`)

**Default change, deliberate.** `ssspEnabled` now defaults to **off**: `SSSP_SPRING_ADJUST_DEFAULT = false` in `crates/visionclaw-domain/src/types/physics_config.rs` is the one definition, read by the `PhysicsSettings` serde default, the `PhysicsSettingsDTO` serde default (`settings_handler/types.rs`) and the `stored_sssp_enabled` fallback (`sssp_handlers.rs`), which used to hard-code `true`. Reason: SSSP reads the springs' stiffness (`edge_weights`) as path length, so stiffer relations get longer rest lengths; the adjustment stays off until stage S3 separates the two buffers. Decision 2 is unaffected: a stored value is still applied as stored, so a row holding `ssspEnabled: true` keeps the adjustment on, and no mode forces the toggle. In LinLog mode the term is inert (LinLog attraction has no rest length).

**Re-verification of the other governed change.** `src/utils/unified_gpu_compute/execution.rs` changed only in how `d_sssp` is chosen (now `sssp_distances_for_force_pass`: current, available and at least `num_nodes` long; ADR-2191 decision 3). The flag word, `to_sim_params` and the store-to-device path this record governs are untouched. Re-run at `212465a0d`, RTX 6000 Ada: `cargo test -p visionclaw-domain` all pass (including the renamed default test); `cargo test --lib` all pass, including `sssp_patch_tests`, `settings_handler` and `adr_2029`; the whole run is `scripts/gpu-physics-gate.sh`.

`docs/reference/physics-parameters.md` (governed) changed in `5589cfec2` to match: `ssspEnabled` default **off**, and documents without the key load the default. No code changed between `212465a0d` and `5589cfec2`.

Re-stamped 2026-11-10 at `6b4caafdc`: the only change to the governed docs since the previous stamp is renumbering ADR-2190 to ADR-2191 (number collision with agentbox); checked with `git diff` of the governed paths, no content change, no test re-run.

## Exception to decision 2: one migration of `ssspEnabled` (2026-11-10, ADR-2191 decision 10)

The operator decided that stored settings are migrated, with the old row archived first. For this key only: `SqliteSettingsRepository::open` runs migration `0003_sssp_spring_adjust_off` once (marker in `schema_migrations`). It archives every stored `physics` row whose `ssspEnabled` (or `sssp_enabled`) is true to `settings_archive`, then sets that key to false and logs a warning. Decision 2 otherwise stands: after the migration, stored values are applied as stored, and a user who turns `ssspEnabled` back on keeps it. No other stored key is migrated. Verified by `sssp_default_migration_tests` (2 passed) and `cargo test --lib sqlite_settings_repository` (11 passed), `settings_handler` (3), `sssp_patch` (6) and `adr_2029` (15) on the binary built from these commits; `cargo test -p visionclaw-domain sssp` (5).

## Amended by ADR-2192 (2026-11-10, `7a6adcc83`)

- **A sixth parallel definition removed.** The reasoner-derived constraint strength had four definitions, none stored as a physics value: the constraint actor's compiled-in `DEFAULT_GLOBAL_STRENGTH` 0.6 (the one in force), `qualityGates.ontologyStrength` 0.5, the dead `SemanticPhysicsConfig.constraint_strength` 1.0, and the Ontology panel's local 0.6. They are now one stored physics pair, `ontologyConstraintsEnabled` (true) and `ontologyConstraintStrength` (0.6, `physics_bounds::ONTOLOGY_CONSTRAINT_STRENGTH` 0..=1). The actor's constant is that stored default. The quality-gate pair is retired (read and dropped).
- **Sink.** Like the clustering and stream settings, the pair is not a `SimParams` field. `apply_physics_patch` sends `SetOntologyConstraintPolicy` to the constraint actor, only when the pair changed, because each application re-uploads the set and restarts its ramp-in. The layout reset and `restore_saved_physics` (boot and every supervisor restart) send it too.
- **Residual clamp, listed.** `scale_constraint_buffer` still clamps to the stored bound, and maps a non-finite value to 0. The route already refuses out-of-range values; the clamp guards only a boot row that was never validated. It is in the S-15 class: harmless while the bound matches.
- **Re-verification of the governed paths.** `physics_config.rs` adds the two fields with serde defaults. A stored row without them loads (domain test, and the captured live row in `physics_restore::policy_key_compat_tests`). `force_compute_actor.rs` clears the device on an emptied cache. `settings_routes.rs` validates the strength and sends the policy. `physics_restore.rs` adds the compat test. Decisions 1 to 6 are unaffected.

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

Further ADR-2192 changes:
- The policy is now sent on every physics write, before `SimParams`, because the constraint actor answers an unchanged policy without re-uploading. A write naming a policy key reports a failed application.
- `physics_restore.rs` migrates the retired `qualityGates.ontologyStrength` into `ontologyConstraintStrength`, when it was in force, archiving the quality-gate row first. This is the second stored-settings migration, alongside ADR-2191 decision 10.
- The merge with main keeps both `physics_config.rs` changes: ADR-2191's `ssspEnabled` default and ADR-2192's two keys.
- Decisions 1 to 6 are unaffected.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 01196ca74..b188b0397` over the governed paths and the ADR-2204 commits). The structural decisions hold (one stored document, one write path, per-force `enabled`), but three statements need correcting. **(1) Defaults.** `scalingRatio` is now **0.1** (was 10.0) and `globalSpeed` **1.0** (was 0.4 in `PhysicsSettings`, 0.16 in `SimulationParams`) in `physics_config.rs`, `simulation_params.rs` and `data/settings.yaml` (`c4c2f47e1`; at 10 the repulsion swamped LinLog attraction and the layout was a random walk, now pinned by `layout_balance_gpu_tests`). The scaling-ratio slider floor is 0.01. `docs/reference/physics-parameters.md` listed 10.0 and 0.4 and is corrected in this change (governing doc). **(2) Scope of decision 2.** Besides the three code-held constants the 2026-10-19 amendment lists, edge weights now pass through a host-side weighting stage before upload (`physics_pairs`, `weighting.rs`): in the default `weightingMode: legacy`, `hierarchyAffinity: 0` and `repulsionMode: uniform` it leaves the values unchanged (PROTOCOL-registry 0.1.24; the S2 golden pins the legacy weights), but `evidence` mode, a non-zero `hierarchyAffinity` and `strength` repulsion are stored, opt-in settings (`physics.weightingMode`, `hubDamping`, `weightMin`, `weightMax`, `hierarchyAffinity`, `repulsionMode`; validated in `settings_routes.rs`) that change what the device receives from a stored weight. They are a stored definition, not a hidden multiplier, but "applied exactly as stored" is then true of the stored settings, not of each edge weight; ADR-2204 (proposed, amends this record) is where that is decided. **(3)** `repulsionMode` and `hierarchyAffinity` are host-side only and not `SimParams` fields. A hidden second owner of repulsion remains `domain_charge.rs`, unchanged. Not run: GPU tests. Whether ADR-2204 should supersede decision 2 is the owner's call.

Stamp moved 2026-11-20 to `2212136f2` (the commit that carries the `docs/reference/physics-parameters.md` correction above; code verified against `b188b0397`). A record cannot name the commit that stamps it, so the stamp follows the doc edit as in `c45b758ef`.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `2212136f2..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `settings_routes.rs`: its two broadcasts are declared for everyone, as before.

The stored force definitions are untouched. The decision holds.

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `src/adapters/sqlite_settings_repository.rs` gains `remove_file_sha1s` (sync markers). No physics setting is touched. **The decision holds.**

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/adapters/sqlite_settings_repository.rs`: a sync record can be removed when its page leaves the corpus; the physics rows are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`e2d81189c`)

`sqlite_settings_repository.rs`: the owner key of a per-user settings row is lower-cased before use, so one user has one set of rows. No physics value, default or query changes. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/adapters/sqlite_settings_repository.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-22 (`24013ddff`)

The pod, socket and command changes of `fix/socket-followups-2026-12-22` are merged with the published main. Governed changes:

- `src/adapters/sqlite_settings_repository.rs`: the table that keeps replaced rows is defined in one constant, which `fold-respelt-keys` uses too. The migrations do what they did.

**Not checked clause by clause** (corrected 2026-12-26). At this commit the server library's tests gave 2273 passed and 35 failed, the tests that need a GPU and fail by the same name before this work.

## Re-verification — 2026-12-23 (`f6ab36f32`)

`src/models/simulation_params.rs`: one comment now names `StressMajorizationActor` where it named the deleted `SemanticProcessorActor`. No field, conversion or assertion changed. **The decision holds.** Checked by reading the change; no test was run for this stamp.

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `24013ddff`:

- `src/settings/api/settings_routes.rs`: saving the node filter also hands `includeLinkedPages` to the client coordinator. It is not a physics value; the physics write path, its validator and the stored definition are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Amendment — 2026-12-23: `enabled` and `temperature` now act as stored (re-verified at `79ce9dde5`)

Two stored values did not do what this record says of every value. Both do now:

- **`physics.enabled`.** Off freezes the layout: no step runs for any caller, at boot included, and only a held node moves. A physics reset keeps the stored value and hands the settings actor the whole stored document (`settings_routes.rs`).
- **`temperature`.** Its decay was counted from the engine's start, so after some minutes the setting did nothing. It now counts from the last change of temperature, cooling rate or graph, or the last reheat (`g_anneal_start`).

An identical write no longer keeps the engine awake. The new repulsion path computes the same stored force, chosen by grid shape and node count, not by a setting. `docs/reference/physics-parameters.md` describes both values. No scale factor, clamp or second copy was added.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (node holds while physics is off)

`force_compute_actor.rs` changes in one comment only. No behaviour changes, and no value between the store and the GPU is touched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

No force, setting or range changes. Community cohesion now fails with an error when its kernel is missing instead of skipping the step in silence, which is what item 4 asks for.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

While a node is held, the force pass shares out its neighbours' spring stiffness differently (ADR-2169 item 11, `HOLD_FOLLOW_SHARE`). Like item 9's gain, this is a hold-only overlay outside the stored settings; with nothing held, every stored value is applied as stored. Item 11 is proposed and awaits the owner.

**The decision holds** outside a hold; inside one, ADR-2169 is the exception. Checked by reading the diff. On an RTX A6000 the 44 force-kernel tests and the hold and pin tests passed.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (initial layout while physics is off)

The amendment above says that `physics.enabled` off means no step runs, at boot included. ADR-2241 (proposed) narrows that: a graph that was never laid out first gets one initial layout, then freezes. The stored value is not changed, and no scale factor, clamp or floor was added. `docs/reference/physics-parameters.md` says the same.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server library's tests gave 2329 passed, 0 failed, 45 ignored.

## Re-verified 2026-12-23 (review of the initial layout)

`force_compute_actor.rs` changes in tests only since `ba2996527`. No force, parameter or stored key changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server library's tests gave 2335 passed, 0 failed, 46 ignored.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

The held-node change and the kernel clean-up from main now stand beside the initial layout (ADR-2241). Each was checked against this record on its own branch; no text of theirs overlaps. A held node's followers and the initial layout both leave the stored values as they are.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: the server workspace (4,669 passed; the one failure was the process-spawn list, corrected in `a034ffa42`) and the GPU tests on an RTX A6000 (160 passed).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

Node positions are saved and restored by page identity (ADR-2252). No force, stored key or default changed; `physics-parameters.md` describes the saved layout.

## Re-verified 2026-12-24 (`5f09541aa`, a comment)

Only a comment in `layout_handler.rs` changed: the client now repeats the call on page load for the one-shot modes only.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

A position read-back from before a graph change is dropped, and a renamed page re-uploads the graph (ADR-2252). No force, stored key or default changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`680eb6aad`, test change)

Only tests in the engine and its supervisor changed since the last check.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4522892bd`, one copy of each GPU kernel)

Since the last stamp, `execution.rs` passes a null filter to the bounding-box kernel and lost the uncalled `execute_physics_step` wrapper. Force definitions are applied as before. Decision unaffected.

## Re-verified 2026-12-24 (`84591dca9`, review fixes and the merge of main)

Since the last stamp, `execution.rs` changed in one test comment only. The merge of main brought one comment in `layout_handler.rs`, noted above. Decision unaffected.

## Re-verified 2026-12-24 (`40ec52979`, second review)

The GPU clean-up on main (#106, ADR-2238) is merged in; its own check is above. A mostly new graph that replaces a restored one before the stored "physics off" arrives is laid out (ADR-2252). No force, stored key or default changed here.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c3b1e7c09`, one engine per start)

Only when and where the layout engine is built changed: the supervisor's is waited for, and an engine that replaces another gets the resident graph with its present positions (ADR-2053). The GPU gate gained the first-engine tests. What a step computes, the buffers, the constraints, the labels, the switches and what is saved are as this record says.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`15ef25cd6`, one engine per start, with main)

The physics actor keeps the clustering settings for whichever engine arrives, and its own engine, built only if none does, knows where to publish positions. What a step computes and what is stored are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c7a4b36ae`, pins follow their node, and the first graph waits for the engine)

Pins and holds follow their node through a renumbering, and the graph is served once the engine has placed it (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

## Amendment — 2026-12-24: the community detector's settings

`clusteringAlgorithm`, `clusteringResolution` and `clusteringIterations` escaped decisions 2 and 3: the
route stored any value and the engine quietly used another.

- The route refuses an algorithm other than `leiden` or `louvain`, a resolution outside 0.1–10 and
  iterations outside 1–1000. The engine reads the same constants (`physics_bounds.rs`).
- A document stored before this can still hold such a value. It becomes what the engine runs for it when
  the next physics edit is stored; otherwise it would make every later edit of any setting fail.
- The engine records when detection last ran for this graph and these settings. It used to read that from
  the number of communities, so a graph with a single community, and a detection that failed, were detected
  again on every step, which almost stopped the layout of 10,000 nodes.

Tests: `a_single_community_is_detected_once` (GPU; fails with the old rule),
`detector_settings_are_bounded_and_stored_ones_repaired`.

## Re-verified 2026-12-24 (`37953a886`, community detection once)

Community detection runs once per graph and settings, and the route refuses detector values that the engine cannot use (ADR-2140, amendment of 2026-12-24). Nothing else here changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`ca540a85d`, linear Louvain pass)

Community detection reads each link once and is otherwise unchanged (ADR-2061, amendment of 2026-12-24). Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`cc342282a`, new link weights detect communities again)

The engine detects communities again when the links' weights change (ADR-2061), and the merge of a settings patch repairs stored detector settings in one function. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`35c228cfa`, community weights added up on the host)

The host adds up community weights between Louvain passes, in node order (ADR-2061). Nothing this record describes has changed.

## Re-verified 2026-12-24 (`81bb5b6fa`, main with room sign-in and single detection)

Main brought room sign-in (ADR-2264) and one community detection per graph (ADR-2061). Pins and holds follow their page as before. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`45242ca9a`, the review's findings)

A pin that ends frees its index on the device, a hold ends with physics off too, and a first load that succeeds after a failed one says it is loading (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`eaf3fd247`, communities contracted on the host, main taken in)

Communities are contracted on the host in node order, and two clustering kernels are gone (ADR-2061, ADR-2238). Main with pins that follow their page (#117) is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b7daef001`, communities found on the host)

Louvain and Leiden run on the host (ADR-2061, amendment of 2026-12-24); their kernel and its buffer are gone. Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`799f2324b`, community search beside the layout)

The community search runs on a copy of the links while the layout goes on (ADR-2061, amendment of 2026-12-24). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`26581b016`, one community search at a time)

A community search keeps its place until its thread ends, an unchanged graph is not searched again, and detection runs take turns (ADR-2061, amendment of 2026-12-24). What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8dd1d2bca`, steady groups with one search at a time)

Community searches start from the previous groups, one at a time, and a community goes on the wire under its stable id (ADR-2061 and ADR-2206, amendments of 2026-12-24). No frame, force or stored setting changes; what this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`a37812d82`, two more assertions in tests)

## Re-verified 2026-12-24 (`1aeb50316`, two more assertions in tests)

Only tests changed. What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`489ad61d2`, a test allows for a better grouping)

Only a test changed. What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`07e1482a1`, searches go on until nothing is gained)

Only when a community search ends has changed, as ADR-2061 says.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2479c8201`, GPU tests do not skip unseen)

Tests only: a GPU test fails when a card is required and says so when it skips.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8980050aa`, GPU tests run on request)

The cited tests ask for the GPU through test_device; the cited code is unchanged.

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d6d762b00`, main with #130)

Main merged; GPU tests ask for their device through test_device.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`29dd105c5`, the layout is saved first at a stop)

## Re-verified 2026-12-24 (`aa3aea1f7`, a pin that changes nothing gives no impulse)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`85ab3f562`, the second candidate)

## Re-verified 2026-12-24 (`30743e646`, sizes told by the caller's view)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

`src/adapters/sqlite_settings_repository.rs` gains a query for the sync records of one file name and a lock that lets one corpus sync run at a time. No settings row, default, bound or migration changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1fe57eeac`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the rules for shares, incomplete listings and the mirror.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-24 (`ed004f546`, links to hidden pages, shares judged by identity)

Main and this branch are joined; `src/adapters/sqlite_settings_repository.rs` is as each side verified it above.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

`src/adapters/sqlite_settings_repository.rs` has a new table for the names of unpublished pages (ADR-2040). The settings and their migrations are untouched. The same database now also says whether a sync has left that record open.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`aea51631f`, One file has the node of a shared name)

What the former file leaves behind goes with it; no decision changed.

## Re-verified 2026-12-24 (`4237fed0b`, ontology totals)

Totals over the whole ontology store go to those who see all of it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`f8e2f39f7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`69ff58e4d`, Say nothing about what nobody measures)

Unmeasured GPU, frame and network figures and the inference depth are null instead of zero or made up; the fields stay. The ontology browser no longer asks for ever when there is nothing or an error, and the inferred links stay when the server cannot answer.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8325de27e`, Try for an engine ever more rarely)

Without a card the attempts have a growing pause, the log stays quiet and the desktop says that the layout stands still. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`42b26ed65`, Try for an engine ever more rarely)

The pause grows to a minute also where the supervisor sends the same address again. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`844e6761b`, A replaced engine actor is asked at once, and the log says less)

The stored address goes to debug; the document says what the log has; the test covers a GPU actor the supervisor replaced.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`14608fccb`, An engine that stops is told, and a changed force starts it again)

After five failed steps in a row, or a layout that ran away, the settlement answer has engineFailed and the desktop says Layout stopped. A changed force now clears the failed mark; before, it gave one step and the layout stood still for good.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`5c1bbf186`, Whatever wakes a layout gives a stopped one a new attempt)

A layout that ran away or whose engine kept failing stays stopped until something is changed. Two ways to
change something did not reach it: a write of the damping alone, and parameters that reached the
orchestrator before the card. Now every wake lets it start again from its last good positions, and new
positions (a reset, an upload, another graph) are kept. The card's actor is told when the orchestrator
gives up, so there is one count, and with physics switched off the status says paused. Not run on a card.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`18d6610f7`, A layout that ran away gets its good positions back before it steps again)

When the card was busy at the moment of recovery, the halt was cleared and the layout went on from the bad
positions. The recovery now stays due until it is done.
A changed setting starts the count of failed steps and of bad frames again; a moved pin does not, or frequent
wakes would keep the breaker from tripping. The desktop says "Standing still" where nobody paused anything.
A card test holds new positions, the last good ones and a busy card. It has not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b00545810`, A start without a driver does no harm, and every changed setting gives a stopped layout its full attempts)

Where the CUDA toolkit is installed without a driver, its stub library cannot put an error into words, and
formatting one panicked: the layout actor was restarted for ever and engineMissing stayed false. The first call
now prints its error by name.
From the review: a poisoned lock is not a busy one, so a recovery cannot be put off for ever; the orchestrator
and the GPU actor share one answer to "does this setting change the layout"; a changed repulsion mode or edge
weighting starts the count of bad frames again; a step between the arrival of new positions and their upload
does not put the old ones over them.
Not run on a card yet: the two card tests of a layout that ran away.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`086b6828d`, Remove two messages to the layout engine that nobody sent)

UploadPositions had a handler and no sender; UpdateGPUPositions had neither. ADR-2238 says where to read
them. The card test of a layout that ran away sets the far positions on the engine itself, and new positions
are tested by the reset. The repulsion mode is now covered in the orchestrator's test of a new attempt.

## Re-verified 2026-12-25 (`dafad6819`, DAG and maturity layering read what the graph stores)

DAG Layering took its levels from links of type hierarchy, which no sync writes, so it moved nothing on a
real graph. It now uses the ranks the radial layout has, from the subclass links. Maturity Layering knew
three of the vocabulary's words; established, draft, stub and deprecated had no stage. Both forces are off
by default. Not run on a card.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`e867a419e`, Every class lies below all its parents, and an old switch that did nothing is turned off once)

A level is the longest way down through subclass links, with the most general classes on top. A public page
counts public parents only, in the height and in the answer of the route, so neither tells of a hidden page.
The kernel gets the nodes grouped by level. Levels that do not fit the world bounds are told in the log.
A stored "DAG Layering: on" from before is archived and turned off once, so that an update moves no layout.
Not run on a card yet: the new card test, and the goldens semantic_dag and semantic_production, which have to
be recorded anew because the force changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`29a4bf375`, Measure a step with and without the hierarchy levels)

At the live graph size, with levels as large as those of knowledge/ on made-up nodes, off and on in turn. It
fails if the force did not separate the levels, so that a force that did nothing cannot pass for a cheap one.
It ran on the HP's GPU 0 at `4f3d8d33f`: 6.45 and 6.50 ms a step without the levels, 7.12 and 7.18 ms with
them.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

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

## Amendment (2026-12-25)
[ADR-2272](ADR-2272-one-value-per-setting.md) extends decision 2 to every setting, visual ones included, and gives the ranges of the physics numbers one table that both panels read.

The repulsion charge by domain (1.2 / 0.6) and the kernel's factors for pairs of domains (0.1 and 3) are no longer code constants: they are the four stored numbers `repulsionSameDomain`, `repulsionCrossDomain`, `repulsionOneWithoutDomain` and `repulsionBothWithoutDomain`, and `domain_charge.rs` is gone. Class mass stays derived.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

ADR-2272 extends this record. The ranges moved to `physics_fields.rs`; a row the simulation refuses is replaced by what acted; `clusterStrength` lost its clamp; `numbers_for_a_stored_zero` states what a stored 0 stands for, taken from `resolve_mode_defaults`, which is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`cf2fbcf26`, one value per setting, second part)

`physics_restore.rs`, `settings_routes.rs`: a row that does not say what runs is archived before anything replaces it. One stored definition per force, and no scale factors.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `execution.rs`: one side applies the community pull as stored, so it also runs between 0 and 0.0001; the other only adds a measurement. `sqlite_settings_repository.rs`: the seed of the snapshot and the one-time switch-off of the levels meet; each is as it was on its side.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`3f1100cc0`, the size of a room is a setting)

`settings_routes.rs` checks the headset's room size before it merges a patch into the `visual` document. The room's size is stored in metres with its own range and is no force. The forces' definition is untouched. The largest room is 66 m instead of 96, and only a test in `settings_routes.rs` changes for it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`a343fa5ea`, links on record)

The settings store has a table for these targets. No physics setting moved.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`ce2be27ac`, names in every spelling with main)

The merge joins main's changes to the layout with a table in the settings store. They do not touch each other.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`4484092e0`, Ninth bundle: reviewed parts together)

names-in-every-spelling c1857c582

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`1f4fa7b12`, Ninth bundle: reviewed parts together)

names-in-every-spelling c1857c582, headset-eight 5b63fba11

## Re-verified 2026-12-25 (`b9c407c9c`, Every SQLite store waits for who writes to its new file)

A file that is not in WAL mode yet, while another connection writes to it, refused the switch at once: SQLite
does not ask the busy handler there, whatever the timeout. Two parts that open a new store together could
meet that. All five stores now set the wait and try the switch again through one helper, for ten seconds at
most. The tests hold the lock from a second connection; without the cure both fail.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`65f22efc1`, Ninth bundle: reviewed parts together)

names c1857c582, headset-eight 5b63fba11, stores-wait-to-open 1daa805e0

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`462254797`, feat(gpu): a level alone decides the height of its nodes)

The pull of a hierarchy level was added to the other forces, and the links drew the levels together and out
of order. sf_scatter_add_forces, the last step before the integration, now sets the vertical force of a node with
a level to that pull. Default pull 0.5 instead of 0.03 (1.0 since `aff2c40ff`). Goldens semantic_dag and semantic_production recorded anew
on the HP's RTX 6000 Ada.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`aff2c40ff`, fix(gpu): the pull of the levels is measured with the masses of the server)

Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b40f8c7e8`, fix(store): older databases can be opened by two at once)

Missing columns are looked for and added under the write lock, in one transaction, by one shared function. Two openers of an older KPI or decisions file collided with 'duplicate column name'.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 7 clauses hold, 5 differ, 1 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

70 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Some values that reach the card are not in the stored settings: thresholds, world bounds and caps come from `data/dev_config.toml`. (VC-FORCES-OUTSIDE-SETTINGS)
- Code still holds factors: repulsion of 0.1 and 3.0 for same and different domains with linLog off, and an isolated spring of 0.01. (VC-FORCES-OUTSIDE-SETTINGS)
- Three stored values of "Cross-Domain Links" (its switch, strength and rest length) are uploaded and used by no force. (VC-CROSS-DOMAIN-LINKS-SWITCH)
- The force of the typed links has no switch in the store. Its values come from a table in the code. (VC-FORCES-OUTSIDE-SETTINGS)
- That table has a write route of its own, which passes by the settings store and their ranges. (VC-FORCES-OUTSIDE-SETTINGS)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- D6: defaults are calibrated by measurement

**Holds**

- Hold overlays may change what acts while a node is held, without touching the stored values (ADR-2169) (`execution.rs`)
- D5 (with ADR-2272): the controls are described once in the Rust table and the committed copies are pinned to it (`docs/reference/semantic-forces-fields.json`, `semanticFields.json`)
- D6: dag and maturityLayout ship off (`semantic_config.rs`, `sqlite_settings_repository.rs:158`)
- Layout lock: static_asserts on the device layout; unknown keys rejected (`semantic_forces.cu:132-155`)
- Removed: SemanticForcesActor, Configure* messages, UpdateAdvancedParams, fill_mode_defaults, the sssp/params routes (`src/handlers/api_handler/analytics/mod.rs:294-331`)
- Mode defaults: a stored 0 means the mode's default, resolved in one place (rulings of 2026-10-31) (`crates/visionclaw-domain/src/models/simulation_params.rs:513-542`)
- 2026-12 amendments: detector settings checked and repaired, enabled freezes, temperature anneals (`physics_fields.rs:70-76`, `settings_routes.rs:162`)

## What the engine keeps, 2026-12-26 at `1e686a662`

`src/actors/gpu/force_compute_actor.rs` changed: the end of the first layout saves it, and one unused handler is gone. No force, value or default changed. The clauses on the forces were read against that change and are unaffected by it; the points under **Differs** stand.

## One route for shortest paths, 2026-12-26 at `977f325bd`

`src/handlers/api_handler/analytics/sssp_handlers.rs` lost `compute_sssp`, which wrote no parameter. The toggle still writes the stored physics document and the status reads it; decisions 1 to 3 were read against both and hold.

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

`/api/settings/constraints` is not a physics parameter: no force reads it. Its values were sent to an actor that refused them, and the log said they had arrived; they are only stored now. The one path from the physics settings to the card is unchanged. The clauses hold.

## Re-verified 2026-12-25 (`61caeab54`, one second press)

`settings_routes.rs`: line breaks in one test. No code changed.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

The repulsion by domain, which this record left as code constants, is now stored as well. The spring of isolated nodes (0.01) is still in the code; see the amendment of the same day. One conversion still serves both paths, and the new numbers go through it.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

The factors for repulsion by domain (0.1, 3, and the charges 1.2 and 0.6) left the kernel and the deleted `domain_charge.rs`; they are four stored numbers that take the one write path, are applied as stored and are compared by the change checks of both actors. That settles the first half of the second point under **Differs**. Decision 2 still does not hold in full: the spring of isolated nodes is 0.01 in code (`src/utils/unified_gpu_compute/execution.rs:1005`), and thresholds and world bounds come from `data/dev_config.toml` (`src/models/simulation_params.rs:834-844`). The points on cross-domain links and on the table of typed links stand, as their code did not change; the other clauses hold. On an RTX 6000 Ada at `b3c7a4f9d` the 45 tests of the force kernels and the server's 40 card tests of this module passed, after three references of the classic repulsion were recorded anew.
