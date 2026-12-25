//! MCP TCP Client Implementation
//!
//! This module provides a TCP client for connecting to MCP (Model Context Protocol) servers
//! and executing agent discovery queries. It replaces mock data with real TCP connections.

use log::{debug, error, info, warn};
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

use crate::services::agent_visualization_protocol::{
    AgentExtendedMetadata, AgentPerformanceData, McpServerInfo, McpServerType, MultiMcpAgentStatus,
    SwarmTopologyData, TopologyPosition,
};
use crate::services::bots_client::{percentage, plausible_time};
use crate::utils::json::{from_json, to_json};
use crate::utils::time;

#[derive(Debug, Clone)]
pub struct McpTcpClient {
    pub host: String,
    pub port: u16,
    pub timeout: Duration,
    pub max_retries: u32,
    pub retry_delay: Duration,
}

#[derive(Debug)]
pub struct McpConnectionPool {
    servers: Arc<Mutex<HashMap<String, McpTcpClient>>>,
    max_connections_per_server: usize,
}

static CONNECTION_POOL: Lazy<McpConnectionPool> = Lazy::new(|| McpConnectionPool::new(5));

#[derive(Debug, serde::Serialize)]
struct McpRequest {
    jsonrpc: String,
    method: String,
    params: Value,
    id: u64,
}

#[derive(Debug, serde::Deserialize)]
struct McpResponse {
    // Required JSON-RPC 2.0 envelope member; a reply without it fails to parse.
    #[allow(dead_code)]
    jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<McpError>,
    // Required JSON-RPC 2.0 envelope member; a reply without it fails to parse.
    #[allow(dead_code)]
    id: u64,
}

#[derive(Debug, serde::Deserialize)]
struct McpError {
    code: i32,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
}

impl McpTcpClient {
    pub fn new(host: String, port: u16) -> Self {
        Self {
            host,
            port,
            timeout: Duration::from_secs(10),
            max_retries: 3,
            retry_delay: Duration::from_millis(500),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_retry_config(mut self, max_retries: u32, retry_delay: Duration) -> Self {
        self.max_retries = max_retries;
        self.retry_delay = retry_delay;
        self
    }

    async fn connect(&self) -> Result<TcpStream, Box<dyn std::error::Error + Send + Sync>> {
        let addr_str = format!("{}:{}", self.host, self.port);
        debug!(
            "Connecting to MCP server at {} with {} retries",
            addr_str, self.max_retries
        );

        let mut last_error = None;

        for attempt in 0..=self.max_retries {
            match tokio::time::timeout(self.timeout, TcpStream::connect(&addr_str)).await {
                Ok(Ok(stream)) => {
                    if let Err(e) = stream.set_nodelay(true) {
                        warn!("Failed to set TCP_NODELAY: {}", e);
                    }

                    if attempt > 0 {
                        info!(
                            "Successfully connected to MCP server at {}:{} on attempt {}",
                            self.host,
                            self.port,
                            attempt + 1
                        );
                    } else {
                        debug!(
                            "Successfully connected to MCP server at {}:{}",
                            self.host, self.port
                        );
                    }
                    return Ok(stream);
                }
                Ok(Err(e)) => {
                    last_error = Some(format!("Connection error: {}", e));
                }
                Err(_) => {
                    last_error = Some("Connection timeout".to_string());
                }
            }

            if attempt < self.max_retries {
                warn!(
                    "Connection attempt {} failed, retrying in {:?}: {}",
                    attempt + 1,
                    self.retry_delay,
                    last_error.as_ref().expect("Expected value to be present")
                );
                tokio::time::sleep(self.retry_delay).await;
            }
        }

        Err(format!(
            "Failed to connect after {} attempts: {}",
            self.max_retries + 1,
            last_error.unwrap_or_else(|| "Unknown error".to_string())
        )
        .into())
    }

    async fn send_request(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let mut last_error = None;

        for attempt in 0..=self.max_retries {
            match self.try_send_request(method, params.clone()).await {
                Ok(result) => {
                    if attempt > 0 {
                        info!("Request succeeded on attempt {}", attempt + 1);
                    }
                    return Ok(result);
                }
                Err(e) => {
                    last_error = Some(e);
                    if attempt < self.max_retries {
                        warn!(
                            "Request attempt {} failed, retrying: {}",
                            attempt + 1,
                            last_error.as_ref().expect("Expected value to be present")
                        );
                        tokio::time::sleep(self.retry_delay).await;
                    }
                }
            }
        }

        Err(format!(
            "Request failed after {} attempts: {}",
            self.max_retries + 1,
            last_error.unwrap_or_else(|| "Unknown error".into())
        )
        .into())
    }

    async fn send_tool_call(
        &self,
        tool_name: &str,
        arguments: Value,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let wrapped_params = json!({
            "name": tool_name,
            "arguments": arguments
        });

        debug!(
            "Sending tool call '{}' with arguments: {}",
            tool_name, arguments
        );

        let response = self.send_request("tools/call", wrapped_params).await?;

        if let Some(content) = response.get("content") {
            if let Some(content_array) = content.as_array() {
                if let Some(first_content) = content_array.first() {
                    if let Some(text) = first_content.get("text").and_then(|t| t.as_str()) {
                        match serde_json::from_str::<Value>(text) {
                            Ok(parsed) => {
                                debug!("Parsed tool response: {}", parsed);
                                return Ok(parsed);
                            }
                            Err(e) => {
                                warn!("Failed to parse tool response JSON: {}", e);
                                return Err(format!("Failed to parse tool response: {}", e).into());
                            }
                        }
                    }
                }
            }
        }

        Err("Invalid tool call response format".into())
    }

    async fn try_send_request(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let mut stream = self.connect().await?;

        let request = McpRequest {
            jsonrpc: "2.0".to_string(),
            method: method.to_string(),
            params,
            id: time::timestamp_millis() as u64,
        };

        let request_json =
            to_json(&request).map_err(|e| format!("Failed to serialize request: {}", e))?;
        debug!("Sending MCP request: {}", request_json);

        let request_data = format!("{}\n", request_json);
        stream
            .write_all(request_data.as_bytes())
            .await
            .map_err(|e| format!("Failed to send request: {}", e))?;
        stream
            .flush()
            .await
            .map_err(|e| format!("Failed to flush stream: {}", e))?;

        let response_str = self.read_response(&mut stream).await?;
        debug!("Received MCP response: {}", response_str.trim());

        let response: McpResponse = from_json(response_str.trim())
            .map_err(|e| format!("Failed to parse response: {}", e))?;

        if let Some(error) = response.error {
            return Err(format!(
                "MCP Error {}: {} (data: {:?})",
                error.code, error.message, error.data
            )
            .into());
        }

        response
            .result
            .ok_or_else(|| "No result in MCP response".into())
    }

    async fn read_response(
        &self,
        stream: &mut TcpStream,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let mut reader = BufReader::new(stream);
        let mut response_line = String::new();

        match tokio::time::timeout(self.timeout, reader.read_line(&mut response_line)).await {
            Ok(Ok(bytes_read)) => {
                if bytes_read == 0 {
                    return Err("Connection closed without response".into());
                }
                debug!("Read {} bytes from MCP server", bytes_read);
                Ok(response_line)
            }
            Ok(Err(e)) => Err(format!("Read error: {}", e).into()),
            Err(_) => Err("Read timeout".into()),
        }
    }

    pub async fn query_agent_list(
        &self,
    ) -> Result<Vec<MultiMcpAgentStatus>, Box<dyn std::error::Error + Send + Sync>> {
        debug!("Querying agent list from MCP server");

        let params = json!({
            "filter": "all",
            "include_metadata": true
        });

        let result = self.send_tool_call("agent_list", params).await?;
        debug!("Agent list response: {}", result);

        let agents = self.parse_agent_list_response(&result)?;
        info!(
            "Successfully retrieved {} agents from MCP server",
            agents.len()
        );

        Ok(agents)
    }

    pub async fn query_swarm_status(
        &self,
    ) -> Result<SwarmTopologyData, Box<dyn std::error::Error + Send + Sync>> {
        debug!("Querying swarm status from MCP server");

        let params = json!({
            "include_topology": true,
            "include_performance": true
        });

        let result = self.send_tool_call("swarm_status", params).await?;
        debug!("Swarm status response: {}", result);

        let topology = self.parse_swarm_topology_response(&result)?;
        info!("Successfully retrieved swarm topology from MCP server");

        Ok(topology)
    }

    pub async fn query_server_info(
        &self,
    ) -> Result<McpServerInfo, Box<dyn std::error::Error + Send + Sync>> {
        debug!("Querying server info from MCP server");

        let params = json!({});

        let result = self.send_tool_call("server_info", params).await?;
        debug!("Server info response: {}", result);

        let server_info = self.parse_server_info_response(&result)?;
        info!("Successfully retrieved server info from MCP server");

        Ok(server_info)
    }

    /// Store a value into RuVector via the claude-flow `memory_store` MCP tool
    /// (ADR-114 seed-leg substrate: xinference `bge-small-en-v1.5` 384-dim HNSW).
    /// This is the mandated write path — the embedding pipeline runs behind
    /// `memory_store`; a raw SQL INSERT would bypass it (agentbox CLAUDE.md).
    /// Returns the raw tool result on success.
    pub async fn memory_store(
        &self,
        namespace: &str,
        key: &str,
        value: &str,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        let params = json!({
            "namespace": namespace,
            "key": key,
            "value": value,
        });
        debug!(
            "memory_store ns='{}' key='{}' ({} bytes)",
            namespace,
            key,
            value.len()
        );
        self.send_tool_call("memory_store", params).await
    }

    /// Semantic-search a RuVector namespace via the claude-flow `memory_search`
    /// MCP tool. Used by the ADR-119 liveness canary to prove the seed index is
    /// live and readable. Returns the raw tool result (caller extracts hits).
    pub async fn memory_search(
        &self,
        namespace: &str,
        query: &str,
        limit: usize,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        // min_score 0: the canary proves the index is live and populated, not
        // that the probe query is a good match; the server's relevance floor
        // (default 0.55) would otherwise report a healthy index as EMPTY.
        let params = json!({
            "namespace": namespace,
            "query": query,
            "limit": limit,
            "min_score": 0.0,
        });
        debug!(
            "memory_search ns='{}' query='{}' limit={}",
            namespace, query, limit
        );
        self.send_tool_call("memory_search", params).await
    }

    fn parse_agent_list_response(
        &self,
        response: &Value,
    ) -> Result<Vec<MultiMcpAgentStatus>, Box<dyn std::error::Error + Send + Sync>> {
        let agents_array = response
            .get("agents")
            .and_then(|a| a.as_array())
            .ok_or("No 'agents' array in response")?;

        let mut agents = Vec::new();

        for agent_data in agents_array {
            match self.parse_single_agent(agent_data) {
                Ok(agent) => agents.push(agent),
                Err(e) => {
                    warn!("Failed to parse agent data: {}", e);
                    continue;
                }
            }
        }

        // An empty list means that every agent has left; a list nobody can read does not.
        if agents.is_empty() && !agents_array.is_empty() {
            return Err("None of the agents in the response can be read".into());
        }
        Ok(agents)
    }

    fn parse_single_agent(
        &self,
        agent_data: &Value,
    ) -> Result<MultiMcpAgentStatus, Box<dyn std::error::Error + Send + Sync>> {
        let agent_id = agent_data
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or("Missing agent ID")?
            .to_string();

        let name = agent_data
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&agent_id)
            .to_string();

        let agent_type = agent_data
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();

        let status = agent_data
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();

        let swarm_id = agent_data
            .get("swarm_id")
            .and_then(|v| v.as_str())
            .unwrap_or("default")
            .to_string();

        let capabilities = agent_data
            .get("capabilities")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        let performance = self.parse_performance_data(agent_data.get("performance"))?;

        let metadata = self.parse_agent_metadata(agent_data.get("metadata"))?;

        let neural_info = agent_data
            .get("neural")
            .map(|neural_data| self.parse_neural_data(neural_data))
            .transpose()?;

        // COM-14: consume the agentbox-minted did:nostr from the agent record if
        // present, else None. Accept both the snake_case wire key and a camelCase
        // fallback; validation to the trusted form happens at the Agent carry
        // boundary (Agent::from), not here.
        let did_nostr = agent_data
            .get("did_nostr")
            .or_else(|| agent_data.get("didNostr"))
            .and_then(|v| v.as_str())
            .map(String::from);

        Ok(MultiMcpAgentStatus {
            agent_id,
            swarm_id,
            server_source: McpServerType::ClaudeFlow,
            name,
            agent_type,
            status,
            capabilities,
            metadata,
            performance,
            neural_info,
            created_at: told_time(agent_data, ["created_at", "createdAt"]),
            last_active: told_time(agent_data, ["last_active", "lastActive"]),
            did_nostr,
        })
    }

    fn parse_performance_data(
        &self,
        perf_data: Option<&Value>,
    ) -> Result<AgentPerformanceData, Box<dyn std::error::Error + Send + Sync>> {
        let default_json = json!({});
        let perf = perf_data.unwrap_or(&default_json);

        // What the server does not tell stays unknown.
        let float = |key: &str| perf.get(key).and_then(|v| v.as_f64()).map(|v| v as f32);
        let percent = |key: &str| float(key).and_then(percentage);
        let count = |key: &str| perf.get(key).and_then(|v| v.as_u64());

        Ok(AgentPerformanceData {
            cpu_usage: percent("cpu_usage"),
            memory_usage: percent("memory_usage"),
            health_score: percent("health_score"),
            activity_level: percent("activity_level"),
            tasks_active: count("tasks_active").map(|v| v as u32),
            tasks_completed: count("tasks_completed").map(|v| v as u32),
            tasks_failed: count("tasks_failed").map(|v| v as u32),
            success_rate: percent("success_rate"),
            token_usage: count("token_usage"),
            token_rate: float("token_rate"),
            response_time_ms: float("response_time_ms"),
            throughput: float("throughput"),
        })
    }

    fn parse_agent_metadata(
        &self,
        meta_data: Option<&Value>,
    ) -> Result<AgentExtendedMetadata, Box<dyn std::error::Error + Send + Sync>> {
        let default_json = json!({});
        let meta = meta_data.unwrap_or(&default_json);

        let topology_position = meta.get("topology_position").map(|pos| TopologyPosition {
            layer: pos.get("layer").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            index_in_layer: pos
                .get("index_in_layer")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32,
            connections: pos
                .get("connections")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_else(Vec::new),
            is_coordinator: pos
                .get("is_coordinator")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            coordination_level: pos
                .get("coordination_level")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32,
        });

        let tags = meta
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        Ok(AgentExtendedMetadata {
            session_id: meta
                .get("session_id")
                .and_then(|v| v.as_str())
                .map(String::from),
            parent_id: meta
                .get("parent_id")
                .and_then(|v| v.as_str())
                .map(String::from),
            topology_position,
            coordination_role: meta
                .get("coordination_role")
                .and_then(|v| v.as_str())
                .map(String::from),
            task_queue_size: meta
                .get("task_queue_size")
                .and_then(|v| v.as_u64())
                .map(|v| v as u32),
            error_count: meta
                .get("error_count")
                .and_then(|v| v.as_u64())
                .map(|v| v as u32),
            warning_count: meta
                .get("warning_count")
                .and_then(|v| v.as_u64())
                .map(|v| v as u32),
            tags,
        })
    }

    fn parse_neural_data(
        &self,
        neural_data: &Value,
    ) -> Result<
        crate::services::agent_visualization_protocol::NeuralAgentData,
        Box<dyn std::error::Error + Send + Sync>,
    > {
        Ok(
            crate::services::agent_visualization_protocol::NeuralAgentData {
                model_type: neural_data
                    .get("model_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_string(),
                model_size: neural_data
                    .get("model_size")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_string(),
                training_status: neural_data
                    .get("training_status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_string(),
                cognitive_pattern: neural_data
                    .get("cognitive_pattern")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
                    .to_string(),
                learning_rate: neural_data
                    .get("learning_rate")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
                adaptation_score: neural_data
                    .get("adaptation_score")
                    .and_then(|v| v.as_f64())
                    .map(|v| v as f32),
                memory_capacity: neural_data.get("memory_capacity").and_then(|v| v.as_u64()),
                knowledge_domains: neural_data
                    .get("knowledge_domains")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default(),
            },
        )
    }

    fn parse_swarm_topology_response(
        &self,
        response: &Value,
    ) -> Result<SwarmTopologyData, Box<dyn std::error::Error + Send + Sync>> {
        let topology_type = response
            .get("topology_type")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();

        let total_agents = response
            .get("total_agents")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);

        let coordination_layers = response
            .get("coordination_layers")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);

        let efficiency_score = response
            .get("efficiency_score")
            .and_then(|v| v.as_f64())
            .map(|v| v as f32);

        Ok(SwarmTopologyData {
            topology_type,
            total_agents,
            coordination_layers,
            efficiency_score,
            load_distribution: vec![],
            critical_paths: vec![],
            bottlenecks: vec![],
        })
    }

    fn parse_server_info_response(
        &self,
        response: &Value,
    ) -> Result<McpServerInfo, Box<dyn std::error::Error + Send + Sync>> {
        let server_id = response
            .get("server_id")
            .and_then(|v| v.as_str())
            .unwrap_or("claude-flow")
            .to_string();

        let server_type = match response.get("server_type").and_then(|v| v.as_str()) {
            Some("claude-flow") => McpServerType::ClaudeFlow,
            Some("ruv-swarm") => McpServerType::RuvSwarm,
            Some("daa") => McpServerType::Daa,
            Some(custom) => McpServerType::Custom(custom.to_string()),
            None => McpServerType::ClaudeFlow,
        };

        let supported_tools = response
            .get("supported_tools")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_else(|| {
                vec![
                    "agent_list".to_string(),
                    "swarm_status".to_string(),
                    "server_info".to_string(),
                ]
            });

        let agent_count = response
            .get("agent_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;

        Ok(McpServerInfo {
            server_id,
            server_type,
            host: self.host.clone(),
            port: self.port,
            is_connected: true,
            last_heartbeat: time::timestamp_seconds(),
            supported_tools,
            agent_count,
        })
    }

    pub async fn test_connection(&self) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
        match self.connect().await {
            Ok(_) => {
                info!("MCP TCP connection test successful");
                Ok(true)
            }
            Err(e) => {
                warn!("MCP TCP connection test failed: {}", e);
                Ok(false)
            }
        }
    }

    pub async fn initialize_session(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        debug!("Initializing MCP session");

        let params = json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {
                "roots": {
                    "listChanged": true
                },
                "sampling": {}
            },
            "clientInfo": {
                "name": "visionclaw-mcp-client",
                "version": "1.0.0"
            }
        });

        let result = self.send_request("initialize", params).await?;
        debug!("MCP session initialized: {}", result);

        Ok(())
    }
}

impl McpConnectionPool {
    pub fn new(max_connections_per_server: usize) -> Self {
        Self {
            servers: Arc::new(Mutex::new(HashMap::new())),
            max_connections_per_server,
        }
    }

    pub async fn get_client(&self, server_id: &str, host: &str, port: u16) -> McpTcpClient {
        let mut servers = self.servers.lock().await;

        if let Some(client) = servers.get(server_id) {
            debug!("Reusing existing MCP client for {}", server_id);
            client.clone()
        } else {
            debug!(
                "Creating new MCP client for {} at {}:{}",
                server_id, host, port
            );
            let client = McpTcpClient::new(host.to_string(), port)
                .with_timeout(Duration::from_secs(10))
                .with_retry_config(3, Duration::from_millis(500));

            servers.insert(server_id.to_string(), client.clone());
            client
        }
    }

    pub async fn remove_client(&self, server_id: &str) {
        let mut servers = self.servers.lock().await;
        if servers.remove(server_id).is_some() {
            info!("Removed MCP client for {} from pool", server_id);
        }
    }

    pub async fn get_stats(&self) -> HashMap<String, usize> {
        let servers = self.servers.lock().await;
        let mut stats = HashMap::new();
        stats.insert("total_clients".to_string(), servers.len());
        stats.insert(
            "max_per_server".to_string(),
            self.max_connections_per_server,
        );
        stats
    }
}

/// A time the server told under one of `keys`, in Unix seconds: RFC 3339, or a number of seconds or
/// milliseconds. `None` when it told none that can be: the time of the poll is not the agent's.
fn told_time(data: &Value, keys: [&str; 2]) -> Option<i64> {
    /// As seconds this is the year 5138, as milliseconds 1973.
    const FIRST_MILLIS: i64 = 100_000_000_000;
    let read = |value: &Value| match value.as_f64() {
        Some(t) if t as i64 >= FIRST_MILLIS => Some(t as i64 / 1000),
        Some(t) => Some(t as i64),
        None => chrono::DateTime::parse_from_rfc3339(value.as_str()?)
            .ok()
            .map(|t| t.timestamp()),
    };
    keys.iter()
        .find_map(|k| read(data.get(k)?).and_then(plausible_time))
}

pub fn create_mcp_client(server_type: &McpServerType, host: &str, port: u16) -> McpTcpClient {
    info!(
        "Creating MCP TCP client for {:?} at {}:{}",
        server_type, host, port
    );
    McpTcpClient::new(host.to_string(), port)
        .with_timeout(Duration::from_secs(15))
        .with_retry_config(5, Duration::from_millis(1000))
}

pub async fn get_pooled_mcp_client(
    server_type: &McpServerType,
    host: &str,
    port: u16,
) -> McpTcpClient {
    let server_id = format!("{:?}_{}_{})", server_type, host, port);
    CONNECTION_POOL.get_client(&server_id, host, port).await
}

pub async fn test_mcp_connectivity(
    servers: &HashMap<String, (String, u16)>,
) -> HashMap<String, bool> {
    let mut results = HashMap::new();

    for (server_id, (host, port)) in servers {
        let client = McpTcpClient::new(host.clone(), *port);
        match client.test_connection().await {
            Ok(connected) => {
                results.insert(server_id.clone(), connected);
                if connected {
                    info!("MCP server {} is reachable at {}:{}", server_id, host, port);
                } else {
                    warn!(
                        "✗ MCP server {} is not reachable at {}:{}",
                        server_id, host, port
                    );
                }
            }
            Err(e) => {
                results.insert(server_id.clone(), false);
                error!("✗ Failed to test MCP server {}: {}", server_id, e);
            }
        }
    }

    results
}

#[cfg(test)]
mod told_figures {
    use super::*;
    use crate::services::bots_client::Agent;

    fn read(agent: Value) -> MultiMcpAgentStatus {
        McpTcpClient::new("mcp.test".to_string(), 1)
            .parse_agent_list_response(&json!({ "agents": [agent] }))
            .unwrap()
            .remove(0)
    }

    #[test]
    fn an_agent_that_tells_nothing_has_no_figures_and_no_age() {
        let agent = read(json!({ "id": "a" }));
        let said = serde_json::to_value(&agent).unwrap();
        let performance = said["performance"].as_object().unwrap();
        assert_eq!(performance.len(), 12);
        assert!(performance.values().all(Value::is_null), "{said}");
        assert!(
            said["created_at"].is_null() && said["last_active"].is_null(),
            "{said}"
        );
        let agent = Agent::from(agent);
        assert_eq!(
            (agent.age, agent.created_at, agent.health),
            (None, None, None)
        );
    }

    #[test]
    fn what_an_agent_tells_is_passed_on() {
        let agent = Agent::from(read(json!({
            "id": "a",
            "created_at": "2026-12-01T00:00:00Z",
            "performance": { "cpu_usage": 25.0, "health_score": 0, "activity_level": 50, "token_usage": 9 },
        })));
        assert_eq!((agent.cpu_usage, agent.memory_usage), (Some(25.0), None));
        assert_eq!((agent.health, agent.workload), (Some(0.0), Some(0.5)));
        assert_eq!(agent.tokens, Some(9));
        assert!(agent.created_at.unwrap().starts_with("2026-12-01T00:00:00"));
        assert!(agent.age.unwrap() > 0);
    }

    #[test]
    fn a_time_is_read_in_every_spelling_and_never_made_up() {
        const T: i64 = 1_796_083_200;
        for (told, read) in [
            (json!(T), Some(T)),
            (json!(T * 1000), Some(T)),
            (json!("2026-12-01T00:00:00Z"), Some(T)),
            (json!("yesterday"), None),
            (json!(0), None),
            (json!(-T), None),
            (json!(null), None),
            // Microseconds, and a year that has not come.
            (json!(T * 1_000_000), None),
            (json!("2926-12-01T00:00:00Z"), None),
        ] {
            assert_eq!(
                told_time(&json!({ "createdAt": told }), ["created_at", "createdAt"]),
                read,
                "{told}"
            );
        }
    }

    #[test]
    fn a_key_that_tells_no_time_does_not_hide_the_other() {
        let when = "2026-12-01T00:00:00Z";
        for told in [json!(null), json!("yesterday"), json!(0)] {
            let agent = read(json!({ "id": "a", "created_at": told, "createdAt": when }));
            assert_eq!(agent.created_at, Some(1_796_083_200), "{told}");
        }
    }

    #[test]
    fn a_percentage_out_of_range_is_unknown() {
        const KEYS: [&str; 5] = [
            "cpu_usage",
            "memory_usage",
            "health_score",
            "activity_level",
            "success_rate",
        ];
        for (told, known) in [(-0.5, false), (0.0, true), (100.0, true), (100.5, false)] {
            let performance: Value = KEYS.iter().map(|k| (k.to_string(), json!(told))).collect();
            let agent = read(json!({ "id": "a", "performance": performance }));
            let said = serde_json::to_value(&agent.performance).unwrap();
            for key in KEYS {
                assert_eq!(!said[key].is_null(), known, "{key} {told}");
            }
        }
    }

    #[test]
    fn a_list_that_cannot_be_read_is_not_an_empty_one() {
        let client = McpTcpClient::new("mcp.test".to_string(), 1);
        let read = |agents: Value| {
            let list = client.parse_agent_list_response(&json!({ "agents": agents }));
            list.map(|agents| agents.len()).ok()
        };
        assert_eq!(read(json!([])), Some(0));
        assert_eq!(read(json!([{ "id": 7 }])), None);
        assert_eq!(read(json!([{ "id": 7 }, { "id": "a" }])), Some(1));
    }

    #[test]
    fn a_swarm_that_tells_no_score_has_none() {
        let client = McpTcpClient::new("mcp.test".to_string(), 1);
        let swarm = client.parse_swarm_topology_response(&json!({})).unwrap();
        assert_eq!(swarm.efficiency_score, None);
        assert_eq!(
            (swarm.total_agents, swarm.topology_type.as_str()),
            (None, "unknown")
        );
    }
}
