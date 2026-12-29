use crate::actors::agent_monitor_actor::decide_bots_graph_emit;
use crate::actors::agent_roster_feed::RosterSource;
use crate::actors::graph_service_supervisor::GraphServiceSupervisor;
use crate::actors::messages::UpdateBotsGraph;
use crate::services::agent_source::{silence, SourceLog, SourceSilence};
use crate::services::agent_visualization_protocol::{McpServerType, MultiMcpAgentStatus};
use crate::utils::mcp_connection::call_agent_spawn;
use crate::utils::mcp_tcp_client::{create_mcp_client, McpTcpClient};
use crate::utils::time;
use actix::{Addr, Recipient};
use anyhow::Result;
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;

/// One agent of a roster. A figure is `None` when its producer did not tell it: unknown, not zero.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agent {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub agent_type: String,
    pub status: String,
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
    #[serde(default)]
    pub z: f32,
    #[serde(default, deserialize_with = "told_percentage")]
    pub cpu_usage: Option<f32>,
    #[serde(default, deserialize_with = "told_percentage")]
    pub health: Option<f32>,
    /// A fraction, 0 to 1.
    #[serde(default, deserialize_with = "told_fraction")]
    pub workload: Option<f32>,
    #[serde(default, deserialize_with = "told_percentage")]
    pub memory_usage: Option<f32>,
    /// Tokens used so far.
    pub tokens: Option<u64>,
    #[serde(rename = "createdAt", skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub age: Option<u64>,
    /// Sovereign identity (`did:nostr:<hex>`), minted by the agent runtime at spawn and
    /// carried here to every client surface (COM-14, ADR-125). `None` until
    /// the agent runtime attaches it. Populated only after a `uri::did_nostr()` round-trip
    /// (see [`validate_did_nostr`]); the trust key that supersedes `id`
    /// (`task_id`) once verified (WP-1, DDD invariant 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub did_nostr: Option<String>,
}

/// Accept a claimed `did:nostr` only if it round-trips through the canonical
/// `uri::did_nostr()` primitive (ADR-125 I1): a `ParsedUri::DidNostr` whose
/// re-minted form equals the claim. A malformed or non-DID claim is dropped to
/// `None` rather than carried onto a trusted surface (WP-1, invariant 2). This
/// is the well-formedness gate at carry time; control of the key is proven
/// separately by the Schnorr challenge in `nostr_identity_verifier`.
pub(crate) fn validate_did_nostr(claimed: &str) -> Option<String> {
    match crate::uri::parse(claimed) {
        Ok(crate::uri::ParsedUri::DidNostr { pubkey }) => crate::uri::did_nostr(&pubkey)
            .ok()
            .filter(|minted| minted == claimed),
        _ => {
            warn!("dropping malformed did:nostr claim on agent record: {claimed}");
            None
        }
    }
}

/// `told` if it can be a percentage. One below 0 or above 100 tells nothing.
pub(crate) fn percentage(told: f32) -> Option<f32> {
    (0.0..=100.0).contains(&told).then_some(told)
}

fn told_percentage<'de, D: serde::Deserializer<'de>>(told: D) -> Result<Option<f32>, D::Error> {
    Ok(Option::<f32>::deserialize(told)?.and_then(percentage))
}

fn told_fraction<'de, D: serde::Deserializer<'de>>(told: D) -> Result<Option<f32>, D::Error> {
    Ok(Option::<f32>::deserialize(told)?.filter(|v| (0.0..=1.0).contains(v)))
}

/// `seconds` (Unix) if an agent can have been made then: this century and not in the future, but
/// for a producer's clock that is some minutes ahead. A time in another unit falls outside.
pub(crate) fn plausible_time(seconds: i64) -> Option<i64> {
    const CENTURY: i64 = 946_684_800;
    const CLOCK_AHEAD: i64 = 300;
    (CENTURY..=time::timestamp_seconds() + CLOCK_AHEAD)
        .contains(&seconds)
        .then_some(seconds)
}

/// Milliseconds since `created_at` (Unix seconds); 0 when the producer's clock is ahead.
pub(crate) fn age_ms(created_at: i64) -> u64 {
    (time::timestamp_seconds() - created_at).max(0) as u64 * 1000
}

impl From<MultiMcpAgentStatus> for Agent {
    fn from(mcp_agent: MultiMcpAgentStatus) -> Self {
        Agent {
            id: mcp_agent.agent_id,
            name: mcp_agent.name,
            agent_type: mcp_agent.agent_type,
            status: mcp_agent.status,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            cpu_usage: mcp_agent.performance.cpu_usage,
            health: mcp_agent.performance.health_score,
            workload: mcp_agent.performance.activity_level.map(|a| a / 100.0),
            memory_usage: mcp_agent.performance.memory_usage,
            tokens: mcp_agent.performance.token_usage,
            created_at: mcp_agent
                .created_at
                .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                .map(|dt| dt.to_rfc3339()),
            age: mcp_agent.created_at.map(age_ms),
            // Carry the runtime-minted DID onto the trusted Agent form, gated on
            // a uri::did_nostr() round-trip (WP-1). Absent/malformed → None.
            did_nostr: mcp_agent.did_nostr.as_deref().and_then(validate_did_nostr),
        }
    }
}

#[derive(Clone)]
pub struct BotsClient {
    /// `None` when no MCP server is configured
    /// ([`crate::services::integration_config::mcp_target`]): the client then
    /// never connects or polls, and reports itself unconfigured.
    mcp_client: Option<McpTcpClient>,
    /// Who hears of the roster.
    roster: Option<Recipient<UpdateBotsGraph>>,
    poll_every: Duration,
    agents: Arc<RwLock<Vec<Agent>>>,
    /// Tracks the real MCP connection state (ADR-2088) — set true only after a
    /// successful `test_connection()`, cleared on any subsequent failure so
    /// `get_status()` never reports a constant.
    connected: Arc<AtomicBool>,
    /// What the polls and the attempts to connect brought.
    source: Arc<RwLock<SourceLog>>,
}

impl BotsClient {
    /// A client for the MCP server configured in the environment, if any.
    pub fn new() -> Self {
        Self::for_target(crate::services::integration_config::mcp_target(
            crate::services::integration_config::process_env,
        ))
    }

    /// A client for `target` (`None`: not configured).
    pub fn for_target(target: Option<(String, u16)>) -> Self {
        let mcp_client =
            target.map(|(host, port)| create_mcp_client(&McpServerType::ClaudeFlow, &host, port));
        Self {
            mcp_client,
            roster: None,
            poll_every: Duration::from_secs(2),
            agents: Arc::new(RwLock::new(Vec::new())),
            connected: Arc::new(AtomicBool::new(false)),
            source: Arc::new(RwLock::new(SourceLog::new())),
        }
    }

    pub fn with_graph_service(graph_addr: Addr<GraphServiceSupervisor>) -> Self {
        let mut client = Self::new();
        client.roster = Some(graph_addr.recipient());
        client
    }

    /// Whether an MCP server is configured at all.
    pub fn is_configured(&self) -> bool {
        self.mcp_client.is_some()
    }

    fn client(&self) -> Result<&McpTcpClient> {
        self.mcp_client
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("the MCP server is not configured (set MCP_HOST)"))
    }

    pub async fn connect(&self, _bots_url: &str) -> Result<()> {
        let mcp_client = self.client()?;
        info!(
            "Initializing MCP connection to {}:{}",
            mcp_client.host, mcp_client.port
        );

        match mcp_client.test_connection().await {
            Ok(true) => {
                info!("MCP server is reachable");
                self.connected.store(true, Ordering::SeqCst);

                match mcp_client.initialize_session().await {
                    Ok(_) => {
                        info!("MCP session initialized successfully");
                    }
                    Err(e) => {
                        warn!("Failed to initialize MCP session: {}", e);
                    }
                }
            }
            Ok(false) => {
                warn!("MCP server is not reachable");
                self.source.write().await.failed();
                self.connected.store(false, Ordering::SeqCst);
                return Err(anyhow::anyhow!("MCP server is not reachable"));
            }
            Err(e) => {
                error!("Failed to test MCP connection: {}", e);
                self.source.write().await.failed();
                self.connected.store(false, Ordering::SeqCst);
                return Err(anyhow::anyhow!("Failed to test MCP connection: {}", e));
            }
        }

        self.start_polling().await;

        Ok(())
    }

    async fn start_polling(&self) {
        let Some(mcp_client) = self.mcp_client.clone() else {
            return;
        };
        let roster = self.roster.clone();
        let agents = self.agents.clone();
        let source = self.source.clone();
        let poll_every = self.poll_every;

        tokio::spawn(async move {
            let mut interval = tokio::time::interval(poll_every);
            let mut listed = false;
            let mut empty_answers = 0;

            loop {
                interval.tick().await;

                let told: Vec<Agent> = match mcp_client.query_agent_list().await {
                    Ok(told) => told.into_iter().map(Agent::from).collect(),
                    Err(e) => {
                        debug!("Failed to query agents from MCP: {}", e);
                        source.write().await.failed();
                        // It may be restarting: what it said before no longer counts.
                        empty_answers = 0;
                        continue;
                    }
                };
                source.write().await.answered();

                // A server that still loads answers with an empty list as well, and nothing in
                // the answer tells the two apart. So the agents leave with the second in a row.
                let decision = decide_bots_graph_emit(told.len(), listed, empty_answers);
                listed = decision.next_last_emit_nonempty;
                empty_answers = decision.next_consecutive_empty;
                if !decision.send {
                    continue;
                }
                info!("The MCP server lists {} agents", told.len());
                *agents.write().await = told.clone();
                if let Some(ref roster) = roster {
                    roster.do_send(UpdateBotsGraph {
                        source: RosterSource::Mcp,
                        agents: told,
                        targets: Vec::new(),
                    });
                }
            }
        });
    }

    pub async fn get_agents_snapshot(&self) -> Result<Vec<Agent>> {
        let agents = self.agents.read().await;
        Ok(agents.clone())
    }

    /// What its source's polls brought; `None` when no MCP server is configured.
    pub async fn source(&self) -> Option<SourceLog> {
        match self.mcp_client {
            Some(_) => Some(self.source.read().await.clone()),
            None => None,
        }
    }

    /// Whether the agents of [`Self::get_agents_snapshot`] are old, their source being silent.
    pub async fn source_silent(&self) -> Option<SourceSilence> {
        silence(self.source().await.as_slice(), time::now())
    }

    pub async fn get_status(&self) -> Result<serde_json::Value> {
        // The flag is of the first connection; the server can have gone since.
        let connected =
            self.connected.load(Ordering::SeqCst) && self.source.read().await.answers(time::now());
        let agents = self.agents.read().await;

        Ok(serde_json::json!({
            "connected": connected,
            "configured": self.mcp_client.is_some(),
            "host": self.mcp_client.as_ref().map(|c| c.host.clone()),
            "port": self.mcp_client.as_ref().map(|c| c.port),
            "agent_count": agents.len(),
            "agents": agents.iter().map(|a| {
                serde_json::json!({
                    "id": a.id,
                    "name": a.name,
                    "type": a.agent_type,
                    "status": a.status
                })
            }).collect::<Vec<_>>()
        }))
    }

    pub async fn test_connection(&self) -> Result<bool> {
        let Some(mcp_client) = self.mcp_client.as_ref() else {
            return Ok(false);
        };
        match mcp_client.test_connection().await {
            Ok(result) => Ok(result),
            Err(e) => Err(anyhow::anyhow!("Connection test failed: {}", e)),
        }
    }

    pub async fn spawn_agent_mcp(&self, agent_type: &str, swarm_id: &str) -> Result<String> {
        info!(
            "Spawning MCP agent: type={}, swarm={}",
            agent_type, swarm_id
        );

        let mcp_client = self.client()?;
        let port_str = mcp_client.port.to_string();
        match call_agent_spawn(&mcp_client.host, &port_str, agent_type, swarm_id).await {
            Ok(response) => {
                let agent_id = if let Some(content) = response.get("content") {
                    if let Some(agent_data) = content.get("agent_id") {
                        agent_data.as_str().unwrap_or("unknown").to_string()
                    } else if let Some(result) = content.get("result") {
                        result.as_str().unwrap_or("mcp_agent").to_string()
                    } else {
                        format!("mcp_{}_{}", agent_type, swarm_id)
                    }
                } else {
                    format!("mcp_{}_{}", agent_type, swarm_id)
                };

                info!(
                    "Successfully spawned MCP agent {} of type {}",
                    agent_id, agent_type
                );
                Ok(agent_id)
            }
            Err(e) => {
                error!("Failed to spawn MCP agent: {}", e);
                Err(anyhow::anyhow!("MCP agent spawn failed: {}", e))
            }
        }
    }
}

impl Default for BotsClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actors::agent_roster_feed::RosterFeed;
    use crate::utils::binary_protocol::AgentActionEvent;

    /// A roster sent without figures (`POST /api/bots/update`) stays without: null, and the keys
    /// are there.
    #[test]
    fn figures_a_producer_leaves_out_are_null() {
        let sent = serde_json::json!({ "id": "a", "name": "A", "type": "coder", "status": "idle" });
        let agent: Agent = serde_json::from_value(sent).unwrap();
        let said = serde_json::to_value(&agent).unwrap();
        for key in ["cpu_usage", "memory_usage", "health", "workload", "tokens"] {
            assert_eq!(said.get(key), Some(&serde_json::Value::Null), "{key}");
        }
    }

    /// A producer that posts its roster is a source like any other.
    #[test]
    fn a_percentage_out_of_range_is_unknown() {
        let read = |figure: f32, workload: f32| -> Agent {
            serde_json::from_value(serde_json::json!({
                "id": "a", "name": "A", "type": "coder", "status": "idle",
                "cpu_usage": figure, "memory_usage": figure, "health": figure, "workload": workload,
            }))
            .unwrap()
        };
        let figures = |a: Agent| [a.cpu_usage, a.memory_usage, a.health, a.workload];
        for (figure, workload) in [(0.0, 0.0), (100.0, 1.0)] {
            let (f, w) = (Some(figure), Some(workload));
            assert_eq!(figures(read(figure, workload)), [f, f, f, w]);
        }
        for (figure, workload) in [(-1.0, -0.1), (100.5, 1.5)] {
            assert_eq!(figures(read(figure, workload)), [None; 4], "{figure}");
        }
    }

    /// A client that polls fast and tries once, of a server that gives `answers` in turn, then the
    /// last of them for ever: the ids it lists, or `None` for no answer at all.
    async fn client_of(
        mut answers: Vec<Option<Vec<&'static str>>>,
    ) -> (BotsClient, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut client = BotsClient::for_target(Some(("127.0.0.1".to_string(), port)));
        client.mcp_client = client
            .mcp_client
            .map(|c| c.with_retry_config(0, Duration::ZERO));
        client.poll_every = Duration::from_millis(20);
        let server = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let mut stream = BufReader::new(stream);
                let mut asked = String::new();
                if stream.read_line(&mut asked).await.unwrap_or(0) == 0 {
                    continue;
                }
                let answer = match answers.len() {
                    1 => answers[0].clone(),
                    _ => answers.remove(0),
                };
                let Some(ids) = answer else { continue };
                let agents: Vec<_> = ids
                    .iter()
                    .map(|id| serde_json::json!({ "id": id, "name": id, "status": "active" }))
                    .collect();
                let text = serde_json::json!({ "agents": agents }).to_string();
                let reply = serde_json::json!({ "jsonrpc": "2.0", "id": 1,
                    "result": { "content": [{ "type": "text", "text": text }] } });
                let _ = stream.write_all(format!("{reply}\n").as_bytes()).await;
            }
        });
        (client, server)
    }

    /// With the server gone the last agents stay, and are said to be old.
    #[tokio::test]
    async fn agents_of_a_server_that_went_are_said_to_be_old() {
        let (client, server) = client_of(vec![Some(vec!["a"])]).await;
        client.connected.store(true, Ordering::SeqCst);
        client.start_polling().await;
        let step = Duration::from_millis(50);
        while client.get_agents_snapshot().await.unwrap().is_empty() {
            tokio::time::sleep(step).await;
        }
        assert_eq!(client.source_silent().await, None);
        assert_eq!(client.get_status().await.unwrap()["connected"], true);

        server.abort();
        let _ = server.await;
        // Told by the polls that fail, not only once patience runs out.
        let silent = async {
            loop {
                match client.source_silent().await {
                    Some(said) => break said,
                    None => tokio::time::sleep(step).await,
                }
            }
        };
        let said = tokio::time::timeout(Duration::from_secs(20), silent)
            .await
            .expect("failed polls are silence");
        assert!(said.every_source, "{said:?}");
        assert_eq!(client.get_agents_snapshot().await.unwrap().len(), 1);
        assert_eq!(client.get_status().await.unwrap()["connected"], false);
    }

    /// The default configuration names a server where nothing may listen.
    #[tokio::test]
    async fn a_server_that_never_answers_is_not_connected_and_not_silent() {
        let (client, server) = client_of(vec![None]).await;
        client.connected.store(true, Ordering::SeqCst);
        client.start_polling().await;
        let failing = async {
            while client.source.read().await.answers(time::now()) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let failed = tokio::time::timeout(Duration::from_secs(20), failing).await;
        failed.expect("the polls fail");
        assert_eq!(client.source_silent().await, None);
        assert_eq!(client.get_status().await.unwrap()["connected"], false);
        server.abort();
    }

    /// The real-agent producer without its sockets: it keeps the frames that would go out.
    struct Frames {
        feed: RosterFeed,
        out: tokio::sync::mpsc::UnboundedSender<(usize, Vec<AgentActionEvent>)>,
    }

    impl actix::Actor for Frames {
        type Context = actix::Context<Self>;
    }

    impl actix::Handler<UpdateBotsGraph> for Frames {
        type Result = ();
        fn handle(&mut self, m: UpdateBotsGraph, _: &mut Self::Context) {
            let frames = self.feed.apply(m.source, &m.agents, &m.targets, 2_000);
            let _ = self.out.send((m.agents.len(), frames));
        }
    }

    #[actix::test]
    async fn agents_leave_with_the_second_empty_answer_and_nobody_else_does() {
        use actix::Actor;

        let mut feed = RosterFeed::new();
        let others = [
            (RosterSource::ManagementApi, "task"),
            (RosterSource::Rest, "posted"),
            (RosterSource::Mock, "mock"),
        ];
        for (source, id) in others {
            let agent =
                serde_json::json!({ "id": id, "name": id, "type": "coder", "status": "active" });
            feed.apply(
                source,
                &[serde_json::from_value(agent).unwrap()],
                &[],
                1_000,
            );
        }

        let both = || Some(vec!["a", "b"]);
        let empty = || Some(vec![]);
        // One empty answer; two with a failure between them; then two in a row, and more.
        let (mut client, server) = client_of(vec![
            both(),
            empty(),
            both(),
            empty(),
            None,
            empty(),
            both(),
            empty(),
        ])
        .await;
        let (out, mut heard) = tokio::sync::mpsc::unbounded_channel();
        client.roster = Some(Frames { feed, out }.start().recipient());
        client.start_polling().await;

        let mut told = Vec::new();
        while told.last().is_none_or(|(agents, _)| *agents > 0) {
            let next = tokio::time::timeout(Duration::from_secs(20), heard.recv());
            told.push(next.await.expect("the agents leave").unwrap());
        }
        let agents: Vec<usize> = told.iter().map(|(agents, _)| *agents).collect();
        assert_eq!(
            agents,
            [2, 2, 2, 0],
            "nobody leaves before the last answers"
        );
        let said: Vec<(String, String)> = told
            .iter()
            .flat_map(|(_, frames)| frames)
            .map(|frame| {
                let said: serde_json::Value = serde_json::from_slice(&frame.payload).unwrap();
                let word = |key: &str| said[key].as_str().unwrap().to_string();
                (word("name"), word("state"))
            })
            .collect();
        let want = [
            ("a", "working"),
            ("b", "working"),
            ("a", "done"),
            ("b", "done"),
        ];
        assert_eq!(said, want.map(|(n, s)| (n.to_string(), s.to_string())));
        assert!(client.get_agents_snapshot().await.unwrap().is_empty());

        // Ten more empty answers say nothing more.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(heard.try_recv().is_err());
        server.abort();
    }

    /// ADR-2088: `get_status()` must report the client's resolved host/port,
    /// never the old hardcoded "agentic-workstation":9090 literal.
    #[tokio::test]
    async fn get_status_reports_resolved_host_and_port_not_literals() {
        let client = BotsClient::for_target(Some(("mcp.test".to_string(), 9600)));
        let status = client
            .get_status()
            .await
            .expect("get_status should not fail");

        assert_eq!(status["configured"], serde_json::json!(true));
        assert_eq!(status["host"], serde_json::json!("mcp.test"));
        assert_eq!(status["port"], serde_json::json!(9600u16));
        assert_ne!(
            status["host"],
            serde_json::json!("agentic-workstation"),
            "get_status must not report the old hardcoded host literal"
        );
        assert_ne!(
            status["port"],
            serde_json::json!(9090u16),
            "get_status must not report the old hardcoded port literal"
        );
    }

    /// ADR-2088: `connected` must reflect tracked connection state, never a
    /// constant `true`. A freshly constructed client (connect() not yet run)
    /// must report false; flipping the tracked flag must change the report.
    #[tokio::test]
    async fn get_status_reflects_actual_connection_state_not_a_constant() {
        let client = BotsClient::for_target(Some(("mcp.test".to_string(), 9500)));

        let status = client
            .get_status()
            .await
            .expect("get_status should not fail");
        assert_eq!(status["connected"], serde_json::json!(false));

        client.connected.store(true, Ordering::SeqCst);
        let status = client
            .get_status()
            .await
            .expect("get_status should not fail");
        assert_eq!(status["connected"], serde_json::json!(true));
    }

    /// VCS-02: with no MCP server configured there is no default host; the
    /// client says so and never dials anything.
    #[tokio::test]
    async fn unconfigured_client_reports_it_and_never_connects() {
        let client = BotsClient::for_target(None);
        assert!(!client.is_configured());
        let status = client.get_status().await.unwrap();
        assert_eq!(status["configured"], serde_json::json!(false));
        assert_eq!(status["host"], serde_json::Value::Null);
        assert!(!client.test_connection().await.unwrap());
        let err = client.connect("").await.unwrap_err().to_string();
        assert!(
            err.contains(crate::services::integration_config::MCP_VARIABLES[0]),
            "{err}"
        );
        assert!(client.spawn_agent_mcp("coder", "s").await.is_err());
    }
}
