//! Fenced derived-ontology write surface (WS-9).
//!
//! `POST /api/ontology/derived` accepts a list of quads `{graph, s, p, o}` and
//! writes them into the derived named graphs **`urn:ngm:graph:ontology:summary`**
//! and **`urn:ngm:graph:ontology:observed`** only. Any quad targeting
//! `:assert` or `:inferred` is rejected with HTTP 400 — the **fence**.
//!
//! Defence-in-depth: the fence is enforced at BOTH layers —
//!   1. here, an early 400 before any Oxigraph call, and
//!   2. in [`OxigraphOntologyRepository::append_derived_quads`], which re-checks
//!      `DERIVED_FENCE` so a future direct caller of the repo method cannot
//!      bypass the handler.
//!
//! Scope is `/ontology/derived` (NOT `/ontology`), so it does not collide with
//! the single `/ontology` scope in `ontology_handler::config`. It is mounted at
//! the `/api` level via `main.rs`, and gated `RequireAuth::power_user()` —
//! mirroring the privileged ontology scope (`ontology_handler.rs:917-918`).

use actix_web::{web, HttpResponse};
use log::warn;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;

use crate::adapters::oxigraph_ontology_repository::DerivedQuad as SummaryQuad;
use crate::adapters::OxigraphOntologyRepository;
use crate::handlers::graph_access::caller_hidden_classes;
use crate::middleware::RequireAuth;
use crate::services::ontology_visibility::HiddenClasses;
use crate::settings::auth_extractor::{AuthenticatedUser, OptionalAuth};
use crate::AppState;

/// Forbidden graphs — mirrored locally for the early 400. Must match
/// `DERIVED_FENCE` in `oxigraph_ontology_repository.rs`.
const FORBIDDEN_GRAPHS: [&str; 2] = [
    "urn:ngm:graph:ontology:assert",
    "urn:ngm:graph:ontology:inferred",
];

/// Predicates only the decide path writes into `:summary`: the decision
/// provenance of a write-back (its outcome, its approver's label, its
/// no-human-signer mark, the activity that generated it and the owner DID it
/// is attributed to) and the regeneration marker. A caller of this route may
/// not write them, so no decision, approver, activity or owner can be
/// asserted here without a decision behind it (since
/// 2026-12-21; the activity and owner predicates were added
/// afterwards).
pub(crate) const RESERVED_PREDICATES: [&str; 6] = [
    crate::handlers::enrichment_proposals_handler::P_ENRICHMENT_DECISION,
    crate::handlers::enrichment_proposals_handler::P_APPROVER_LABEL,
    crate::handlers::enrichment_proposals_handler::P_NO_HUMAN_SIGNER,
    "https://narrativegoldmine.com/ns/v1#regeneratedAt",
    crate::adapters::oxigraph_ontology_repository::P_PROV_GENERATED_BY,
    crate::adapters::oxigraph_ontology_repository::P_OWNER_DID,
];

/// Subject namespaces the decide path writes its write-backs under: the
/// owner-scoped proposal URN (`urn:visionclaw:kg:<owner>:...`) and the
/// unscoped fallback (`urn:ngm:enrichment-proposal:<case>`). Those subjects
/// already carry a decision's provenance, so this route may add nothing to
/// them.
pub(crate) const RESERVED_SUBJECT_PREFIXES: [&str; 2] =
    ["urn:visionclaw:kg:", "urn:ngm:enrichment-proposal:"];

/// A term as written, without surrounding angle brackets.
fn bare(term: &str) -> &str {
    term.trim().trim_start_matches('<').trim_end_matches('>')
}

/// The only writable derived graphs.
const ALLOWED_GRAPHS: [&str; 2] = [
    "urn:ngm:graph:ontology:summary",
    "urn:ngm:graph:ontology:observed",
];

#[derive(Debug, Deserialize)]
pub struct DerivedQuad {
    pub graph: String,
    pub s: String,
    pub p: String,
    pub o: String,
}

#[derive(Debug, Deserialize)]
pub struct DerivedWriteRequest {
    pub quads: Vec<DerivedQuad>,
}

/// The layer-1 checks on a derived write, before any store interaction: at
/// least one quad, every quad in `:summary` or `:observed` (never the fenced
/// `:assert`/`:inferred`), and no quad using a [`RESERVED_PREDICATES`]
/// predicate. `Err` is the 400 to return.
pub(crate) fn validate_derived_quads(quads: &[DerivedQuad]) -> Result<(), HttpResponse> {
    if quads.is_empty() {
        return Err(HttpResponse::BadRequest().json(json!({
            "error": "empty quads",
            "detail": "derived write requires at least one quad",
        })));
    }

    // Layer-1 fence: reject before any store interaction.
    for q in quads {
        if FORBIDDEN_GRAPHS.contains(&q.graph.as_str()) {
            warn!(
                "[ontology-derived] rejected fenced graph write: {}",
                q.graph
            );
            return Err(HttpResponse::BadRequest().json(json!({
                "error": "fenced graph",
                "graph": q.graph,
                "detail": "derived writes may not target :assert or :inferred",
            })));
        }
        if RESERVED_SUBJECT_PREFIXES
            .iter()
            .any(|prefix| bare(&q.s).starts_with(prefix))
        {
            warn!(
                "[ontology-derived] rejected write to a decision subject: {}",
                q.s
            );
            return Err(HttpResponse::BadRequest().json(json!({
                "error": "reserved subject",
                "subject": q.s,
                "detail": "this subject is a decision's write-back; only a decision writes to it",
            })));
        }
        if RESERVED_PREDICATES.contains(&bare(&q.p)) {
            warn!(
                "[ontology-derived] rejected reserved predicate write: {}",
                q.p
            );
            return Err(HttpResponse::BadRequest().json(json!({
                "error": "reserved predicate",
                "predicate": q.p,
                "detail": "decision provenance is written only by a decision; this route may not assert it",
            })));
        }
        if !ALLOWED_GRAPHS.contains(&q.graph.as_str()) {
            return Err(HttpResponse::BadRequest().json(json!({
                "error": "unsupported graph",
                "graph": q.graph,
                "detail": "derived writes only to :summary/:observed",
            })));
        }
    }

    Ok(())
}

/// `POST /api/ontology/derived` — fenced quad write to `:summary`/`:observed`.
async fn write_derived(
    _auth: AuthenticatedUser,
    state: web::Data<AppState>,
    body: web::Json<DerivedWriteRequest>,
) -> HttpResponse {
    let body = body.into_inner();

    if let Err(resp) = validate_derived_quads(&body.quads) {
        return resp;
    }

    let quads: Vec<(String, String, String, String)> = body
        .quads
        .into_iter()
        .map(|q| (q.graph, q.s, q.p, q.o))
        .collect();

    // A regeneration under way counts what it removes; do not write behind it.
    let _derived = state.ontology_repository.lock_derived().await;
    // Layer-2 fence + injection guards live inside append_derived_quads.
    match state.ontology_repository.append_derived_quads(quads).await {
        Ok(n) => HttpResponse::Ok().json(json!({ "success": true, "written": n })),
        Err(e) => {
            warn!("[ontology-derived] write failed: {e}");
            HttpResponse::BadRequest().json(json!({
                "success": false,
                "error": e.to_string(),
            }))
        }
    }
}

/// Outcome of a successful [`regenerate_derived`].
#[derive(Debug)]
pub(crate) struct RegenerateReport {
    /// PROV-O activity URN of the regeneration marker.
    pub activity_urn: String,
    /// Approved write-backs replayed from `enrichment_decisions`: those that
    /// cite a verified signed kind-31403 (`decision_event_id`).
    pub replayed: usize,
    /// The replayed write-backs by who signed them (human, custodial, no
    /// human signer, unlabelled), so the report never presents a custodial
    /// or agent-only approval as a human's.
    pub replayed_by_signer: crate::services::kpi_compute::SignerCounts,
    /// Committed attributed approvals that carry no signed event id (recorded
    /// before signed decision ingest, or attributed from an authenticated
    /// request rather than a signature). Their attribution cannot be
    /// re-verified, so they were cleared and not replayed.
    pub unverified_not_replayed: usize,
    /// Unsigned administrative write-backs (`/api/ingest/writeback`, labelled
    /// `unsigned-administrative`) replayed. They were written and audited, so
    /// regenerate keeps them; they never claim a signer, and are counted apart
    /// from `replayed`.
    pub replayed_administrative: usize,
    /// `:summary` triples removed that no stored decision accounts for: those
    /// `POST /ontology/derived` wrote. Nothing can bring them back.
    pub dropped_without_decision: usize,
}

/// Subject of the regeneration marker.
const MARKER_SUBJECT: &str = "urn:ngm:derived:regeneration";

/// The `:summary` quads the decide path wrote for `d`, rebuilt from exactly the
/// columns it used.
fn writeback_quads(
    d: &crate::adapters::sqlite_enrichment_repository::StoredDecision,
) -> Result<Vec<SummaryQuad>, String> {
    OxigraphOntologyRepository::derived_summary_quads(
        d.owner_did.as_deref(),
        &d.activity_urn,
        crate::handlers::enrichment_proposals_handler::summary_triples(
            d.proposal_urn.as_deref(),
            &d.case_id,
            &d.outcome,
            d.approver_label.as_deref(),
            d.no_human_signer,
        ),
    )
    .map_err(|e| format!("write-back for case {} cannot be replayed: {e}", d.case_id))
}

/// Rebuild `:summary` as every committed approved write-back that cites a
/// verified signed decision, plus the regeneration marker.
///
/// All the quads are built first and then replace the graph in one update, so a
/// write-back that cannot be replayed, or a restart, leaves it as it was.
/// `:observed` is not touched: it is written only by `POST /ontology/derived`
/// and nothing stored could rebuild it.
///
/// Since 2026-12-20 only decisions carrying a `decision_event_id` (a verified,
/// bound kind-31403) are replayed. Older approvals were attributed from a
/// request body or session and cannot be re-verified; replaying them would
/// re-assert facts nobody signed, so they are left out and counted.
pub(crate) async fn regenerate_derived(
    ontology: &OxigraphOntologyRepository,
    enrichment: &crate::adapters::sqlite_enrichment_repository::SqliteEnrichmentRepository,
) -> Result<RegenerateReport, String> {
    // Held to the end: an approval written back in between would be erased.
    let _derived = ontology.lock_derived().await;
    let writebacks = enrichment
        .committed_writebacks()
        .await
        .map_err(|e| format!("could not read persisted write-backs: {e}"))?;

    let (administrative, writebacks): (Vec<_>, Vec<_>) = writebacks.into_iter().partition(|d| {
        !d.attributed
            && d.approver_label.as_deref()
                == Some(crate::services::signed_decision::UNSIGNED_ADMINISTRATIVE_LABEL)
    });
    let (verified, unverified): (Vec<_>, Vec<_>) = writebacks.into_iter().partition(|d| {
        d.decision_event_id
            .as_deref()
            .is_some_and(|id| !id.is_empty())
    });

    let mut quads = Vec::new();
    // Administrative write-backs are replayed exactly as they were written,
    // with their `unsigned-administrative` label, and counted apart.
    for d in verified.iter().chain(&administrative) {
        quads.extend(writeback_quads(d)?);
    }
    let signer_classes = verified.iter().map(|d| {
        crate::services::kpi_compute::SignerClass::of(
            None,
            d.approver_label.as_deref(),
            d.no_human_signer,
        )
    });

    // What the graph holds now that no stored decision accounts for. The older
    // approvals are reported on their own, and so are not counted here; one too
    // malformed to rebuild was never written.
    let mut accounted: HashSet<(String, String, String)> =
        quads.iter().map(|(_, s, p, o)| triple(s, p, o)).collect();
    for d in &unverified {
        warn!(
            "[ontology-derived] regenerate: not replaying case {} (activity {}): no signed decision",
            d.case_id, d.activity_urn
        );
        let old = writeback_quads(d).unwrap_or_default();
        accounted.extend(old.iter().map(|(_, s, p, o)| triple(s, p, o)));
    }
    let current = ontology
        .read_derived_graph("summary")
        .await
        .map_err(|e| format!("could not read the current summary: {e}"))?;
    let dropped_without_decision = current["triples"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| Some(triple(t["s"].as_str()?, t["p"].as_str()?, t["o"].as_str()?)))
        .filter(|t| t.0 != MARKER_SUBJECT && !accounted.contains(t))
        .count();

    // Provenance marker so the regeneration is observable + idempotent.
    let activity = crate::uri::execution(format!(
        "regenerate-derived:{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    let marker = vec![(
        MARKER_SUBJECT.to_string(),
        "https://narrativegoldmine.com/ns/v1#regeneratedAt".to_string(),
        chrono::Utc::now().to_rfc3339(),
    )];
    quads.extend(
        OxigraphOntologyRepository::derived_summary_quads(None, &activity, marker)
            .map_err(|e| format!("regenerate marker failed: {e}"))?,
    );

    ontology
        .replace_derived_summary(quads)
        .await
        .map_err(|e| format!("the summary was left unchanged: {e}"))?;
    if dropped_without_decision > 0 {
        warn!(
            "[ontology-derived] regenerate removed {dropped_without_decision} :summary triple(s) \
             that no stored decision accounts for"
        );
    }

    Ok(RegenerateReport {
        activity_urn: activity,
        replayed: verified.len(),
        replayed_by_signer: crate::services::kpi_compute::SignerCounts::tally(signer_classes),
        unverified_not_replayed: unverified.len(),
        replayed_administrative: administrative.len(),
        dropped_without_decision,
    })
}

fn triple(s: &str, p: &str, o: &str) -> (String, String, String) {
    (s.to_string(), p.to_string(), o.to_string())
}

/// `POST /api/ontology/derived/regenerate` — rebuild `:summary` from the
/// approved write-backs that cite a verified signed decision and the unsigned
/// administrative write-backs (counted apart in `replayed_administrative`),
/// then re-mark. `:observed` is kept. The response's `unverified_not_replayed`
/// counts older approvals that were left out, and `dropped_without_decision`
/// the triples removed for good because no stored decision accounts for them. A
/// full re-derivation from a SELECT over `:assert`/`:inferred` is the WS-0
/// LIMIT-clamp follow-on; it is deliberately NOT run unbounded here.
async fn regenerate(_auth: AuthenticatedUser, state: web::Data<AppState>) -> HttpResponse {
    match regenerate_derived(
        &state.ontology_repository,
        &state.sqlite_enrichment_repository,
    )
    .await
    {
        Ok(report) => HttpResponse::Ok().json(json!({
            "success": true,
            "cleared": ["summary"],
            "replayed_writebacks": report.replayed,
            "replayed_by_signer": report.replayed_by_signer,
            "unverified_not_replayed": report.unverified_not_replayed,
            "replayed_administrative": report.replayed_administrative,
            "dropped_without_decision": report.dropped_without_decision,
            "activity_urn": report.activity_urn,
        })),
        Err(e) => {
            warn!("[ontology-derived] regenerate failed: {e}");
            HttpResponse::InternalServerError().json(json!({ "success": false, "error": e }))
        }
    }
}

/// `GET /api/ontology/derived/{which}` — read a derived graph (summary|observed).
async fn read_derived(
    auth: AuthenticatedUser,
    state: web::Data<AppState>,
    which: web::Path<String>,
) -> Result<HttpResponse, actix_web::Error> {
    let caller = OptionalAuth(Some(auth));
    let hidden = caller_hidden_classes(
        &state.graph_service_addr,
        state.ontology_repository.as_ref(),
        &caller,
    )
    .await?;
    Ok(answer_read_derived(&state.ontology_repository, &which, &hidden).await)
}

/// [`read_derived`] for a caller from whom `hidden` is hidden.
async fn answer_read_derived(
    repo: &OxigraphOntologyRepository,
    which: &str,
    hidden: &HiddenClasses,
) -> HttpResponse {
    match repo.read_derived_graph(which).await {
        Ok(v) => HttpResponse::Ok().json(hidden.triples_json(v)),
        Err(e) => HttpResponse::BadRequest().json(json!({
            "success": false,
            "error": e.to_string(),
        })),
    }
}

/// Mounts `/ontology/derived` under the caller's scope (registered at `/api`).
/// `power_user`-gated — same posture as the privileged ontology mutators.
pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/ontology/derived")
            // Records every successful write (no signed decision is cited),
            // inside the auth layer.
            .wrap(
                crate::middleware::unsigned_write_audit::UnsignedWriteAudit::new(
                    crate::middleware::unsigned_write_audit::Surface::OntologyDerived,
                ),
            )
            // Off unless the operator allows unsigned writes (ADR-2245).
            .wrap(actix_web::middleware::from_fn(
                crate::middleware::unsigned_write_switch::refuse_derived_writes,
            ))
            .wrap(RequireAuth::power_user())
            .route("", web::post().to(write_derived))
            .route("/regenerate", web::post().to(regenerate))
            .route("/{which}", web::get().to(read_derived)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::sqlite_enrichment_repository::{
        SqliteEnrichmentRepository, StoredDecision,
    };

    const PK: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const P_DECISION: &str = "https://narrativegoldmine.com/ns/v1#enrichmentDecision";

    async fn repos(
        dir: &std::path::Path,
    ) -> (OxigraphOntologyRepository, SqliteEnrichmentRepository) {
        let onto = OxigraphOntologyRepository::open(&dir.join("oxi"))
            .await
            .expect("open oxigraph");
        let enrich = SqliteEnrichmentRepository::open(&dir.join("enrich.sqlite3"))
            .await
            .expect("open sqlite");
        (onto, enrich)
    }

    fn proposal(
        case_id: &str,
    ) -> crate::adapters::sqlite_enrichment_repository::EnrichmentProposal {
        crate::adapters::sqlite_enrichment_repository::EnrichmentProposal {
            case_id: case_id.to_string(),
            category: Some("knowledge_enrichment".into()),
            source_iri: None,
            proposal_json: json!({}),
            status: "pending".into(),
            created_at: 0,
            updated_at: 0,
        }
    }

    fn decision(case_id: &str, attributed: bool, committed: bool, at: i64) -> StoredDecision {
        StoredDecision {
            case_id: case_id.to_string(),
            outcome: "approve".into(),
            attributed,
            broker_pubkey: attributed.then(|| PK.to_string()),
            reasoning: None,
            writeback_triggered: true,
            writeback_committed: committed,
            activity_urn: format!("urn:visionclaw:execution:sha256-12-{case_id}"),
            proposal_urn: attributed.then(|| format!("urn:visionclaw:kg:{PK}:{case_id}")),
            owner_did: attributed.then(|| format!("did:nostr:{PK}")),
            decided_at_ms: at,
            // An attributed decision in these fixtures came from a verified
            // signed kind-31403 unless a test says otherwise.
            decision_event_id: attributed.then(|| format!("{:064x}", sha2_like(case_id))),
            decision_created_at_s: attributed.then_some(at),
            ..Default::default()
        }
    }

    /// A stable 64-hex stand-in for a signed event id, distinct per case.
    fn sha2_like(case_id: &str) -> u128 {
        case_id.bytes().fold(0xcbf29ce484222325u128, |h, b| {
            (h ^ b as u128).wrapping_mul(0x100000001b3)
        })
    }

    /// An attributed, committed approval recorded before signed decision
    /// ingest existed: no signed event id, so its attribution is unverifiable.
    fn legacy_decision(case_id: &str, at: i64) -> StoredDecision {
        StoredDecision {
            decision_event_id: None,
            decision_created_at_s: None,
            ..decision(case_id, true, false, at)
        }
    }

    /// Persist a decision the way the decide path does, then perform its
    /// `:summary` write-back and mark it committed.
    async fn decide_and_write_back(
        onto: &OxigraphOntologyRepository,
        enrich: &SqliteEnrichmentRepository,
        d: StoredDecision,
    ) {
        enrich
            .create_or_update(&proposal(&d.case_id))
            .await
            .unwrap();
        enrich.record_decision(&d).await.unwrap();
        if d.attributed && d.writeback_triggered {
            onto.append_derived_summary(
                d.owner_did.as_deref(),
                &d.activity_urn,
                crate::handlers::enrichment_proposals_handler::summary_triples(
                    d.proposal_urn.as_deref(),
                    &d.case_id,
                    &d.outcome,
                    d.approver_label.as_deref(),
                    d.no_human_signer,
                ),
            )
            .await
            .unwrap();
            enrich
                .mark_writeback_committed(&d.case_id, &d.activity_urn, 1)
                .await
                .unwrap();
        }
    }

    async fn summary_text(onto: &OxigraphOntologyRepository) -> String {
        onto.read_derived_graph("summary")
            .await
            .unwrap()
            .to_string()
    }

    /// Item 7 of the independent review (2026-12-21): `/api/ontology/derived`
    /// writes caller-supplied quads into `:summary`, the graph where the decide
    /// path records a write-back's provenance (`enrichmentDecision`,
    /// `approverLabel`, `noHumanSigner`). A caller could forge a "human"
    /// approval there with no decision at all.
    #[tokio::test]
    async fn attack_a_derived_write_forges_a_human_approval_in_summary() {
        use crate::handlers::enrichment_proposals_handler::{P_APPROVER_LABEL, P_NO_HUMAN_SIGNER};
        let dir = tempfile::tempdir().unwrap();
        let (onto, _enrich) = repos(dir.path()).await;
        let forged = [
            (
                "https://narrativegoldmine.com/ns/v1#enrichmentDecision",
                "approve",
            ),
            (P_APPROVER_LABEL, "human"),
            (P_NO_HUMAN_SIGNER, "false"),
        ];
        for (p, o) in forged {
            let quads = vec![DerivedQuad {
                graph: "urn:ngm:graph:ontology:summary".into(),
                s: "urn:ngm:enrichment-proposal:forged".into(),
                p: p.into(),
                o: o.into(),
            }];
            if validate_derived_quads(&quads).is_ok() {
                onto.append_derived_quads(
                    quads
                        .into_iter()
                        .map(|q| (q.graph, q.s, q.p, q.o))
                        .collect(),
                )
                .await
                .unwrap();
            }
        }
        let summary = summary_text(&onto).await;
        assert!(
            !summary.contains("forged"),
            "a decision's provenance was forged through the derived write: {summary}"
        );
        // The predicate in angle brackets is the same predicate.
        let bracketed = vec![DerivedQuad {
            graph: "urn:ngm:graph:ontology:summary".into(),
            s: "urn:ngm:x".into(),
            p: format!("<{P_APPROVER_LABEL}>"),
            o: "human".into(),
        }];
        assert!(validate_derived_quads(&bracketed).is_err());
        // An ordinary derived quad is still written.
        let ok = vec![DerivedQuad {
            graph: "urn:ngm:graph:ontology:summary".into(),
            s: "urn:ngm:concept:x".into(),
            p: "http://www.w3.org/2000/01/rdf-schema#comment".into(),
            o: "a derived note".into(),
        }];
        assert!(validate_derived_quads(&ok).is_ok());
    }

    /// Finding 6: the decide path also
    /// writes `prov:wasGeneratedBy <activity>` and `ownerDid`, and its
    /// subjects carry `approverLabel "human"`. Before, this route accepted
    /// both predicates and any triple on those subjects, so a power user could
    /// pin a signed decision's activity and a human's DID on any subject.
    #[tokio::test]
    async fn attack_a_derived_write_borrows_a_decisions_activity_owner_or_subject() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, _enrich) = repos(dir.path()).await;
        let pk = "a".repeat(64);
        let comment = "http://www.w3.org/2000/01/rdf-schema#comment";
        let attempts = [
            (
                "urn:ngm:concept:x".to_string(),
                "http://www.w3.org/ns/prov#wasGeneratedBy".to_string(),
                "urn:visionclaw:execution:sha256-12-aaaaaaaaaaaa".to_string(),
            ),
            (
                "urn:ngm:concept:x".to_string(),
                "https://narrativegoldmine.com/ns/v1#ownerDid".to_string(),
                format!("did:nostr:{pk}"),
            ),
            (
                "urn:ngm:concept:x".to_string(),
                "<http://www.w3.org/ns/prov#wasGeneratedBy>".to_string(),
                "urn:x".to_string(),
            ),
            (
                format!("urn:visionclaw:kg:{pk}:sha256-12-deadbeef0000"),
                comment.to_string(),
                "added".to_string(),
            ),
            (
                format!("<urn:visionclaw:kg:{pk}:sha256-12-deadbeef0000>"),
                comment.to_string(),
                "added".to_string(),
            ),
            (
                "urn:ngm:enrichment-proposal:case-1".to_string(),
                comment.to_string(),
                "added".to_string(),
            ),
        ];
        for (s, p, o) in attempts {
            let quads = vec![DerivedQuad {
                graph: "urn:ngm:graph:ontology:summary".into(),
                s,
                p,
                o,
            }];
            if validate_derived_quads(&quads).is_ok() {
                onto.append_derived_quads(
                    quads
                        .into_iter()
                        .map(|q| (q.graph, q.s, q.p, q.o))
                        .collect(),
                )
                .await
                .unwrap();
            }
        }
        let summary = summary_text(&onto).await;
        assert!(
            !summary.contains("wasGeneratedBy")
                && !summary.contains("ownerDid")
                && !summary.contains("added"),
            "a decision's provenance or subject was written through the derived route: {summary}"
        );
        // Ordinary derived quads on concept subjects still pass.
        let ok = vec![DerivedQuad {
            graph: "urn:ngm:graph:ontology:observed".into(),
            s: "urn:ngm:concept:x".into(),
            p: comment.into(),
            o: "a derived note".into(),
        }];
        assert!(validate_derived_quads(&ok).is_ok());
    }

    /// Finding 9: an unsigned
    /// administrative write-back (written and audited through
    /// `/api/ingest/writeback`) is KEPT by regenerate and counted apart from
    /// signed ones. Before, regenerate cleared it from `:summary` and from
    /// every count.
    #[tokio::test]
    async fn regenerate_keeps_administrative_writebacks_and_counts_them_apart() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let admin = StoredDecision {
            attributed: false,
            decision_event_id: None,
            decision_created_at_s: None,
            approver_label: Some(
                crate::services::signed_decision::UNSIGNED_ADMINISTRATIVE_LABEL.into(),
            ),
            ..decision("case-admin", true, false, 10)
        };
        enrich
            .create_or_update(&proposal("case-admin"))
            .await
            .unwrap();
        enrich.record_decision(&admin).await.unwrap();
        onto.append_derived_summary(
            admin.owner_did.as_deref(),
            &admin.activity_urn,
            crate::handlers::enrichment_proposals_handler::summary_triples(
                admin.proposal_urn.as_deref(),
                &admin.case_id,
                &admin.outcome,
                admin.approver_label.as_deref(),
                false,
            ),
        )
        .await
        .unwrap();
        enrich
            .mark_writeback_committed("case-admin", &admin.activity_urn, 1)
            .await
            .unwrap();
        decide_and_write_back(&onto, &enrich, decision("case-signed", true, false, 20)).await;
        decide_and_write_back(&onto, &enrich, legacy_decision("case-legacy", 30)).await;
        // An administrative row whose write never committed is not replayed.
        let uncommitted = StoredDecision {
            case_id: "case-admin-x".into(),
            activity_urn: "urn:visionclaw:execution:sha256-12-adminx".into(),
            proposal_urn: Some(format!("urn:visionclaw:kg:{PK}:case-admin-x")),
            ..admin.clone()
        };
        enrich
            .create_or_update(&proposal("case-admin-x"))
            .await
            .unwrap();
        enrich.record_decision(&uncommitted).await.unwrap();

        let report = regenerate_derived(&onto, &enrich).await.unwrap();
        let after = summary_text(&onto).await;
        assert!(
            after.contains("case-admin"),
            "administrative write-back lost: {after}"
        );
        assert!(!after.contains("case-admin-x"), "{after}");
        assert!(
            after.contains("unsigned-administrative"),
            "its label must survive: {after}"
        );
        assert_eq!(report.replayed, 1, "signed replays");
        assert_eq!(report.replayed_administrative, 1, "administrative replays");
        assert_eq!(report.unverified_not_replayed, 1);
        let again = regenerate_derived(&onto, &enrich).await.unwrap();
        assert_eq!((again.replayed, again.replayed_administrative), (1, 1));
    }

    #[tokio::test]
    async fn regenerate_keeps_approved_writebacks() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        decide_and_write_back(&onto, &enrich, decision("case-a", true, false, 10)).await;
        decide_and_write_back(&onto, &enrich, decision("case-b", true, false, 20)).await;
        let subject_a = format!("urn:visionclaw:kg:{PK}:case-a");
        assert!(summary_text(&onto).await.contains(&subject_a));

        let report = regenerate_derived(&onto, &enrich)
            .await
            .expect("regenerate");

        let after = summary_text(&onto).await;
        assert!(
            after.contains(&subject_a),
            "case-a write-back wiped: {after}"
        );
        assert!(after.contains(&format!("urn:visionclaw:kg:{PK}:case-b")));
        assert!(after.contains(P_DECISION));
        assert!(after.contains("regeneratedAt"), "marker present");
        let summary = onto.read_derived_graph("summary").await.unwrap();
        let activity = summary["triples"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| {
                t["s"].as_str().is_some_and(|s| s.contains(MARKER_SUBJECT))
                    && t["p"]
                        .as_str()
                        .is_some_and(|p| p.contains("wasGeneratedBy"))
            })
            .and_then(|t| t["o"].as_str())
            .map(|o| o.trim_start_matches('<').trim_end_matches('>').to_string())
            .expect("the marker names its activity");
        assert!(
            matches!(
                crate::uri::parse(&activity),
                Ok(crate::uri::ParsedUri::Execution { .. })
            ),
            "{activity}"
        );
        assert_eq!(report.replayed, 2);
    }

    #[tokio::test]
    async fn regenerate_does_not_resurrect_unattributed_or_uncommitted_decisions() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        // Unattributed approval: recorded, never written back.
        decide_and_write_back(&onto, &enrich, decision("case-u", false, false, 10)).await;
        // Attributed but the write never committed.
        enrich.create_or_update(&proposal("case-x")).await.unwrap();
        enrich
            .record_decision(&decision("case-x", true, false, 20))
            .await
            .unwrap();

        let report = regenerate_derived(&onto, &enrich).await.unwrap();

        assert_eq!(report.replayed, 0);
        let after = summary_text(&onto).await;
        assert!(
            !after.contains("case-u") && !after.contains("case-x"),
            "{after}"
        );
    }

    /// Replay restores only write-backs that cite a verified signed decision;
    /// older approvals attributed from a request body cannot be re-verified,
    /// so they are not replayed, and the report counts them.
    #[tokio::test]
    async fn regenerate_replays_only_verified_decisions_and_counts_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let mut custodial = decision("case-c", true, false, 15);
        custodial.approver_label = Some("custodial".into());
        let mut agent_only = decision("case-n", true, false, 16);
        agent_only.approver_label = Some("custodial".into());
        agent_only.no_human_signer = true;
        let mut human = decision("case-v", true, false, 10);
        human.approver_label = Some("human".into());
        decide_and_write_back(&onto, &enrich, human).await;
        decide_and_write_back(&onto, &enrich, custodial).await;
        decide_and_write_back(&onto, &enrich, agent_only).await;
        decide_and_write_back(&onto, &enrich, legacy_decision("case-l1", 20)).await;
        decide_and_write_back(&onto, &enrich, legacy_decision("case-l2", 30)).await;
        assert!(summary_text(&onto).await.contains("case-l1"));

        let report = regenerate_derived(&onto, &enrich).await.unwrap();

        assert_eq!(report.replayed, 3);
        // Custodial and agent-only approvals are replayed (they are verified
        // decisions) but counted apart from the human one.
        let s = report.replayed_by_signer;
        assert_eq!(
            (
                s.human,
                s.custodial,
                s.no_human_signer,
                s.unlabelled,
                s.system
            ),
            (1, 1, 1, 0, 0)
        );
        assert_eq!(report.unverified_not_replayed, 2);
        let after = summary_text(&onto).await;
        assert!(
            after.contains(&format!("urn:visionclaw:kg:{PK}:case-v")),
            "{after}"
        );
        assert!(
            !after.contains("case-l1") && !after.contains("case-l2"),
            "an unverifiable approval was replayed: {after}"
        );
    }

    #[tokio::test]
    async fn regenerate_is_idempotent_for_writebacks() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        decide_and_write_back(&onto, &enrich, decision("case-a", true, false, 10)).await;
        regenerate_derived(&onto, &enrich).await.unwrap();
        let once = onto.read_derived_graph("summary").await.unwrap()["triples"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t.to_string().contains("case-a"))
            .count();
        regenerate_derived(&onto, &enrich).await.unwrap();
        let twice = onto.read_derived_graph("summary").await.unwrap()["triples"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t.to_string().contains("case-a"))
            .count();
        assert_eq!(once, twice);
        assert!(once > 0);
    }

    /// One write-back that cannot be replayed must not cost the others: before,
    /// both graphs were cleared first and the replay then stopped at the bad
    /// one.
    #[tokio::test]
    async fn a_bad_writeback_leaves_both_derived_graphs_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        decide_and_write_back(&onto, &enrich, decision("case-a", true, false, 10)).await;
        onto.append_derived_quads(vec![(
            "urn:ngm:graph:ontology:observed".into(),
            "urn:ngm:concept:x".into(),
            P_DECISION.into(),
            "seen".into(),
        )])
        .await
        .unwrap();
        // Recorded as written back, but its activity is no longer a safe IRI.
        let bad = StoredDecision {
            activity_urn: "urn:x> <urn:evil".into(),
            ..decision("case-bad", true, false, 20)
        };
        enrich
            .create_or_update(&proposal("case-bad"))
            .await
            .unwrap();
        enrich.record_decision(&bad).await.unwrap();
        enrich
            .mark_writeback_committed("case-bad", &bad.activity_urn, 1)
            .await
            .unwrap();
        let observed = onto.read_derived_graph("observed").await.unwrap();
        let summary = onto.read_derived_graph("summary").await.unwrap();

        let error = regenerate_derived(&onto, &enrich).await.unwrap_err();
        assert!(error.contains("case-bad"), "{error}");
        assert_eq!(onto.read_derived_graph("summary").await.unwrap(), summary);
        assert_eq!(onto.read_derived_graph("observed").await.unwrap(), observed);
    }

    /// `:observed` has no stored source, so regenerate keeps it; what it does
    /// remove for good from `:summary` is counted.
    #[tokio::test]
    async fn regenerate_keeps_observed_and_counts_what_no_decision_accounts_for() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        decide_and_write_back(&onto, &enrich, decision("case-a", true, false, 10)).await;
        decide_and_write_back(&onto, &enrich, legacy_decision("case-old", 5)).await;
        let note = |graph: &str, o: &str| {
            (
                format!("urn:ngm:graph:ontology:{graph}"),
                "urn:ngm:concept:x".to_string(),
                "http://www.w3.org/2000/01/rdf-schema#comment".to_string(),
                o.to_string(),
            )
        };
        onto.append_derived_quads(vec![
            note("summary", "one"),
            note("summary", "two"),
            note("observed", "seen"),
        ])
        .await
        .unwrap();
        let observed = onto.read_derived_graph("observed").await.unwrap();

        let report = regenerate_derived(&onto, &enrich).await.unwrap();
        assert_eq!(report.dropped_without_decision, 2);
        assert_eq!(report.unverified_not_replayed, 1);
        assert_eq!(onto.read_derived_graph("observed").await.unwrap(), observed);

        // The marker of the last run is not a loss.
        let again = regenerate_derived(&onto, &enrich).await.unwrap();
        assert_eq!(again.dropped_without_decision, 0);
    }

    /// A regeneration that starts while an approval is being written back waits
    /// for its commit mark, and so replays it instead of erasing it.
    #[tokio::test]
    async fn regenerate_waits_for_a_write_back_under_way() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let d = decision("case-race", true, false, 10);
        enrich
            .create_or_update(&proposal(&d.case_id))
            .await
            .unwrap();
        enrich.record_decision(&d).await.unwrap();

        // The decide path, stopped between its append and its commit mark.
        let under_way = onto.lock_derived().await;
        onto.append_derived_quads(writeback_quads(&d).unwrap())
            .await
            .unwrap();
        let regenerate = regenerate_derived(&onto, &enrich);
        tokio::pin!(regenerate);
        let early =
            tokio::time::timeout(std::time::Duration::from_millis(300), &mut regenerate).await;
        assert!(early.is_err(), "regenerate did not wait: {early:?}");
        enrich
            .mark_writeback_committed(&d.case_id, &d.activity_urn, 1)
            .await
            .unwrap();
        drop(under_way);

        assert_eq!(regenerate.await.unwrap().replayed, 1);
        assert!(summary_text(&onto).await.contains("case-race"));
    }
}
