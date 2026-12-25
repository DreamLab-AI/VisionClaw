//! What an agent of the roster looks like in the `init` frame of `/visualization/agents`.

use crate::config::dev_config;
use crate::services::agent_visualization_protocol::{AgentInit, ConnectionInit};
use crate::services::bots_client::Agent;

/// Size of an agent whose workload nobody told: the plain one.
const NEUTRAL_SIZE: f32 = 1.0;

/// One agent as the frame shows it. The roster knows no tasks, success rate or token rate, so
/// these are `None`.
pub fn agent_init(agent: Agent) -> AgentInit {
    AgentInit {
        color: color_of(&agent.agent_type),
        shape: shape_of(&agent.agent_type, &agent.status).to_string(),
        size: agent.workload.unwrap_or(NEUTRAL_SIZE),
        id: agent.id,
        name: agent.name,
        agent_type: agent.agent_type,
        status: agent.status,
        health: agent.health,
        cpu: agent.cpu_usage,
        memory: agent.memory_usage,
        activity: agent.workload,
        tasks_active: None,
        tasks_completed: None,
        success_rate: None,
        tokens: agent.tokens,
        token_rate: None,
        capabilities: Vec::new(),
        created_at: agent
            .created_at
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok())
            .map(|t| t.timestamp()),
    }
}

fn color_of(agent_type: &str) -> String {
    let colors = &dev_config::rendering().agent_colors;
    match agent_type {
        "coordinator" => &colors.coordinator,
        "coder" => &colors.coder,
        "architect" => &colors.architect,
        "analyst" => &colors.analyst,
        "tester" => &colors.tester,
        "researcher" => &colors.researcher,
        "reviewer" => &colors.reviewer,
        "optimizer" => &colors.optimizer,
        "documenter" => &colors.documenter,
        _ => &colors.default,
    }
    .clone()
}

fn shape_of(agent_type: &str, status: &str) -> &'static str {
    match (agent_type, status) {
        ("coordinator", _) => "octahedron",
        ("architect", _) => "cone",
        ("analyst", _) => "cylinder",
        ("tester", _) => "torus",
        (_, "error") => "pyramid",
        (_, "busy") => "cube",
        _ => "sphere",
    }
}

/// Every coordinator is drawn linked to every other agent.
pub fn connections(agents: &[AgentInit]) -> Vec<ConnectionInit> {
    let coordinators = agents.iter().filter(|a| a.agent_type == "coordinator");
    coordinators
        .flat_map(|c| {
            let others = agents.iter().filter(move |a| a.id != c.id);
            others.map(move |a| ConnectionInit {
                id: format!("{}-{}", c.id, a.id),
                source: c.id.clone(),
                target: a.id.clone(),
                strength: 0.5,
                flow_rate: a.activity,
                color: "#4444FF".to_string(),
                active: ["active", "busy", "running"]
                    .contains(&a.status.to_ascii_lowercase().as_str()),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::services::agent_visualization_protocol::AgentVisualizationProtocol;
    use serde_json::{json, Value};

    fn frame(agents: Value) -> Value {
        let agents = serde_json::from_value(agents).unwrap();
        let text = AgentVisualizationProtocol::create_init_message("s", "mesh", agents);
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn an_empty_roster_shows_no_agent() {
        assert_eq!(frame(json!([]))["agents"], json!([]));
    }

    #[test]
    fn an_agent_nobody_measured_is_plain_and_its_figures_are_null() {
        let said = frame(json!([
            { "id": "c", "name": "Lead", "type": "coordinator", "status": "active" },
            { "id": "a", "name": "Ada", "type": "coder", "status": "active" },
        ]));
        let agent = &said["agents"][1];
        assert_eq!(
            (&agent["name"], &agent["type"]),
            (&json!("Ada"), &json!("coder"))
        );
        assert_eq!(
            (&agent["size"], &agent["shape"]),
            (&json!(1.0), &json!("sphere"))
        );
        for key in [
            "health",
            "cpu",
            "memory",
            "activity",
            "tasks_active",
            "tasks_completed",
            "success_rate",
            "tokens",
            "token_rate",
            "created_at",
        ] {
            assert_eq!(agent.get(key), Some(&Value::Null), "{key}");
        }
        let link = &said["connections"][0];
        assert_eq!(
            (&link["active"], &link["flow_rate"]),
            (&json!(true), &Value::Null)
        );
    }

    #[test]
    fn a_figure_that_was_told_is_shown() {
        let said = frame(
            json!([{ "id": "a", "name": "Ada", "type": "coder", "status": "active",
            "health": 90.0, "workload": 0.5, "tokens": 3, "createdAt": "1970-01-01T00:01:00Z" }]),
        );
        let agent = &said["agents"][0];
        assert_eq!(
            (&agent["health"], &agent["tokens"]),
            (&json!(90.0), &json!(3))
        );
        assert_eq!(
            (&agent["size"], &agent["created_at"]),
            (&json!(0.5), &json!(60))
        );
    }
}
