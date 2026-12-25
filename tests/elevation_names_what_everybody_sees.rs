//! The elevation actor as the server starts it, with its store, its request journal and a relay
//! on this machine: whatever it sends or stores is made only of what everybody may see.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use actix::Actor;
use futures::{SinkExt, StreamExt};
use nostr_sdk::prelude::*;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message as Ws;
use visionclaw_domain::models::edge::Edge as GraphEdge;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::withheld_names::{
    forget_withheld_names, set_withheld_names, WithheldNames, WithheldPage,
};
use visionclaw_server::actors::elevation_actor::ElevationActor;
use visionclaw_server::adapters::sqlite_enrichment_repository::{
    CaseState, EnrichmentProposal, SqliteEnrichmentRepository,
};
use visionclaw_server::adapters::OxigraphGraphRepository;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::acsp::events::{
    build_action_request, KIND_ACTION_REQUEST, KIND_ACTION_RESPONSE, KIND_PANEL_STATE,
    KIND_PANEL_UPDATE,
};
use visionclaw_server::services::acsp::{
    ActionPriority, ActionRequest, CaseCategory, CaseSpec, SubjectKind,
};
use visionclaw_server::services::signed_decision::{draft_digest, DRAFT_DIGEST_FIELD};

/// In every name that not everybody may see, and in nothing else.
const MARK: &str = "qz";

type Events = Arc<Mutex<Vec<Value>>>;

/// A relay that keeps what it is sent. It answers a question for an id or a kind.
async fn relay(held: Events) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let held = held.clone();
            tokio::spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                while let Some(Ok(message)) = ws.next().await {
                    let Ws::Text(text) = message else { continue };
                    let Ok(said) = serde_json::from_str::<Value>(&text) else {
                        continue;
                    };
                    let mut answers = Vec::new();
                    if said[0] == "EVENT" {
                        answers.push(json!(["OK", said[1]["id"], true, ""]));
                        held.lock().unwrap().push(said[1].clone());
                    } else if said[0] == "REQ" {
                        let asks = |key: &str, value: &Value| {
                            let list = said[2][key].as_array();
                            list.is_none_or(|list| list.contains(value))
                        };
                        for event in held.lock().unwrap().iter() {
                            if asks("ids", &event["id"]) && asks("kinds", &event["kind"]) {
                                answers.push(json!(["EVENT", said[1], event]));
                            }
                        }
                        answers.push(json!(["EOSE", said[1]]));
                    }
                    for answer in answers {
                        if ws.send(Ws::Text(answer.to_string())).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    url
}

fn node(id: u32, label: &str, kind: &str, more: &[(&str, &str)]) -> Node {
    let mut n = Node::new_with_id(label.into(), Some(id));
    n.label = label.into();
    n.node_type = Some(kind.into());
    n.metadata.insert("type".into(), kind.into());
    for (key, value) in more {
        n.metadata.insert((*key).into(), (*value).into());
    }
    n
}

fn page(id: u32, label: &str, public: &str, domain: &str) -> Node {
    let file = format!("knowledge/{label}.md");
    let more = [
        ("source_file", file.as_str()),
        ("public", public),
        ("source_domain", domain),
    ];
    node(id, label, "page", &more)
}

fn graph() -> GraphData {
    let mut g = GraphData::new();
    g.nodes = vec![
        page(1, "Harbour", "true", "ports"),
        page(2, "Quay [[Qzplan]]", "true", "ports"),
        page(3, "Qzplan", "false", "qzdomain"),
        page(4, "Qzsecond", "false", "qzdomain"),
        page(5, "Qzthird", "false", "qzdomain"),
        node(10, "tide table", "owl_class", &[]),
        // Only a page that is not public points at it.
        node(11, "qzlone class", "owl_class", &[]),
        // Called like a page that is not published.
        node(12, "qznote", "owl_class", &[]),
    ];
    let edges = [
        (3, 10),
        (4, 10),
        (5, 10),
        (1, 10),
        (2, 10),
        (3, 11),
        (1, 12),
    ];
    g.edges = edges.map(|(a, b)| GraphEdge::new(a, b, 1.0)).into();
    g
}

/// A stored case, its request signed by `panel` and in the journal. Returns the request's id.
async fn stored_case(
    repo: &SqliteEnrichmentRepository,
    journal: &Path,
    panel: &Keys,
    (slug, draft, seen_by): (&str, &str, Option<&str>),
) -> String {
    let case_id = format!("vc-elev-{slug}");
    let mut fields = json!({ "name": slug });
    fields[DRAFT_DIGEST_FIELD] = json!(draft_digest(draft));
    let request = build_action_request(&CaseSpec {
        case_id: case_id.clone(),
        title: format!("Elevate: {slug}"),
        priority: ActionPriority::Medium,
        category: CaseCategory::KnowledgeEnrichment,
        subject_kind: SubjectKind::AutomationProposal,
        subject_id: format!("urn:ngm:class:{slug}"),
        request: ActionRequest {
            fields,
            reasoning: None,
            context_url: None,
            risk_tier: None,
            confidence: None,
            task_properties: None,
            probe: None,
        },
    });
    let tags = request.tags.iter().map(|t| Tag::parse(t).unwrap());
    let request = EventBuilder::new(Kind::Custom(request.kind), &request.content)
        .tags(tags)
        .sign_with_keys(panel)
        .unwrap();
    let id = request.id.to_hex();
    std::fs::create_dir_all(journal).unwrap();
    std::fs::write(journal.join(format!("{id}.json")), request.as_json()).unwrap();
    let mut body = json!({
        "label": slug, "content": draft, "target_path": format!("knowledge/{slug}.md"),
    });
    if let Some(seen_by) = seen_by {
        body["seen_by"] = json!(seen_by);
    }
    repo.open_case(&EnrichmentProposal {
        case_id,
        category: Some("knowledge_enrichment".into()),
        source_iri: Some(format!("urn:ngm:class:{slug}")),
        proposal_json: body,
        status: "pending".into(),
        created_at: 0,
        updated_at: 0,
    })
    .await
    .unwrap();
    id
}

async fn start(dir: &Path, graph: &GraphData) -> Arc<SqliteEnrichmentRepository> {
    let store = oxigraph::store::Store::new().unwrap();
    let kg = OxigraphGraphRepository::from_store(Arc::new(store));
    kg.save_graph(graph).await.unwrap();
    let cases = SqliteEnrichmentRepository::open(&dir.join("cases.sqlite3")).await;
    let cases = Arc::new(cases.unwrap());
    let actor = ElevationActor::new(Arc::new(kg), cases.clone(), None, None);
    actor.expect("switched on").start();
    cases
}

/// Wait until `done`, or fail with what the relay holds.
async fn until(what: &str, held: &Events, mut done: impl FnMut(&[Value]) -> bool) {
    let start = Instant::now();
    while !done(&held.lock().unwrap()) {
        let waited = start.elapsed();
        assert!(
            waited < Duration::from_secs(60),
            "{what}: {:#?}",
            held.lock().unwrap()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn of_kind(events: &[Value], kind: u16) -> Vec<Value> {
    let kind = |e: &&Value| e["kind"] == kind;
    events.iter().filter(kind).cloned().collect()
}

fn content(event: &Value) -> Value {
    serde_json::from_str(event["content"].as_str().unwrap()).unwrap()
}

#[actix_rt::test]
async fn what_is_sent_is_made_of_what_everybody_may_see() {
    let dir = tempfile::tempdir().unwrap();
    let journal = dir.path().join("data/acsp-requests");
    let (panel, human) = (Keys::generate(), Keys::generate());
    let held = Events::default();
    for (key, value) in [
        ("DATA_DIR", dir.path().join("data").display().to_string()),
        ("ELEVATION_ACTOR_ENABLED", "1".into()),
        ("FORUM_RELAY_URL", relay(held.clone()).await),
        // Nobody listens there.
        ("FORUM_API_URL", "http://127.0.0.1:9".into()),
        (
            "ACSP_PANEL_NOSTR_PRIVKEY",
            panel.secret_key().to_secret_hex(),
        ),
        ("VISIONCLAW_DECISION_APPROVERS", human.public_key().to_hex()),
    ] {
        std::env::set_var(key, value);
    }

    // The record of unpublished pages is not known: nothing is proposed.
    forget_withheld_names();
    let first = dir.path().join("first");
    std::fs::create_dir_all(&first).unwrap();
    let cases = start(&first, &graph()).await;
    until("the first cycle", &held, |e| {
        !of_kind(e, KIND_PANEL_STATE).is_empty()
    })
    .await;
    assert!(of_kind(&held.lock().unwrap(), KIND_ACTION_REQUEST).is_empty());
    assert!(cases
        .cases_with_prefix("vc-elev-")
        .await
        .unwrap()
        .is_empty());
    held.lock().unwrap().clear();

    let note = WithheldPage {
        path: "working/Qznote.md".into(),
        ..Default::default()
    };
    let names = Arc::new(WithheldNames::complete([&note]));
    set_withheld_names(names.clone(), names);

    // Cases of before: two the relay did not confirm, and one that a person approves.
    let second = dir.path().join("second");
    std::fs::create_dir_all(&second).unwrap();
    let file = second.join("cases.sqlite3");
    let before = SqliteEnrichmentRepository::open(&file).await.unwrap();
    let clean = "---\ntype: Class\ndomain: ports\nrelated-to:\n- '[[Harbour]]'\n---\n\nText.\n";
    let other = "---\ntype: Class\ndomain: qzdomain\nrelated-to:\n- '[[Qzplan]]'\n---\n\nText.\n";
    let kept = stored_case(
        &before,
        &journal,
        &panel,
        ("lock-gate", clean, Some("everybody")),
    )
    .await;
    let old = stored_case(&before, &journal, &panel, ("qzold", other, None)).await;
    for (id, request) in [("vc-elev-lock-gate", &kept), ("vc-elev-qzold", &old)] {
        before
            .stamp_unconfirmed_request(id, request, "no answer")
            .await
            .unwrap();
    }
    let decided = stored_case(&before, &journal, &panel, ("old-draft", other, None)).await;
    before
        .stamp_request("vc-elev-old-draft", &decided)
        .await
        .unwrap();
    // Two nobody answered in time; the relay never confirmed the first.
    let stale = stored_case(&before, &journal, &panel, ("qzstale", other, None)).await;
    before
        .stamp_unconfirmed_request("vc-elev-qzstale", &stale, "no answer")
        .await
        .unwrap();
    let late = stored_case(&before, &journal, &panel, ("late", other, None)).await;
    before.stamp_request("vc-elev-late", &late).await.unwrap();
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute(
            "UPDATE enrichment_proposals SET created_at = created_at - 20 * 86400
             WHERE case_id IN ('vc-elev-qzstale', 'vc-elev-late')",
            [],
        )
        .unwrap();
    let approval = json!({"action": "approve", "reasoning": "Checked against the cited source."});
    let approval = EventBuilder::new(Kind::Custom(KIND_ACTION_RESPONSE), approval.to_string())
        .tags([
            Tag::identifier("vc-elev-old-draft"),
            Tag::parse(["e", &decided]).unwrap(),
        ])
        .sign_with_keys(&human)
        .unwrap();
    let approval: Value = serde_json::from_str(&approval.as_json()).unwrap();
    held.lock().unwrap().push(approval);

    let cases = start(&second, &graph()).await;
    until("the second cycle", &held, |e| {
        of_kind(e, KIND_PANEL_STATE)
            .iter()
            .any(|s| content(s)["frontier_size"] != 0)
    })
    .await;
    let started = Instant::now();
    let failed = loop {
        let case = cases.get("vc-elev-old-draft").await.unwrap().unwrap();
        if case.status == "failed" {
            break cases
                .latest_transition_into("vc-elev-old-draft", CaseState::Failed)
                .await;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{case:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let failed = failed.unwrap().unwrap().reason.unwrap();
    assert!(failed.contains("everybody may see"), "{failed}");

    let sent = held.lock().unwrap().clone();
    for event in &sent {
        let text = event.to_string().to_lowercase();
        assert!(!text.contains(MARK), "{event:#}");
    }
    let requests = of_kind(&sent, KIND_ACTION_REQUEST);
    let [again, new] = &requests[..] else {
        panic!("{requests:#?}");
    };
    assert_eq!(again["id"], json!(kept), "sent again as it was signed");
    let new = content(new);
    let fields = &new["fields"];
    assert_eq!(fields["name"], "Tide Table");
    assert_eq!(fields["domain"], "ports");
    assert_eq!(fields["degree"], 2);
    let mut by: Vec<&str> = fields["referenced_by"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().trim())
        .collect();
    by.sort_unstable();
    assert_eq!(by, ["Harbour", "Quay"]);
    assert!(
        new.to_string().contains("with 2 axiom references"),
        "{new:#}"
    );
    for state in of_kind(&sent, KIND_PANEL_STATE) {
        let frontier = content(&state)["frontier_size"].as_u64().unwrap();
        assert!(frontier <= 1, "{state:#}");
    }

    let case = cases.get("vc-elev-tide-table").await.unwrap().unwrap();
    let stored = case.proposal_json.to_string();
    assert!(!stored.to_lowercase().contains(MARK), "{stored}");
    assert!(
        stored.contains("referenced by 2 graph relationships"),
        "{stored}"
    );
    let receipts = of_kind(&sent, KIND_PANEL_UPDATE);
    let [receipt] = &receipts[..] else {
        panic!("{receipts:#?}");
    };
    assert_eq!(content(receipt)["case_id"], "vc-elev-late");
    for id in ["vc-elev-qzstale", "vc-elev-late"] {
        assert_eq!(cases.get(id).await.unwrap().unwrap().status, "expired");
    }
    let old = cases.get("vc-elev-qzold").await.unwrap().unwrap();
    assert_eq!(old.status, "pending", "asked about, and not sent");
}
