---
id: ADR-2238
title: Delete retired code and index it by the commit to mine
date: 2026-12-23
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 661fb960617f8df668c5007e6ac3875c5bd2794a
verified_paths: []
owner: jjohare
review_trigger: a proposal to bring back a feature listed here, or a further batch of deletions
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source+test
acceptance_boundary: import walks, a full Rust workspace test run and the client suite show nothing built or loaded used these files; no claim is made that a listed feature worked well when it was last live
---

# ADR-2238 — Delete retired code and index it by the commit to mine

## Context

The tree carried commented-out tests, uncompiled folders, client features no page loaded and
second copies of live modules. They read as coverage and capability that did not exist. The
owner asked on 2026-12-23 for the code to be culled, with enough of a trail to find each
feature again.

## Decision

Retired code is deleted, not commented out, stubbed or parked in an archive folder. Each
deletion gets a row below: what it did, what does the job now, and the commit to mine. The
ledger's front page and the baseline and XR documents point here and do not repeat the rows. A feature that returns is
designed against current code, using the old source as reference; it is not restored wholesale.

### How to retrieve

`BASE` is `c108c4b97`, the last commit on main that holds everything below.

    git show <commit>:<path>                     # read one file
    git ls-tree -r --name-only <commit> -- <dir> # see what sat beside it
    git log --follow <commit> -- <path>          # how it got that way

"Last live" is the newest commit on main's first-parent history where an import walk from the
app's entry point reached the file. Mine that commit for a feature that worked with its
neighbours, and `BASE` for its newest text. "Never" means the walk found no such commit.

### Client features (under `client/src/`)

| Feature | Path at the commit | Last live | Also mine | Now |
|---|---|---|---|---|
| Saved workspaces: create, archive, favourite, live sync | `api/workspaceApi.ts`, `hooks/useWorkspaces.ts` at BASE | never | `64dee47ed` for the server side, below | nothing (ADR-2247) |
| Constraint definitions API | `api/constraintsApi.ts` at BASE | never | | the settings and physics routes |
| LiveKit spatial voice rooms | `services/LiveKitVoiceService.ts` at BASE | never | `dac27e30b:client/src/services/VoiceOrchestrator.ts` | ADR-2160 (proposed) |
| SpaceMouse navigation, first version | `features/visualisation/controls/SpacePilotController.ts`, `features/visualisation/hooks/useSpacePilot.ts` | `7a558f810` | `dac27e30b` for its connect button | `features/control-center/status/useSpacePilot.ts` |
| Shortest-path controls | `features/analytics/components/ShortestPathControls.tsx` | `48c080b65` | BASE | the server's `/shortest-path` and `/sssp/compute` routes |
| Semantic analysis hook | `features/analytics/hooks/useSemanticService.ts` | `9ad8c5ee8` | BASE | the server's analytics routes |
| Client graph metrics | `features/graph/services/aiInsights/graphMetrics.ts` | `7bd728bf8` | BASE, as `features/graph/services/graphMetrics.ts` | server analytics |
| Client graph computations | `features/graph/utils/graphComputations.ts` at BASE | never | | `features/graph/utils/domainColors.ts` and server analytics |
| Health dashboard | `features/monitoring/components/HealthDashboard.tsx`, `features/monitoring/hooks/useHealthService.ts` at BASE | never | `docs/how-to/features/monitoring.md` at BASE | no page; the server's `/health` routes remain |
| Telemetry debug overlay | `telemetry/DebugOverlay.tsx` at BASE | never | | nothing |
| Remote console logging | `services/remoteLogger.ts` | `23e76e2e5` | BASE | nothing in the client; the server's `/client-logs` route remains |
| Browser and headset capability probe | `services/platformManager.ts` | `619b439be` | BASE | the Godot client (ADR-2081) |
| Browser support warning | `components/BrowserSupportWarning.tsx` | `59da71a4b` | | the Status chip and flyout note |
| Error notification and handlers | `hooks/useErrorHandler.tsx` | `72eb457e1` | BASE for `components/ErrorNotification.tsx` and `hooks/useWebSocketErrorHandler.ts` | the design system's `Toast.tsx` |
| Markdown renderer with code highlighting | `features/design-system/patterns/MarkdownRenderer.tsx` | `72eb457e1` | BASE | nothing |
| Alert box, toast hook, selective settings hook | `features/design-system/components/Alert.tsx`, `hooks/useToast.ts`, `hooks/useSelectiveSettingsStore.ts` at BASE | `1b73c33c8` for the settings hook | | design system components and the settings store |
| Collaboration, exploration, time-travel and VR modes | `features/graph/services/interactionModes/`, `features/graph/services/advancedInteractionModes.ts` | BASE, loaded but with no control that opened them | `ac24719d9:client/src/features/graph/components/GraphFeatures.tsx` had the controls | the XR client and server presence |
| Graph comparison, synchronised views, animations | `features/graph/services/graphComparison.ts`, `graphSynchronization.ts`, `graphAnimations.ts` (same folder), `features/graph/innovations/index.ts` | as above | `ac24719d9` | nothing |
| Ontology contribution form and pod sync | `features/ontology/components/OntologyContribution.tsx`, `features/ontology/services/JssOntologyService.ts` | `dc786e494` | BASE | the governed proposal route |
| Ontology inference panel and constraint groups | `features/ontology/hooks/useInferenceService.ts`, `features/ontology/components/ConstraintGroupControl.tsx` | BASE, calling removed routes | `dac27e30b` for the panel | signed validation in the ontology panel |
| Class hierarchy renderer | `features/ontology/hooks/useHierarchyData.ts` at BASE | never | `dac27e30b:client/src/features/visualisation/components/HierarchyRenderer.tsx` | server-side layout modes |
| Batched binary position upload | `utils/BatchQueue.ts`, `utils/validation.ts`, `services/binaryProtocol/ssspVoice.ts` | BASE, never fed | | `nodeDrag*` text frames |

`dac27e30b` is the parent of `7ae0393df`, the July sweep that removed 69 companion modules.

### Server features (all at BASE)

| Feature | Path | Now |
|---|---|---|
| Semantic analysis actor and adapters | `src/actors/semantic_processor_actor.rs`, `src/adapters/actix_semantic_adapter.rs`, `src/adapters/gpu_semantic_analyzer.rs`, `src/application/semantic_service.rs` | CPU functions behind the semantic routes |
| Query and directive layer | `src/application/knowledge_graph/`, `src/application/physics/`, `src/application/settings/`, `src/application/events.rs` | handlers and actors calling the repositories |
| Physics orchestrator port | `src/adapters/physics_orchestrator_adapter.rs`, `src/ports/physics_simulator.rs` | the physics actors |
| Ontology enrichment and edge classification | `src/services/ontology_enrichment_service.rs`, `src/services/ontology_reasoner.rs`, `src/services/edge_classifier.rs`, `src/services/ontology_converter.rs` | the Whelk engine |
| Second reasoner, validator and OWL parser | `crates/visionclaw-ontology/src/inference/`, `crates/visionclaw-ontology/src/reasoning/`, `crates/visionclaw-ontology/src/ontology/` | the Whelk engine and the live `OwlValidatorService` |
| Multi-server agent visualisation | `src/actors/multi_mcp_visualization_actor.rs` | the agent routes and `agent_visualization_protocol.rs` |
| MCP client library and telemetry client | `src/utils/mcp_client_utils.rs`, `src/client/mcp_tcp_client.rs` | `src/utils/mcp_tcp_client.rs`, `mcp_connection.rs` |
| Server-side settings cache client | `src/client/settings_cache_client.ts` | the client's settings store |
| Audio processing | `src/utils/audio_processor.rs` | the speech service |
| CUDA error recovery | `src/utils/cuda_error_handling.rs` | errors returned by the GPU actors |
| Generic restart supervisor | `crates/visionclaw-actors/src/supervisor.rs` | ADR-2045 |
| Duplicate GPU clustering wrappers | `src/handlers/api_handler/analytics/real_gpu_functions.rs` | `analytics/clustering.rs` |
| Settings wire protocol, stale copy | `src/protocols/binary_settings_protocol.rs` | `crates/visionclaw-protocol/src/protocols/binary_settings_protocol.rs` |
| MCP socket probes | `src/bin/test_mcp_connection.rs`, `src/bin/test_tcp_connection_fixed.rs` | nothing; the port 9500 producer is gone |

### GPU kernels and helpers (all at BASE)

`cuda/` is `crates/visionclaw-gpu/src/cuda_sources/`.

| Feature | Where | Now |
|---|---|---|
| Landmark choice, Barnes-Hut stress layout, approximate all-pairs paths | `cuda/gpu_landmark_apsp.cu` | stress layout is withdrawn too (below); all-pairs paths are refused (ADR-2054) |
| Shortest-path frontier compaction, atomic and scan | `cuda/sssp_compact.cu` | `compact_frontier_kernel` in `cuda/visionclaw_unified.cu` |
| Shortest paths by edge relaxation, with a negative-cycle check | `sssp_*_kernel` in `cuda/gpu_clustering_kernels.cu` | `relaxation_step_kernel` and `sssp.rs`; negative weights are refused |
| Bounding box in one kernel | `cuda/gpu_aabb_reduction.cu` | `compute_aabb_reduction_kernel` in `cuda/visionclaw_unified.cu` |
| Grid helpers and automatic block size | `cuda/dynamic_grid.cu` | `build_grid_kernel`; `VISIONCLAW_BLOCK_SIZE` |
| Second copies of K-means, LOF and z-score, and feature statistics | `cuda/visionclaw_unified.cu` | `cuda/gpu_clustering_kernels.cu` |
| LOF through a spatial grid | `compute_lof_kernel` in `cuda/gpu_clustering_kernels.cu` | `lof_knn_kernel`, `lof_density_kernel`, `lof_score_kernel` |
| Tiled DBSCAN neighbours, label compaction, weighted K-means seeding | `dbscan_find_neighbors_tiled_kernel`, `dbscan_compact_labels_kernel`, `compute_total_weight_kernel`, `select_weighted_centroid_kernel` in the same file | the untiled DBSCAN kernels and `init_centroids_kernel` |
| Physicality and role centroids, hierarchy levels | `cuda/semantic_forces.cu` | `calculate_type_centroids` in the same file serves all three groupings; levels are worked out in `src/gpu/semantic_forces.rs` |
| PageRank normalisation | `pagerank_normalize_kernel` in `cuda/pagerank.cu` | none needed: dangling mass is redistributed at each step |
| Double-buffered position downloads | `src/utils/unified_gpu_compute/async_transfer.rs` | the blocking downloads in `execution.rs` |
| Pooled GPU buffers with leak detection | `src/gpu/memory_manager.rs`, `tests/gpu_memory_manager_test.rs` | `cust` buffers owned by `UnifiedGPUCompute` |
| Render-data conversions | `src/gpu/conversion_utils.rs` | the length check in `RenderData::validate` |

`crates/visionclaw-gpu/tests/kernel_inventory.rs` fails when a kernel has two definitions or no
caller.

### GPU single copy, 2026-12-24 (all at `82e88b6c4`)

`cuda/` is `crates/visionclaw-gpu/src/cuda_sources/`; `ugc/` is `src/utils/unified_gpu_compute/`.

| What it was | Where | Now |
|---|---|---|
| Host wrappers for the semantic kernels and relationship table (`set_semantic_config`, `set_dynamic_relationship_buffer` and its four companions, `visionclaw_ffi_stubbed`, two unread device globals) and the native build of the file | `cuda/semantic_forces.cu`, `src/utils/cuda_ffi_stubs.c` | `ugc/semantic.rs` writes the constants and launches from PTX |
| Second, native build of every unified kernel, linked for one host function | `build.rs` link of `cuda/visionclaw_unified.cu` | `cuda/thrust_sort.cu` |
| Exclusive-scan wrapper, RAII buffer template, `vec3_dot`, `vec3_normalize`, `clamp_float` | `cuda/visionclaw_unified.cu` | nothing needed them |
| `DAMPING_FACTOR` and `EPSILON` constants | `cuda/pagerank.cu` | damping is a kernel argument |
| Connected-components PTX and `PTXModule::GpuConnectedComponents` | `build.rs`, `crates/visionclaw-gpu/src/ptx_loader.rs` | the linked function in the same `.cu` |
| Shared-memory PageRank iteration (`pagerank_iteration_optimized_kernel`, `pagerank_iterate_optimized`) | `cuda/pagerank.cu` | `pagerank_iteration_kernel`, which gave the same bits in less time; `useOptimized` is accepted and ignored |
| Second bounding-box kernel (`compute_connected_aabb_reduction_kernel`) | `cuda/visionclaw_unified.cu` | `compute_aabb_reduction_kernel` with a degree-weight buffer |
| Contraction of Louvain communities on the GPU (`louvain_relabel_nodes_kernel`, `louvain_aggregate_edges_kernel`) | `cuda/gpu_clustering_kernels.cu` | the host: the threads' order changed the result (ADR-2061) |
| Louvain and Leiden on the GPU (`louvain_local_pass_kernel`, `community_slot`, `compute_node_degrees_kernel`, `run_leiden_community_detection` with its refinement, `contract`, `modularity_csr`), and the first-phase search for callers with a restricted view (`local_moving`) | `cuda/gpu_clustering_kernels.cu`, `cuda/visionclaw_unified.cu`, `ugc/leiden.rs`, `ugc/community.rs`, `visible_analytics.rs`; last in `dada54ded` | `src/utils/communities.rs`, one search for all callers: all nodes moving at once never settled on even graphs (ADR-2061) |
| PTX smoke test, diagnostic report, metrics report, environment fix-up | `src/utils/gpu_diagnostics.rs` | PTX validation and launch checks in the same file |
| Kernel-timing store and its statistics, memory-usage fields, `GPUPerformanceMetrics`, `update_memory_usage`, `log_gpu_error` method | `ugc/metrics.rs`, `ugc/types.rs` | the PageRank log line, unchanged |
| `execute_physics_step`, `download_csr`, `set_mode`, `build_relationship_gpu_buffer` | `ugc/execution.rs`, `ugc/memory.rs`, `src/gpu/semantic_forces.rs` | `execute_physics_step_with_bypass` |
| `load_all_ptx_modules_sync`, `load_ptx`, `compile_ptx_fallback_sync`, `get_compiled_ptx_path_legacy`, `COMPILED_PTX_PATH` | `crates/visionclaw-gpu/src/ptx_loader.rs` | `load_ptx_module_sync` |
| Do-nothing C stand-ins for the linked GPU functions, used when `nvcc` failed (last in `82fceb5d2`) | `src/utils/cuda_ffi_stubs.c`, the "PTX-only mode" of `crates/visionclaw-gpu/build.rs` | the build stops |
| Kernel compilation by the running server (`compile_ptx_fallback_sync_module`, `detect_runtime_cuda_arch`, `effective_cuda_arch`) and the search of old build folders (last in `82fceb5d2`) | `crates/visionclaw-gpu/src/ptx_loader.rs` | the build compiles; `load_ptx_module_sync` names every place it looked |
| `SafetyStatus`, `HealthLevel`, the `legacy` type aliases | `src/gpu/visual_analytics.rs`, `src/gpu/types.rs` | nothing used them |

`init_communities_kernel`, which only the Louvain conformance test called, went on 2026-12-24 (`0c68f021e` has
the source). Kept although the server does not launch or call it:
`build_compute_mask_kernel`, `set_compute_mask` and `clear_compute_mask` (ADR-2191);
`enable_sssp_spring_adjust` and `is_sssp_spring_adjust_enabled` (the runtime input ADR-2029 names);
`gpu_safety.rs` and `memory_bounds.rs` (tested host-side checks). The PageRank PTX is loaded
only by its conformance test, while the server launches the linked build of the same source.

`crates/visionclaw-gpu/tests/kernel_names.rs` fails when a looked-up kernel name is absent from
the PTX module it is looked up in.

### Withdrawn by the owner on 2026-12-23 (ADR-2247), at `64dee47ed` unless a row says otherwise

These worked, or partly worked, and were withdrawn by choice. Paths are from the repository root. Three files
changed slightly afterwards (role checks and log privacy), so take the newer text from `3ffdfe35c`:
`physics_handler.rs`, `speech_voice_integration.rs` and `PushToTalkService.ts`. The tests for these features,
and the older voice guide `docs/how-to/features/voice-integration.md`, are at the same commit.

| Feature | Path | What stopped it being used | Now |
|---|---|---|---|
| Browser voice: talk button, transcript overlay, push-to-talk bound to the selected agent, microphone capture, spoken replies | `client/src/components/VoiceButton.tsx`, `VoiceIndicator.tsx` (same folder), `client/src/features/voice/`, `client/src/hooks/useVoiceInteraction.ts`, `client/src/services/VoiceWebSocketService.ts`, `PushToTalkService.ts`, `AudioInputService.ts`, `AudioOutputService.ts`, `AudioContextManager.ts` (same folder), `client/public/audio-processor.js` | no page mounted the button; its speech recogniser is one nothing here starts | the server's `/ws/speech`, and voice in Codescape |
| Voice availability notice | `client/src/features/control-center/status/voiceSupport.ts` | it reported on the row above | nothing |
| Tagged voice commands | `src/services/voice_tag_manager.rs`, `src/services/speech_voice_integration.rs`, `src/tests/voice_tag_integration_test.rs` | the supervisor that acted on them had gone, so each reply was a notice | a typed command that names no agent is refused |
| Saved workspaces, server side | `src/handlers/workspace_handler.rs`, `src/actors/workspace_actor.rs`, `crates/visionclaw-domain/src/models/workspace.rs`, `src/models/workspace.rs`, the messages in `crates/visionclaw-actors/src/messages/graph_messages.rs` | no screen; any Editor could change anyone's | `/api/workspace` answers 410; `data/workspaces.json` is left alone |
| Physics control addresses and their stand-in engine | `src/handlers/physics_handler.rs`, `src/application/physics_service.rs`, `src/adapters/actix_physics_adapter.rs`, `crates/visionclaw-adapters/src/messages.rs`, `crates/visionclaw-domain/src/ports/gpu_physics_adapter.rs`, `gpu_semantic_analyzer.rs` (same folder) | they ran a private engine with no GPU and reported success | `/api/physics` answers 410; `/api/settings/physics` and `/wss` do the work |
| Stress layout, solver and GPU steps | `src/actors/gpu/stress_majorization_actor.rs`, `src/physics/stress_majorization.rs`, `src/handlers/api_handler/analytics/stress_handlers.rs`, `run_stress_majorization` in `src/utils/unified_gpu_compute/metrics.rs`, two kernels in `gpu_clustering_kernels.cu`, `docs/how-to/features/stress-majorization-guide.md`, `scripts/tests/test-p1-1.sh` (at `e0eaf0e35`) | the request went to the wrong actor, which always refused it | `/api/analytics/stress-majorization` answers 410; the layout modes under `/api/layout` |
| Constraints guessed from topics and similarity | `src/physics/semantic_constraints.rs`, `lsh.rs`, `simd_forces.rs`, `integration_tests.rs` (same folder, at `e0eaf0e35`) | only its own tests called it | the `physics.semantic` settings and the ontology's constraints |
| Root npm package and tests no runner reads | `package.json`, `package-lock.json`, `aqe`, `tests/settings/PresetSelector.test.tsx`, `tests/settingsSearch.test.ts`, `tests/solid/nip98.test.ts`, `tests/test-git-nostr-auth.js`, `tests/test-nostr-auth.js` (at `fd375c81c`) | only the `aqe` wrapper, which nothing called, ran a tool from the package; Vitest reads `client/src` only, and the tests import deleted files or no project code | `client/package.json`; tests beside the code in `client/src` |
| Head-tracked parallax (webcam) | `client/src/hooks/useHeadTracking.ts`, `client/src/features/visualisation/components/HeadTrackedParallaxController.tsx`, `client/public/models/face_landmarker.task`, package `@mediapipe/tasks-vision` 0.10.21 | the page's own security policy blocked its runtime; no switch | the headset |

### Large files taken out of the tree, all at `64dee47ed`

Deleting them makes a checkout and an image build smaller. It does not shrink the history.

| Files | Path | Size | Now |
|---|---|---|---|
| Raw per-claim outputs of the Hooke memory experiments | `crates/hooke-memory/results/**/*.jsonl` | 61 MB | the score files stay beside them |
| September 2026 walkthrough video | `docs/assets/media/2026-09-02-immersive-agent-actions.mp4` | 65 MB | the copy GitHub hosts, linked from `README.md` |
| Ontology evaluation slides | `archive/visionclaw-docs/eval/linkedin-slides/`, `ontology-augment-linkedin-deck.pdf` (same folder) | 19 MB | `deck.tex` and `deck.pdf` in that folder |

### Tests

At BASE the 42 root test files were commented out. The commit given is the last with running code.

| Behaviour once covered | File under `tests/` | Commit |
|---|---|---|
| GitHub sync regressions | `CRITICAL_github_sync_regression_test.rs`, `github_sync_fix_test.rs` | `5af3f2b4a` |
| CQRS API | `cqrs_api_integration_tests.rs` | `9dc8395f9` |
| GPU memory, stress majorisation | `gpu_memory_manager_tests.rs`, `stress_majorization_benchmark.rs` | `ec3eccbb2` |
| GPU semantic forces | `gpu_semantic_forces_test.rs` | `c69c62c83` |
| Reasoning, settings integration, module root | `reasoning_tests.rs`, `settings_integration_test.rs`, `mod.rs` | `7ac825e14` |
| Ontology schema | `test_ontology_schema_fixes.rs` | `fea250994` |
| API | `api_validation_tests.rs`, `granular_api_tests.rs` | `3eaf3ffc7` |
| Physics and GPU | `auto_pause_functionality_test.rs`, `boundary_detection_tests.rs`, `buffer_resize_integration.rs`, `gpu_safety_validation.rs`, `ontology_constraints_gpu_test.rs`, `physics_parameter_flow_test.rs`, `ptx_validation_comprehensive.rs` | `3eaf3ffc7` |
| Resilience and telemetry | `core_runtime_test.rs`, `deadlock_recovery_test.rs`, `error_handling_tests.rs`, `network_resilience_tests.rs`, `telemetry_error_recovery_tests.rs`, `telemetry_integration_tests.rs`, `telemetry_performance_tests.rs`, `test_websocket_rate_limit.rs` | `3eaf3ffc7` |
| Ontology | `ontology_actor_integration_test.rs`, `ontology_smoke_test.rs`, `ontology_validation_test.rs` | `3eaf3ffc7` |
| Settings | `settings_path_fix_test.rs`, `settings_sync_test.rs`, `settings_validation_tests.rs`, `test_settings_save_simple.rs`, `test_duplicate_field_fix.rs` | `3eaf3ffc7` |
| Agents, voice, identifiers, suites | `mcp-integration-tests.rs`, `voice_agent_integration_test.rs`, `uuid_mapping_integration_test.rs`, `test_node_id_truncation_fix.rs`, `production_validation_suite.rs`, `run_validation_suite.rs`, `test_utils.rs` | `3eaf3ffc7` |
| Uncompiled ports, adapters, inference, pipeline, benchmark and demo code | `ports/`, `adapters/`, `inference/`, `integration/`, `benchmarks/`, `performance/`, `examples/` | BASE |
| Oxigraph fixture loader, ontology fixtures | `fixtures/data-model/seed/seed-oxigraph.rs`, `fixtures/ontology/test_ontologies.rs` | BASE |
| GPU placeholders that only panicked or asserted nothing | `gpu_stability_test.rs`; the tests of that kind in `analytics_correctness_test.rs`, `sssp_integration_test.rs` and `analytics_endpoints_test.rs` | BASE; the oracle suite in `crates/visionclaw-gpu/tests/` and `lifecycle_gpu_tests` check PageRank, DBSCAN and shortest paths |
| Checks of no product code | `test_wire_format.rs`, `constraints_validation.rs`, `qe_t5_shadow_modularity.rs`, `test_validation_fixes.rs`, `validation_fixes_test.rs`, `basic_ontology_test.rs`, `test_hostname_resolution.rs`, `ontology_api_test.rs` | BASE |

Worth writing afresh first: sync regression, ontology actor and physics parameter flow.

### Scripts (all at BASE)

| Job | Path under `scripts/` | Now |
|---|---|---|
| PTX and GPU checks | `build_ptx.sh`, `verify_ptx.sh`, `verify_ptx_compilation.sh`, `check_ptx_compilation.sh`, `compile_cuda.sh`, `run_gpu_tests.sh`, `run-gpu-test-suite.sh`, `check_physics_settings.sh` | `build.rs`, `scripts/gpu-physics-gate.sh` |
| Document front matter and links | `add-frontmatter.js`, `update-existing-frontmatter.js`, `validate-frontmatter.js`, `validate-markdown-links.js`, `validate_doc_links.sh` | `scripts/adr-index-gen.js`, `scripts/docs-linkcheck.sh` |
| Embedding batches | `batch-embed.js`, `batch-embed.mjs`, `batch-embed-targeted.mjs` | none in this repository |
| Benchmarks and charts | `benchmark.js`, `visualize-results.js`; `client/scripts/run-benchmarks.ts` | none |
| Task hooks, agent setup | `hooks/`, `aqe-setup.sh` | none |
| One-off migrations and packaging | `migrations/001_fix_ontology_schema.sql`, `init-vircadia-db.sql`, `assemble-blobs.sh`, `concatenate-pipeline.sh`, `generate_pipeline_context.sh`, `production-entrypoint.sh`, `verify-no-legacy.sh`, `verify-phase3-optimizations.sh`, `take-screenshot.js` | `scripts/production-startup.sh` for the entry point |

### Headset functions no scene calls (all at BASE)

Under `xr-client/rust/src/`. Most were one-line doors into Rust state that stays.

| Job | Function or signal | Now |
|---|---|---|
| Per-node position and colour signals, and the change filter behind them | `position_updated`, `node_visuals_updated`, `VisualsKey`, `ingest_frame` in `binary_protocol.rs` | the render store packs MultiMesh buffers |
| Node lookups | `get_node_ids`, `nodes_near`, `render_aabb`, `is_type_visible`, `highlight_flags_of`, `highlight_version` in `binary_protocol.rs`; `aabb_percentile` in `render_store.rs` | `node_ids_for_mask`, `nodes_near_masked`, `render_aabb_ids`, `highlight_level_of` |
| Attention heat switch and reading | `set_attention_heat`, `get_node_heat` in `binary_protocol.rs` | heat stays on; `RenderStore::set_heat_enabled` and `heat_of` |
| Agent liveness readings and status by hand | `last_agent_action_age_ms`, `agent_actions_total`, `apply_agent_state` in `binary_protocol.rs` | `agent_count`; agent state arrives as frames |
| Highest-centrality subset | `visible_subset` and `select_top_by_centrality` in `lod.rs` | the packer's budget |
| Placement band, cloud scale, gaze source and origin, attention target, microphone state, route query | `set_band` in `proxemics.rs`, `default_cloud_scale` in `cloud_frame.rs`, `last_origin` and `last_source_is_eye` in `gaze.rs`, `attention_tag` and `attention_node` in `avatar_state.rs`, `mic_enabled` in `pulse.rs`, `query_text` in `memory_route.rs` | the Rust types behind each class |
| Haptic signal | `haptic_pulse` in `interaction.rs` | `trigger_haptic_pulse` in the scene scripts |

### Hierarchy levels asked of the layout engine, 2026-12-25 (all at `76c9e54b6`)

| Job | Message | Now |
|---|---|---|
| Hierarchy levels of the whole graph, a list by position | `GetHierarchyLevels` and its reply `HierarchyLevels` in `src/actors/messages/physics_messages.rs`; handlers in `force_compute_actor.rs`, `physics_supervisor.rs` and `gpu_manager_actor.rs` under `src/actors/gpu/` | `levels_reply` in `src/handlers/api_handler/semantic_forces.rs`, from what the caller sees (ADR-2256) |

### Headset code nothing calls, 2026-12-24 (all at `b40706b0b`)

Under `xr-client/`. No script, scene, resource, Rust source or test named the GDScript rows.

| Job | Function, signal or constant | Now |
|---|---|---|
| Name search ranked by where the word stands | `search_labels` in `rust/src/binary_protocol.rs`, its index in `render_store.rs` | `find_named`, the search by voice (ADR-2262) |
| Agent ageing by the frames' own clock, and the counters behind it | `expire_stale_agents`, `server_clock_ms`, `agent_evidence_counters`, `freshness_counters` in `binary_protocol.rs` | `RenderStore` ages agents in `poll`; a silent one leaves (ADR-2266) |
| Test doors | `ingest_pose_bytes` in `presence.rs`, `held_render_priority` in `memory_route.rs` | `visionclaw_xr_presence::decode_room_frame`; the constant in `graph_scene.gd` |
| Voice between people: moving, muting and counting tracks, and a level signal that was never sent | `update_track_position`, `set_track_muted`, `track_count`, `voice_activity` in `webrtc_audio.rs` | nothing: deferred (ADR-2160); `SpatialAudio` stays in Rust |
| Avatar setters | `set_verified`, `set_activity_done`, `is_work_layer`, `task_caption` in `agent_avatar.gd` | `set_avatar_identity`, `set_display_state` |
| Readings and requests | `burst_count` in `agent_effects.gd`; `http_requests`, `send_unpin` in `backend_connection.gd`; `clear_conn` in `highlight_writer.gd`; `swatches` in `hud_batching.gd`; `placement_root`, `hovered_row` in `memory_cloud_layer.gd`; `has_fallen_back`, `container_bounds`, `container_app_mode` in `native_container_shim.gd`; `plane_count` in `plane_manager.gd` | nothing asked |
| Pins held by a connection | `_pinned`, `pinned_ids`, `release_pins` in `backend_connection.gd` | nothing recorded a pin there; the server frees a released node (ADR-2172 F3) |
| A draw call for each hand and ray | `make_aim_ray`, `_ensure_controller_rays` in `graph_scene.gd`; `_make_mesh` in `hand_input.gd` | `held_view.gd` |
| Meshes and materials of each person and agent (removed 2026-12-24 with ADR-2268) | `frame_mesh`, `triangle_count` in `agent_role.gd`; the `CoreBillboard` quad in `AgentAvatar.tscn`, which never faced the viewer; `_apply_look` in `avatar.gd` | `crowd_view.gd`, from `AgentRole.struts` and one mesh each for head, body and hand; the core itself at 15 m and more |
| Titles of nodes chosen in script (removed 2026-12-24) | `nodes_near_masked`, `rank_labels` in `binary_protocol.rs`; `select`, `interleave`, `rect_of`, `rect_at`, `stand_off` in `label_budget.gd`; `_ranked_rows`, `_title_rect`, `_name_rects` in `graph_scene.gd` | `rust/src/title_pick.rs`, same choice |
| Shapes with a draw of their own (removed 2026-12-25 with ADR-2268) | `head_mesh`, `body_mesh` in `person_look.gd`; `hoops`, `hoop_mesh`, `far_hoops` in `agent_role.gd`; `person_far`, `agent_frame_far`, `agent_frame_far_faded`, `memory_ring` shaders | `near_mesh`; `struts`, which holds the hoops; `person`, `person_hand`, `agent_frame`, `memory_bead` |
| Signals nobody heard | `cloud_loaded`, `cloud_cleared` in `memory_cloud_layer.gd`; `agent_selected` in `graph_scene.gd`; `tier_applied` in `eye_candy.gd` | `status_changed` for the cloud |

A hand-written writer (`src/actors/presence_actor.rs`) and reader (`rust/src/presence.rs`) of the
`0x43` room frame went at the same time: one codec, `room_frame.rs` in the presence crate.

### Messages to the layout engine nobody sent, 2026-12-25 (all at `76c9e54b6`)

| Job | Message | Now |
|---|---|---|
| Write new positions of all nodes to the running engine | `UploadPositions` in `src/actors/messages/physics_messages.rs`, its handler in `src/actors/gpu/force_compute_actor.rs` | `ResetPositions`, pins and holds, or a new graph |
| The same as one list, without a handler | `UpdateGPUPositions` in `physics_messages.rs` | as above |

Caches, reports, test accounts, two unused images and `scripts/https-bridge/` were also
removed; nothing in them is worth mining. The localhost TLS key in that folder stays in
history and must not be reused.

## Consequences

- The tree is smaller and a test file or feature folder means what its name says.
- Some server and client rows are deleted by the revamp branches that replaced them, not by
  the branch that adds this record. Until those merge, their files are still in the tree.
- History is not rewritten, so clones do not shrink.

### Headset menus, 2026-12-24 (ADR-2270)

`git show b91cd6a91:<path>` has all of these.

| Feature | Where | Now |
|---|---|---|
| List of pins, "Unpin All (0)" | `xr-client/scripts/hud.gd` `_build_pins_page`, `graph_scene.gd` `_unpin_all` | nothing had filled the list since a released node rejoins the physics (ADR-2169). Pin and Unpin are in the node's menu; undoing everybody's pins is not offered |
| MTP, motion-to-photon time | `hud.gd` `set_mtp_ms` | nothing; no code ever measured it |
| Pulsing lamp for open cases, "ACSP: 0 open" | `hud.gd` | the count on the Agents tab and the cases first in its list |
| Frame rate in the header | `hud.gd` | Settings › About |
| Ring of names round a node | `radial_menu.gd`, `radial_backdrop.gd` | fixed places round the node, and lists |
| Gallery of the old pages | `xr-client/tests/visual/hud_gallery.gd` | `tests/visual/menu_capture.gd` |

### Four copies of the second press, 2026-12-25

`git show 893bd95ce:<path>` has them.

| Feature | Where | Now |
|---|---|---|
| The rule of the second press, four times | `_press_decision` in `xr-client/scripts/hud_decisions.gd`, `_second_press` in `hud.gd` and `radial_menu.gd`, `_twice` in `connection_panel.gd` | `xr-client/scripts/second_press.gd` |

### Agent doors that led nowhere, 2026-12-25

`git show 0554853f3:<path>` has them: the last commit on main that does.

| Feature | Where | Now |
|---|---|---|
| `POST /api/visualization/swarm/initialize`, which answered "Swarm initialization started" and did nothing; nothing in this repository or agentbox called it | `initialize_swarm_visualization` in `src/handlers/bots_visualization_handler.rs` | `POST /api/bots/initialize-swarm`, which creates the task |
| The Management API's status (`GET /v1/status`), a message that nobody sent. Its reader could not parse agentbox's real reply, whose uptime is a fraction and which has no pid | `GetSystemStatus`, `SystemStatusInfo` in `src/actors/task_orchestrator_actor.rs`; `get_system_status`, `SystemStatus` in `src/services/management_api_client.rs` | nothing |
| Two agent panels that were exported and mounted nowhere, and the feed only the second one read | `SystemHealthPanel.tsx`, `AgentTelemetryStream.tsx` in `client/src/features/bots/components/`; `client/src/features/bots/hooks/useAgentActionFeed.ts` | `SwarmObservabilityPanel` and `ActivityLogPanel` |

### Spoken work for agents without a confirmation, 2026-12-25 (ADR-2262, decision 15)

`git show 0cd165997:<path>` has all of these.

| Feature | Where | Now |
|---|---|---|
| Starting an agent, or handing the swarm a task, from a recording | `src/services/speech_service.rs`, the arms `SpawnAgent` and `ExecuteTask`; `call_swarm_init` and `call_task_orchestrate` in `src/utils/mcp_connection.rs` | `task_propose` and `task_confirm`, or the panel |
| A spoken command to the selected agent, with a question back when it was unclear | `process_governed_voice` and `process_voice_intent` in `src/handlers/speech_socket_handler.rs` | the same |
| A spoken change of settings through the settings assistant | `src/actors/voice_interface_actor.rs` | the command box of the Control Center |

Three modules had no other caller. The owner: "yes, delete the three unused voice modules". The last commit that had
them is `9d36bc354`, so `git show 9d36bc354:src/services/<file>` has each.

| Module | What it did | Went with it |
|---|---|---|
| `voice_intent_client.rs` | signed a spoken command as an action request (kind 31402) and posted it to the agent runtime's `/v1/voice-intent` | `VOICE_INTENT_URL`, `MANAGEMENT_URL` and their `AGENTBOX_` names; `tests/voice_intent_roundtrip.rs`; the agent bound to push to talk in `audio_router.rs`; canary `CANARY-VC-COM15-PTT` |
| `voice_clarification.rs` | held an unclear command and asked back | `VISIONCLAW_VOICE_CONFIDENCE_THRESHOLD`; the pending question in `voice_context_manager.rs`; canary `CANARY-VC-V3-REPAIR` |
| `jev_voice.rs` | had Jev judge whether a command was clear | `VISIONCLAW_JEV_VOICE_INTENT` (VC-35-S1-01) |

To get one back: `git checkout 9d36bc354 -- src/services/<file>`, its line in `src/services/mod.rs` and its field in
`AppState`. It then needs the confirmation of ADR-2262, decision 11, before it may give an agent work. An environment
that still has these variables is accepted, and they are not read. `is_canonical_did` is in `src/uri/mod.rs` now.

## Verification

At `verified_commit`: `cargo test --workspace` passed 4,686 tests with none failing; the
client's type check, 2,160 tests and production build passed. An import walk from
`app/main.tsx` on main and on every open revamp branch reached none of the deleted client
files. Every commit and path above was resolved with `git cat-file -e`.

### Desktop materials, 2026-12-25 (all at `963349ad4`)

| What it was | Where | Now |
|---|---|---|
| Glow and opacity by quality, age and authority, in a fixed blue or violet | `createTslGemMaterial`, `createTslCrystalOrbMaterial` in `client/src/rendering/materials/`; `computeRecency` in `GemNodes.tsx` | `nodeGlow.ts` (ADR-2273) |
| Transmission, clearcoat, clearcoat roughness and iridescence of gems | `client/src/features/control-center/registry/groups/look.ts`, applied in `GemNodes.tsx` | nothing; no node has a physical material |
| Bioluminescent Intensity, Nucleus Glow, Breathing Speed and Breathing Amplitude of agents | `registry/groups/agents.ts`, computed in `GemNodes.tsx` | nothing; agents glow by their status |
| Pulse Strength | `registry/groups/atmosphere.ts`, computed in `GemNodes.tsx` | Gem Pulse |

### Desktop settings, 2026-12-26 (at `633141b24`)

| What it was | Where | Now |
|---|---|---|
| Label Layout Cadence (`visualisation.rendering.labelLayoutEvery`) | `registry/groups/labels.ts`; its reader left with the label budget (`bbd3b5e42`) | nothing; the label budget of ADR-2186 paces itself |
| `NostrLoginScreen.css` | `client/src/components/` | nothing; its screen had already gone, the card is `SignInCard` |
| Passkeys: registration with a user name, sign-in, the Nostr key derived from the passkey (WebAuthn PRF), the key backup file | `client/src/services/passkeyService.ts`, `client/src/components/OnboardingWizard.tsx`; the server side (`src/idp/`) had left with `5b8fc5797` | nothing answers `/idp`. The signing extension, or one's own key (`SignInCard`). To bring it back, a server for `/idp/passkey/*` comes first. Who registered with a passkey that has PRF was given no copy of the key; it follows from the passkey and the constants in that file |
| Reading a passkey's key back from the tab's storage, and a second copy of it as hex in the module (`restorePasskeySession`, `hasPasskeySession`, `setLocalKey`, `clearLocalKey`) | `client/src/services/nostrAuthService.ts`, last in `9dd1fb8e8` | nothing wrote such a key any more, and the four were called by tests only, or found nothing. An entered key lives in the memory of the page (`loginWithKey`, formerly `loginWithPasskey`); after a reload it is entered again |
| Pods, from the browser: agents' memory with its access rules, the public Type Index (offer and find views and agents), stored preferences, ontology contributions and proposals, connecting to another's pod, reading Turtle, deleting a view, `createPod` (`initPod` makes the pod), being told of changed views | `client/src/services/solidPod/agentMemory.ts`, `typeIndex.ts`, `wacManager.ts`, `client/src/services/SolidGraphViewService.ts` and their methods in `SolidPodService.ts`, last in `23bbb7b6a` | nothing called them. Graph views, the pod browser and the editor stay. Whoever brings one back runs it through `inOwnPod`, so that a second step cannot land with the next person |
| Defaults and types of visual settings that nothing read, 49 defaults and 87 declared fields: metal and glow terms of the old materials, the rings of ontology nodes, moving edges and selection edges, motion blur, badges on labels, the hologram group; most fields of the browser's own XR; ambient glow | `client/src/api/settings/defaults.ts`, `client/src/features/settings/config/settings.ts`, last in `144d9708f` | nothing. Values a server or browser has stored stay as they are (a stored `hologram` group is no longer read, so an export leaves it out), and the conversions of ADR-2272 still read theirs (`visualConversions.json`) |
| Settings types for RAGFlow, OpenAI, Whisper and Vircadia in the browser | `settings.ts`, last in `144d9708f` | nothing in the browser read them; the server's own settings are not touched |
| Edge colour of knowledge, ontology and agent mode (`visualisation.graphTypeVisuals.{knowledgeGraph,ontology,agent}.edgeColor`) | `registry/groups/look.ts`, `GraphManager.tsx`, last in `09e4f7902` | nothing; the colours per relationship type covered it since they are written for every edge (`useEdgeBufferComputation.ts`) |
| Node Color of agents (`visualisation.graphs.visionclaw.nodes.baseColor`), and the swarm tint | `registry/groups/agents.ts`, `client/src/features/bots/components/BotsShared.tsx`, last in `09e4f7902` | the colour per kind of agent (`bots/agentColours.ts`); no marker, nameplate or trail read the base colour |
| "Delete pod" with its dialog, and "Delete" for a file in the pod browser (`deletePod`, `handleDelete`) | `client/src/features/solid/components/PodSettings.tsx`, `PodBrowser.tsx`, `hooks/useSolidPod.ts`, last in `668755f40` | nothing: the server cannot delete a whole pod, and the second only asked and did nothing (ADR-2274) |
| Constraints sent by a validation of the ontology, with their merge modes, the orchestrator's copy of the constraint sets and its groups (`ApplyOntologyConstraints`, `ConstraintMergeMode`, `SetConstraintGroupActive`, `UploadConstraintsToGPU`), and the translator of a reasoning report (`OntologyConstraintTranslator`) | `src/actors/ontology_actor.rs`, `src/actors/physics_orchestrator_actor.rs`, `src/physics/ontology_constraints.rs`, last in `668755f40` | the axioms of a sync (`ApplyMaterializedAxioms`, `ontology_constraint_mapper.rs`); the ones sent by a validation named no node (ADR-2192) |
| The route that computed shortest paths and answered none (`POST /api/analytics/sssp/compute`), with its message through the graph and GPU supervisors (`ComputeShortestPaths`, `PathfindingResult`) | `src/handlers/api_handler/analytics/sssp_handlers.rs`, `src/actors/graph_state_actor.rs`, `src/actors/gpu/gpu_manager_actor.rs`, `crates/visionclaw-domain/src/ports/gpu_semantic_analyzer.rs`, last in `6d50b2201` | `POST /api/analytics/pathfinding/sssp`; the old address answers 410 (ADR-2247) |
| Settings of a user in a YAML file each (`UserSettings`, `/app/user_settings`), which nothing read | `src/models/user_settings.rs`, last in `668755f40` | the caller's own layer of the settings store (`sqlite_settings_repository.rs`) |
| Pins kept by the graph worker (`pinnedNodeIds`, `pinNode`, `unpinNode`), which nothing set | `client/src/features/graph/workers/`, last in `668755f40` | pins are the server's (`client/src/features/graph/pins/pinStore.ts`, ADR-2169) |
| The actor for constraints as a set of the domain's own kinds (`ConstraintActor`: `ClearConstraints`, `GetConstraintStatistics`), and the sending of the constraint settings to it | `src/actors/gpu/constraint_actor.rs`, `src/actors/gpu/physics_supervisor.rs`, `src/settings/api/settings_routes.rs`, last in `7f1dc6b4a` | nothing else reached it, and it refused the settings, which are detail levels and hold no constraint. `ForceComputeActor` writes the constraints (ADR-2173). Detail levels for constraints were never built; `/api/settings/constraints` keeps the values |
| Reading the constraint set back as a `ConstraintSet` (`GET /api/analytics/constraints`, `GET /api/constraints/list`, `GetConstraints`, the client's `getConstraints` and `updateConstraints`) | `src/handlers/api_handler/analytics/params_handlers.rs`, `src/handlers/constraints_handler.rs`, `src/actors/gpu/force_compute_actor.rs`, `client/src/api/analyticsApi.ts`, last in `0c10266fd` | nothing: the force actor refused the question every time and both routes answered an empty set as success. They answer 410; `POST /api/analytics/constraints` answers what the engine said |
| `POST /api/constraints/define` | `src/handlers/constraints_handler.rs`, last in `0c10266fd` | `POST /api/analytics/constraints`; the old address answers 410. It sent the engine a shape it always refused and answered that the constraints were defined |
| `POST /api/constraints/apply` and `/remove` | `src/handlers/constraints_handler.rs`, last in `0c10266fd` | nothing: both answered that the constraints were recorded and recorded none. They answer 410; `POST /api/analytics/constraints` writes the set |
| The four-part constraint settings type (`ConstraintSystem`), which only `/api/constraints/define` read | `crates/visionclaw-domain/src/types/physics_config.rs`, `src/bin/generate_types.rs`, last in `0c10266fd` | nothing; `LegacyConstraintData` stays for `/api/constraints/validate` |
| The compute mask of the force pass, which nothing armed (`set_compute_mask`, `clear_compute_mask`, `build_compute_mask_with_neighbors`) | `src/utils/unified_gpu_compute/`, `crates/visionclaw-gpu/src/hardening.rs`, last in `0c10266fd` | every node is stepped. The kernel's two parameters stay and are given null and 0 |
| A second production image and its files (the `production` stage of `Dockerfile.unified`, `scripts/prod-entrypoint.sh`, `supervisord.production.conf`, `nginx.conf`) | the repository root and `scripts/`, last in `0c10266fd` | `Dockerfile.production`; no compose file built the other |
| The production image's own compile of the kernels (the `cuda-ptx` stage, `REBUILD_PTX`), and the stand-in PTX of a build without `nvcc` (`PtxProvenance`, `load_precompiled_ptx`, `DOCKER_ENV`) | `Dockerfile.production`, `crates/visionclaw-gpu/build.rs`, `ptx_loader.rs`, `ptx_policy.rs`, last in `0c10266fd` | `build.rs` compiles every kernel or stops, and the image ships what it compiled (ADR-2030) |

### Ontology screens nothing mounted, 2026-12-28

`git show 0c10266fd:<path>` has all of these.

| What it was | Where | Now |
|---|---|---|
| The list of ontology proposals with its gate chips and its consequence chip and panel (ADR-2147), its drafts kept per person, the store's create, update, submit, withdraw and delete, and the setting Show Gate Chips (`provenance.showGateChips`) | `client/src/features/ontology/components/OntologyProposalList.tsx`, `hooks/useOntologyStore.ts` | nothing mounted the list, and the server serves no `/ontology/proposals`, so none of it could have worked. `vault propose` puts the gates and `consequences` on the kind-31402 proposal (ADR-2116). A screen for them starts from what the forum is sent, not from this |
| Reader of the pod's ontology (JSON-LD and Turtle of one generation, cached) | `client/src/features/ontology/services/jss/` | nothing in the client reads the pod's copy; the classes and properties on screen come from `/api/ontology/*`. The server still pulls into the pod (ADR-2106) |


### Declared settings fields nothing read, 2026-12-28

`git show 0c10266fd:<path>` has all of these. Stored values are untouched.

| What it was | Where | Now |
|---|---|---|
| Types for Perplexity, dashboard and performance settings; physics fields that are no field of the server's struct and had no reader (`attractionK`, `collisionRadius`, `repulsionCutoff`, `featureFlags`, `computeMode`, the boundary, warm-up and SSSP terms among them); node filter's `maxConnections`, `nodeTypes`, `searchQuery`; all of Pocket TTS but the default voice and speed | `client/src/features/settings/config/settings.ts` | nothing read them. The server's own structs and `api/settings/types.ts`, which mirrors them, are not touched |
| Store actions `updateWarmupSettings` and `updateComputeMode` | `client/src/store/settings/physicsSlice.ts`, `coreSlice.ts` | nothing called them |

### Desktop text-to-speech controls, 2026-12-28

`git show f516cf150:<path>` has them.

| What it was | Where | Now |
|---|---|---|
| Voice and Speech Speed (`pocketTts.defaultVoice`, `pocketTts.defaultSpeed`), stored in the browser only and read by nothing | `client/src/features/control-center/registry/groups/intelligence.ts`, `PocketTtsSettings` in `features/settings/config/settings.ts` | nothing; the owner's decision. Stored values are dropped on load. The server keeps its own `default_voice`. A working version needs a server setting, shared by everybody, and a speech service that honours speed: today `speech_service.rs` sends `"speed": 1.0` whatever is set |

### Settings codec, 2026-12-28 (at `0c10266fd`)

| What it was | Where | Now |
|---|---|---|
| Binary codec for settings updates, with path ids, delta encoding and compression (`BinarySettingsProtocol`, `BinaryMessage`, `BinaryValue`, `PathRegistry`) | `crates/visionclaw-protocol/src/protocols/binary_settings_protocol.rs` | nothing used it; settings travel as JSON over the REST routes |

### Server, 2026-12-28 (all at `0c10266fd`)

| What it was | Where | Now |
|---|---|---|
| The relay socket `/ws/mcp-relay`, which passed text to an orchestrator at `ORCHESTRATOR_WS_URL`; no client connected to it (withdrawn by the owner on 2026-12-28) | `src/handlers/mcp_relay_handler.rs`, its `ws_upgrade::SOCKET_ROUTES` entry and its `nginx` location | the address answers 410 `feature_withdrawn` and upgrades nobody (`retired_handler.rs`) |
| `GET /api/graph/auto-balance-notifications`, which always answered an empty list | `handlers/api_handler/graph/mod.rs`, the query, handler and port method under it, `AutoBalanceNotification` | nothing: no notice is produced |
| The GitHub pull request client of the sync module, with no caller | `services/github/pr.rs` and its request types | `services/github_pr_service.rs` |
| The MCP client the agent monitor was handed and never used | `ClaudeFlowClient` and `ConnectorError` in `visionclaw-domain` `types/claude_flow.rs` | the monitor polls the Management API; the MCP roster is `services/bots_client.rs` |
| The cloud route of typed decisions and its override (owner decision, 2026-12-28) | `TYPESAFE_API_KEY` step and `VISIONCLAW_JEV_ALLOW_CLOUD` in `crates/visionclaw-jev/src/config.rs` | a backend declared local, ADR-2148 |
| The multi-MCP socket `/api/multi-mcp/ws`, its discovery loop and the network resilience library only it used; no client connected and it never fed the graph or `/api/bots/data` (withdrawn by the owner on 2026-12-28; present at `bd8cb14d5`) | `handlers/multi_mcp_websocket_handler.rs`, `services/multi_mcp_agent_discovery.rs`, `utils/network/`, the swarm status and server info queries of `utils/mcp_tcp_client.rs`, `RUV_SWARM_HOST`/`PORT`, `DAA_HOST`/`PORT` | the address answers 410 to a signed-in caller; `BotsClient` is the MCP roster |

### A validation rule that could not fire, 2026-12-28

`git show 0c10266fd:crates/vault/src/validate.rs` has it.

| Feature | Where | Now |
|---|---|---|
| `MISSING_LABEL`, "no label or title" | `crates/vault/src/validate.rs` | nothing: the label falls back to the title and the title to the file name, so it was never empty. A header without a `title` is `MISSING_REQUIRED_KEY` |

### A second way to materialise inferred edges, 2026-12-28

`git show 9a3be2e81:src/services/inferred_edge_materialiser.rs` has it.

| Feature | Where | Now |
|---|---|---|
| `materialise` with its opt-in switch (`InferredMaterialisationConfig`, off by default), called by its own tests only | `src/services/inferred_edge_materialiser.rs` | the corpus sync selects the pairs with `select_inferred_edges` and builds the edges itself (`select_inferred_edges_for_sync`); no switch governs it |

### Voice conversation context, 2026-12-28 (at `32eec5b97`)

| What it was | Where | Now |
|---|---|---|
| A second entry for a typed or spoken command that kept the conversation (`process_voice_command`), the readers of what it kept (`get_conversation_context`, `session_needs_follow_up`), and the per-session context behind them: turns, pending operations and follow-ups (`VoiceContextManager`) | `src/services/speech_service.rs`, `src/services/voice_context_manager.rs` | nothing called them, so nothing was ever kept. Spoken commands are read where the recogniser's text arrives (`SpeechService`, `is_voice_command` then `execute_voice_command`). A conversation that spans turns starts again from that place, with the speaker's identity on every turn |

### Proposal and case expiry, 2026-12-28 (at `9a9f5c361`)

The owner dropped expiries "for now", so this may be wanted back.

| What it was | Where | Now |
|---|---|---|
| The 14-day limit on an open case (`OPEN_CASE_TTL`), its sweep at boot and in the cycle (`expire_stale_pending`, `expire_if_pending` outside tests) and its receipts | `src/actors/elevation_actor.rs`, `src/actors/decision_elevation_actor.rs`, `src/actors/case_application.rs`, `src/adapters/sqlite_enrichment_repository/lifecycle.rs` | no case is closed for its age; rows already `expired` keep their status (ADR-2101, ADR-2233) |
| The expiry stamp on a new proposal (`STALE_AFTER_DAYS`, 14) | `crates/vault-core/src/proposal.rs`, `crates/vault/src/propose.rs` | `stale_after` is optional and written by nothing; the check of it stays for proposals already signed with one |
