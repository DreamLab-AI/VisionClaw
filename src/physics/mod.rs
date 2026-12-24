//! Constraints that the ontology puts on the layout.
//!
//! OWL axioms become the constraints that the GPU force step applies:
//! `ontology_constraint_mapper` maps the axioms of the corpus,
//! `ontology_constraints` translates a reasoning report.

pub mod ontology_constraint_mapper;
pub mod ontology_constraints;

// The Phase 5 (ADR-01 D5) `LayoutEngine` trait + five engine implementations
// (formerly `engines/`, feature-gated behind `physics-v2`) were removed —
// closeout 2026-07-03: the rewrite never left stub `step()` bodies and was
// never on the production path. Legacy dispatch via
// `src/layout/engines.rs::compute_layout` remains the (only) production path.

pub use ontology_constraint_mapper::{map_axioms_to_constraints, LiveKernelKind};
pub use ontology_constraints::{
    OWLAxiom, OWLAxiomType, OntologyConstraintTranslator, OntologyInference,
    OntologyReasoningReport,
};

pub use visionclaw_domain::models::constraints::{
    AdvancedParams, Constraint, ConstraintKind, ConstraintSet,
};
pub use visionclaw_domain::models::graph::GraphData;
pub use visionclaw_domain::models::metadata::Metadata;
pub use visionclaw_domain::models::node::Node;
