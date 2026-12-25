use actix::{Actor, ActorContext, AsyncContext, Handler, Message, StreamHandler};
use actix_web::{web, HttpResponse};
use actix_web_actors::ws;
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::{Duration, Instant};

use crate::actors::agent_roster_feed::RosterSource;
use crate::actors::messages::UpdateBotsGraph;
use crate::ok_json;
use crate::services::agent_source::SourceSilence;
use crate::services::agent_visualization_protocol::{
    AgentStateUpdate, AgentVisualizationProtocol, PositionUpdate,
};
use crate::services::bots_client::Agent;
use crate::AppState;

pub struct AgentVisualizationWs {
    _app_state: web::Data<AppState>,
    protocol: AgentVisualizationProtocol,
    last_heartbeat: Instant,
    _last_position_update: Instant,
    /// ADR-2066 addendum: honours the `pause_updates`/`resume_updates` client
    /// opcodes. Previously both opcodes only logged, so a client that asked for
    /// a pause kept receiving a 16 ms position stream.
    paused: bool,
}

impl AgentVisualizationWs {
    pub fn new(app_state: web::Data<AppState>) -> Self {
        Self {
            _app_state: app_state,
            protocol: AgentVisualizationProtocol::new(),
            last_heartbeat: Instant::now(),
            _last_position_update: Instant::now(),
            paused: false,
        }
    }

    /// Sends the initialisation frame, with an empty roster: the agents of the moment come from
    /// `GET /visualization/agents/snapshot` (ADR-2066 addendum).
    fn send_init_state(&self, ctx: &mut ws::WebsocketContext<Self>) {
        let init_json =
            AgentVisualizationProtocol::create_init_message("swarm-001", "hierarchical", vec![]);

        let agent_count = init_json.matches("agentId").count();
        ctx.text(init_json);
        info!(
            "Sent initialization message with {} agents to client",
            agent_count
        );
    }

    fn start_position_updates(&self, ctx: &mut ws::WebsocketContext<Self>) {
        ctx.run_interval(Duration::from_millis(16), |act, ctx| {
            if act.paused {
                return;
            }
            if let Some(update_json) = act.protocol.create_position_update() {
                ctx.text(update_json);
            }
        });
    }

    fn start_heartbeat(&self, ctx: &mut ws::WebsocketContext<Self>) {
        ctx.run_interval(Duration::from_secs(5), |act, ctx| {
            if Instant::now().duration_since(act.last_heartbeat) > Duration::from_secs(10) {
                warn!("WebSocket client heartbeat timeout, disconnecting");
                ctx.stop();
                return;
            }

            ctx.ping(b"ping");
        });
    }
}

impl Actor for AgentVisualizationWs {
    type Context = ws::WebsocketContext<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!("Agent visualization WebSocket connection established");

        ctx.address().do_send(InitConnection);

        self.start_heartbeat(ctx);

        self.start_position_updates(ctx);
    }

    fn stopped(&mut self, _: &mut Self::Context) {
        info!("Agent visualization WebSocket connection closed");
    }
}

struct InitConnection;

impl Message for InitConnection {
    type Result = ();
}

struct UpdatePositions(Vec<PositionUpdate>);

impl Message for UpdatePositions {
    type Result = ();
}

struct UpdateStates(Vec<AgentStateUpdate>);

impl Message for UpdateStates {
    type Result = ();
}

impl Handler<InitConnection> for AgentVisualizationWs {
    type Result = ();

    fn handle(&mut self, _: InitConnection, ctx: &mut Self::Context) {
        self.send_init_state(ctx);
    }
}

impl Handler<UpdatePositions> for AgentVisualizationWs {
    type Result = ();

    fn handle(&mut self, msg: UpdatePositions, _ctx: &mut Self::Context) {
        for update in msg.0 {
            self.protocol.add_position_update(update);
        }
    }
}

impl Handler<UpdateStates> for AgentVisualizationWs {
    type Result = ();

    fn handle(&mut self, msg: UpdateStates, ctx: &mut Self::Context) {
        let state_json = AgentVisualizationProtocol::create_state_update(msg.0);
        ctx.text(state_json);
    }
}

impl StreamHandler<Result<ws::Message, ws::ProtocolError>> for AgentVisualizationWs {
    fn handle(&mut self, msg: Result<ws::Message, ws::ProtocolError>, ctx: &mut Self::Context) {
        match msg {
            Ok(ws::Message::Ping(msg)) => {
                self.last_heartbeat = Instant::now();
                ctx.pong(&msg);
            }
            Ok(ws::Message::Pong(_)) => {
                self.last_heartbeat = Instant::now();
            }
            Ok(ws::Message::Text(text)) => {
                if let Ok(request) = serde_json::from_str::<ClientRequest>(&text) {
                    match request.action.as_str() {
                        "refresh" => {
                            self.send_init_state(ctx);
                        }
                        "pause_updates" => {
                            self.paused = true;
                            debug!("Paused position updates");
                        }
                        "resume_updates" => {
                            self.paused = false;
                            debug!("Resumed position updates");
                        }
                        _ => {
                            warn!("Unknown client action: {}", request.action);
                        }
                    }
                }
            }
            Ok(ws::Message::Binary(_)) => {
                warn!("Binary messages not supported");
            }
            Ok(ws::Message::Close(reason)) => {
                info!("WebSocket closing: {:?}", reason);
                ctx.close(reason);
                ctx.stop();
            }
            _ => ctx.stop(),
        }
    }
}

#[derive(Deserialize)]
struct ClientRequest {
    action: String,
}

pub async fn agent_visualization_ws(
    req: actix_web::HttpRequest,
    stream: web::Payload,
    app_state: web::Data<AppState>,
) -> Result<HttpResponse, actix_web::Error> {
    let admission = match crate::handlers::socket_flow_handler::ws_upgrade::admit(
        &req,
        app_state.nostr_service.as_ref().map(|n| n.get_ref()),
    )
    .await
    {
        Ok(admission) => admission,
        Err(refused) => return Ok(refused),
    };
    admission.start(AgentVisualizationWs::new(app_state), &req, stream)
}

pub async fn get_agent_visualization_snapshot(
    app_state: web::Data<AppState>,
) -> Result<HttpResponse, actix_web::Error> {
    let agents = match app_state.bots_client.get_agents_snapshot().await {
        Ok(agents) => agents,
        Err(e) => {
            warn!("No agent snapshot: {}", e);
            return crate::service_unavailable!("The agent roster is not available");
        }
    };

    let silent = app_state.bots_client.source_silent().await;
    Ok(HttpResponse::Ok().json(snapshot(agents, silent)?))
}

/// The initialisation message with `agents`, and beside it whether they are old. The key is only
/// here: the message of the socket, which never carries agents, stays as it is.
fn snapshot(
    agents: Vec<Agent>,
    silent: Option<SourceSilence>,
) -> Result<serde_json::Value, serde_json::Error> {
    let message =
        AgentVisualizationProtocol::create_init_message("swarm-001", "hierarchical", agents);
    let mut snapshot: serde_json::Value = serde_json::from_str(&message)?;
    snapshot["sourceSilent"] = serde_json::to_value(silent)?;
    Ok(snapshot)
}

// ---------------------------------------------------------------------------
// Mock Agent Injection
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct MockAgentDef {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub agent_type: String,
    #[serde(default = "default_active")]
    pub status: String,
}

fn default_active() -> String {
    "active".to_string()
}

#[derive(Debug, Deserialize)]
pub struct MockAgentsRequest {
    pub agents: Vec<MockAgentDef>,
}

#[derive(Debug, Serialize)]
struct MockAgentResult {
    id: String,
    edges_to: Vec<u32>,
}

/// POST /api/bots/mock-agents
///
/// Inject mock agents into the live 3D graph. Each agent is placed on a golden
/// angle spiral (radius ~30 units) and connected to 3-5 random knowledge nodes
/// with relationship edges ("reads", "modifies", "monitors"). Its name says that it is a mock,
/// on every client, and it has no figures.
pub async fn inject_mock_agents(
    auth: crate::settings::auth_extractor::AuthenticatedUser,
    req: web::Json<MockAgentsRequest>,
    app_state: web::Data<AppState>,
) -> Result<HttpResponse, actix_web::Error> {
    let agent_count = req.agents.len() as f32;

    // Gather knowledge node IDs from the existing graph so each mock agent gets a
    // real node to work on. Read via a GetGraphData message.
    let knowledge_ids: Vec<u32> = {
        use crate::actors::messages::GetGraphData;
        match app_state.graph_service_addr.send(GetGraphData).await {
            // ADR-060: targets come from the caller's view only; `edges_to` is returned.
            Ok(Ok(graph_data)) => {
                crate::handlers::graph_access::caller_view_for(&graph_data, Some(&auth.pubkey))
                    .nodes
                    .iter()
                    .filter(|n| {
                        matches!(
                            n.node_type.as_deref(),
                            Some("page") | Some("linked_page") | None
                        )
                    })
                    .map(|n| n.id)
                    .collect()
            }
            _ => vec![],
        }
    };

    let mut agents: Vec<Agent> = Vec::with_capacity(req.agents.len());
    let mut results: Vec<MockAgentResult> = Vec::with_capacity(req.agents.len());

    // Deterministic but varied seed based on agent id
    let mut pseudo_rng_state: u64 = 0xDEAD_BEEF;
    let next_rand = |state: &mut u64| -> u32 {
        *state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*state >> 33) as u32
    };

    for (i, def) in req.agents.iter().enumerate() {
        // Golden angle spiral position at radius ~30
        let golden_angle = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
        let theta = golden_angle * i as f64;
        let y_norm = if agent_count <= 1.0 {
            0.0
        } else {
            1.0 - (i as f64 / (agent_count as f64 - 1.0)) * 2.0
        };
        let radius_at_y = (1.0 - y_norm * y_norm).sqrt();
        let scale = 30.0;

        let x = (radius_at_y * theta.cos() * scale) as f32;
        let y = (y_norm * scale) as f32;
        let z = (radius_at_y * theta.sin() * scale) as f32;

        agents.push(Agent {
            id: def.id.clone(),
            name: format!("{} (mock)", def.label),
            agent_type: def.agent_type.clone(),
            status: def.status.clone(),
            x,
            y,
            z,
            cpu_usage: None,
            memory_usage: None,
            health: None,
            workload: None,
            tokens: None,
            // The roster keeps this record as it is, so an age would never grow.
            created_at: None,
            age: None,
            did_nostr: None,
        });

        // Pick 3-5 random knowledge node targets for cross-edges
        let mut edge_targets: Vec<u32> = Vec::new();
        if !knowledge_ids.is_empty() {
            let edge_count = 3 + (next_rand(&mut pseudo_rng_state) % 3) as usize; // 3..5
            for _ in 0..edge_count {
                let idx = next_rand(&mut pseudo_rng_state) as usize % knowledge_ids.len();
                let target = knowledge_ids[idx];
                if !edge_targets.contains(&target) {
                    edge_targets.push(target);
                }
            }
        }

        results.push(MockAgentResult {
            id: def.id.clone(),
            edges_to: edge_targets,
        });
    }

    // Mock agents are embodied like every agent (ADR-2142 amendment 2026-11-01): the
    // real-agent producer sends their `0x23` presence frames, each working on the first
    // knowledge node picked for it. Nothing touches the graph or Oxigraph.
    let targets: Vec<(String, u32)> = results
        .iter()
        .filter_map(|r| r.edges_to.first().map(|&t| (r.id.clone(), t)))
        .collect();
    app_state.graph_service_addr.do_send(UpdateBotsGraph {
        source: RosterSource::Mock,
        agents,
        targets,
    });

    info!("Injected {} mock agents into the roster", results.len());

    ok_json!(json!({
        "success": true,
        "injected": results.len(),
        "agents": results.iter().map(|r| json!({
            "id": r.id,
            "edges_to_knowledge": r.edges_to,
        })).collect::<Vec<_>>(),
    }))
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/visualization")
            .route("/agents/ws", web::get().to(agent_visualization_ws))
            .route(
                "/agents/snapshot",
                web::get().to(get_agent_visualization_snapshot),
            ),
    );
    // Mock agent injection — outside /visualization scope, under /bots (no /api prefix;
    // this configure_routes is called inside the /api scope in main.rs)
    cfg.route("/bots/mock-agents", web::post().to(inject_mock_agents));
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{http::StatusCode, test, App};

    #[::core::prelude::v1::test]
    fn the_snapshot_says_when_its_source_is_silent_and_null_when_not() {
        assert_eq!(
            snapshot(vec![], None).unwrap().get("sourceSilent"),
            Some(&json!(null))
        );
        let silent = SourceSilence {
            last_answer: chrono::DateTime::from_timestamp(1_796_083_200, 0).unwrap(),
            every_source: true,
        };
        let said = snapshot(vec![], Some(silent)).unwrap();
        assert_eq!(
            said["sourceSilent"],
            json!({ "lastAnswer": "2026-12-01T00:00:00Z", "everySource": true })
        );
        assert!(said["agents"].is_array(), "{said}");
    }

    /// It said "initialization started" and started nothing (ADR-2238).
    #[actix_rt::test]
    async fn no_route_claims_to_start_a_swarm() {
        let app = test::init_service(App::new().configure(configure_routes)).await;
        let body = json!({ "topology": "mesh", "max_agents": 1, "agent_types": [] });
        let request = test::TestRequest::post().uri("/visualization/swarm/initialize");
        let reply = test::call_service(&app, request.set_json(body).to_request()).await;
        assert_eq!(reply.status(), StatusCode::NOT_FOUND);
    }
}
