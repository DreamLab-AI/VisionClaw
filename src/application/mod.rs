// src/application/mod.rs
//! Application layer: the CQRS queries and directives that handlers use for the graph and
//! ontology domains.
//!
//! Handlers here reach storage and actors only through ports. Settings, physics parameters and
//! knowledge-graph edits have no query or directive types: those handlers use the repository or
//! the actor directly.

pub mod graph;
pub mod ontology;

// Re-export ontology domain
pub use ontology::{
    AddAxiom, AddAxiomHandler, AddOwlClass, AddOwlClassHandler, AddOwlProperty,
    AddOwlPropertyHandler, GetClassAxioms, GetClassAxiomsHandler, GetInferenceResults,
    GetInferenceResultsHandler, GetOntologyMetrics, GetOntologyMetricsHandler, GetOwlClass,
    GetOwlClassHandler, GetOwlProperty, GetOwlPropertyHandler, ListOwlClasses,
    ListOwlClassesHandler, ListOwlProperties, ListOwlPropertiesHandler, LoadOntologyGraph,
    LoadOntologyGraphHandler, QueryOntology, QueryOntologyHandler, RemoveAxiom, RemoveAxiomHandler,
    RemoveOwlClass, RemoveOwlClassHandler, SaveOntologyGraph, SaveOntologyGraphHandler,
    StoreInferenceResults, StoreInferenceResultsHandler, UpdateOwlClass, UpdateOwlClassHandler,
    UpdateOwlProperty, UpdateOwlPropertyHandler, ValidateOntology, ValidateOntologyHandler,
};

// Re-export graph domain
pub use graph::{
    ComputeShortestPaths, ComputeShortestPathsHandler, GetAutoBalanceNotifications,
    GetAutoBalanceNotificationsHandler, GetConstraints, GetConstraintsHandler,
    GetEquilibriumStatus, GetEquilibriumStatusHandler, GetGraphData, GetGraphDataHandler,
    GetNodeMap, GetNodeMapHandler, GetPhysicsState, GetPhysicsStateHandler,
};

// ADR-2066: the Phase 7 `InferenceService` (formerly `inference_service`) was
// never constructed anywhere — dead code alongside `src/handlers/inference_handler.rs`
// and `src/events/inference_triggers.rs`. Removed.
