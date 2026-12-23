//! VisionClaw Ontology Crate (ADR-090 Phase A4)
//!
//! Ontology subsystem: JSON-LD and OWL validation, and supporting services. Reasoning is the
//! Whelk engine in `visionclaw-adapters`.
//!
//! ## DAG position
//! `contracts → domain → adapters → ontology`
//!
//! ## What lives here (Phase A4 extraction)
//! - `validation` — actor-state validation helpers
//! - `types`      — ontology MCP tool surface types
//! - `services`   — json-ld ingest pipeline, json-ld validator, OWL validator
//!   service, ontology content analyser, ontology parser
//! - `utils`      — local copy of time utilities (chrono wrappers)
//!
//! ## What stays in webxr (needs actors / GPU / config)
//! - `services::ontology_query_service`     — needs WhelkInferenceEngine (adapters) + schema_service
//! - `services::ontology_mutation_service`  — needs file_service, github_pr_service
//! - `services::schema_service`             — needs crate::models (not in domain yet)

pub mod open_world;
pub mod services;
pub mod types;
pub mod utils;
pub mod validation;
