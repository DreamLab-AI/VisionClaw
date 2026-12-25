// ADR-110 — ACSP producer: agentic actors project control panels into the
// forum governance page and receive human decisions (kinds 31400-31405).
pub mod acsp;
pub mod agent_visualization_processor;
pub mod agent_visualization_protocol;
pub mod audio_router;
pub mod bots_client;
pub mod chain_payments;
pub mod corpus_history;
pub mod corpus_source;
// ADR-2022 P1 — conformance to the estate temporal contract (ontomark vectors).
pub mod file_service;
pub mod forum_result;
pub mod forum_task;
pub mod github;
pub mod github_sync_service;
pub mod graph_serialization;
pub mod headset_signer;
pub mod integration_config;
pub mod management_api_client;
pub mod markdown_mirror;
pub mod multi_mcp_agent_discovery;
pub mod natural_language_query_service;
pub mod nostr_service;
pub mod session_keys;
pub mod share_contents;
pub mod signed_decision;
pub mod vault_apply;
pub(crate) mod vault_files;
pub mod vault_verify;
// ADR-2064: wired into `src/bin/load_ontology.rs` so the real corpus ingest
// path runs horned-owl extraction over classes' `markdown_content` after
// `OntologyParser`/`save_ontology` persist them — this module previously
// existed but was never declared here, so it was dead code.
pub mod node_sight;
pub mod one_shot;
pub mod owl_extractor_service;
pub mod owl_validator;
pub mod page_claims;
pub mod page_parser;
pub mod parsers;
pub mod perplexity_service;
pub mod ragflow_service;
pub mod respelt_keys;
pub mod role_store;
pub mod room_admission;
#[cfg(feature = "solid-pod-embed")]
pub mod root_access_rule;
pub mod schema_service;
pub mod semantic_analyzer;
pub mod semantic_pathfinding_service;
// COM-15 / V1 / D6 / M5 (PRD-023 WP-5): the governed voice loop's consumer —
// signs a kind-31402 targeted at the selected agent's did:nostr and POSTs it to
// the agentbox `/v1/voice-intent` producer (ADR-037 D7).
pub mod voice_intent_client;
pub mod voice_task;
// V3 (PRD-023 WP-10): the conversational-grounding confidence gate that holds a
// low-confidence / under-specified spoken command for a clarification turn
// instead of dispatching it.
pub mod community_labels;
pub mod inferred_edge_materialiser;
pub mod node_analytics;
#[cfg(feature = "solid-pod-embed")]
pub mod ontology_checkpoint;
pub mod ontology_class_index;
#[cfg(feature = "solid-pod-embed")]
pub mod ontology_generation;
pub mod ontology_pull;
pub mod ontology_query_service;
pub mod ontology_view_reasoner;
pub mod ontology_visibility;
pub mod pathfinding;
pub mod semantic_type_registry;
pub mod speech_recogniser;
pub mod speech_service;
mod speech_upload;
pub mod spoken_reply;
pub mod standing;
pub mod voice_authority;
pub mod voice_clarification;
pub mod voice_context_manager;
// W-E transaction spine (ADR-049 / DDD-020): idempotency store, write-ahead
// intent log, deterministic receipt builder. Pure/in-memory, store-agnostic.
pub mod ontology_conflict_gate;
pub mod proposal_spine;
// T3 (W-C/W-D, ADR-049): pure portable-reification provenance quad builders +
// bi-temporal projection. Executed inside the spine's single commit transaction.
pub mod provenance_writer;
// W-B (PRD-022 / ADR-048): decision-layer vocabulary, URN minting, quad + SPARQL
// builders, bounded traversal, and the governed DecisionService write door.
pub mod decision_service;
// ADR-050 — decision elevation (the inverse corpus path): pure page draft/parse,
// significance predicate, and the fire-and-forget sink the write door calls.
pub mod decision_elevation;
pub mod github_pr_service;
pub mod nostr_bridge;
// PRD-008 §5.3 — Schnorr identity verifier for the XR presence handshake
pub mod nostr_identity_verifier;

// RES-a: sprint-wide live-traffic observer + KG-backend watchdog (ADR-130 D3)
pub mod liveness_harness;

// FR5.2 (EXP-AC-005): declared-intent ↔ recorded-act matching for the trace.
pub mod intent_match;
pub mod jev_nlq;
pub mod jev_voice;
// REC-4: four-KPI compute engine (Augmentation Ratio, Trust Variance) with
// SQLite snapshots + lineage; ADR-043 resurrected per ADR-130 Decision 5.
pub mod kpi_compute;

// RES-a / WP-11 AC3: Nostr-relay tap so Nostr-only repositories (nostr-rust-forum,
// solid-pod-rs) can fire canaries they cannot POST over HTTP (ADR-130 D3).
pub mod canary_nostr_tap;

// REC-2 / D3: broker case-queue WebSocket events (broker:new_case /
// broker:case_decided) over the multiplexed graph socket (ADR-130 D2).
pub mod broker_events;

// REC-10 (PRD-023 WP-12): Insight Ingestion Loop v1 — the five-stage loop trace
// (propose → queue → decide → merge → amplification[planned]) with per-stage
// timestamps so Mesh Velocity is computable.
pub mod insight_loop;

// REC-11 (PRD-023 WP-12): the data-moat unified provenance trace — a query layer
// joining agent-events/hook-trajectory + broker decisions (+ pod git-marks when a
// --features git pod supplies them) on the did:nostr attribution (ADR-130).
pub mod provenance_trace;

// JSON-LD validator (Data Sprint Phase D-2). Pure markdown + JSON-LD
// validation; does NOT depend on the persistence-oxigraph feature.
pub mod jsonld_validator;

// Re-export semantic type registry types for convenience
pub use semantic_type_registry::{
    DynamicForceConfigGPU, RelationshipForceConfig, SemanticTypeRegistry, SEMANTIC_TYPE_REGISTRY,
};

pub mod data_reconciliation;

// Live memory cloud over the RuVector sidecar (`/api/memory-cloud*`).
pub mod jev_ingest;
pub mod memory_cloud_service;
pub mod withheld_pages;
