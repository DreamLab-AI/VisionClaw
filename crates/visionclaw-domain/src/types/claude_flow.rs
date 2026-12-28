//! The agent types a roster is read into.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// A figure is `None` when its source did not tell it: unknown, not zero.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentStatus {
    #[serde(rename = "id")]
    pub agent_id: String,
    pub profile: AgentProfile,
    pub status: String,

    pub active_tasks_count: Option<u32>,
    pub completed_tasks_count: Option<u32>,
    pub failed_tasks_count: Option<u32>,
    pub success_rate: Option<f32>,
    pub timestamp: DateTime<Utc>,
    pub current_task: Option<TaskReference>,

    #[serde(rename = "type")]
    pub agent_type: String,

    #[serde(rename = "currentTask")]
    pub current_task_description: Option<String>,

    pub capabilities: Vec<String>,

    pub position: Option<Vec3>,

    #[serde(rename = "cpuUsage")]
    pub cpu_usage: Option<f32>,

    #[serde(rename = "memoryUsage")]
    pub memory_usage: Option<f32>,

    pub health: Option<f32>,
    pub activity: Option<f32>,

    #[serde(rename = "tasksActive")]
    pub tasks_active: Option<u32>,

    #[serde(rename = "tasksCompleted")]
    pub tasks_completed: Option<u32>,

    #[serde(rename = "successRate")]
    pub success_rate_normalized: Option<f32>,

    pub tokens: Option<u64>,

    #[serde(rename = "tokenRate")]
    pub token_rate: Option<f32>,

    pub performance_metrics: PerformanceMetrics,
    pub token_usage: TokenUsage,

    #[serde(rename = "swarmId")]
    pub swarm_id: Option<String>,

    #[serde(rename = "agentMode")]
    pub agent_mode: Option<String>,

    #[serde(rename = "parentQueenId")]
    pub parent_queen_id: Option<String>,

    #[serde(rename = "processingLogs")]
    pub processing_logs: Option<Vec<String>>,

    #[serde(rename = "createdAt")]
    pub created_at: String,

    pub age: Option<u64>,
    pub workload: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceMetrics {
    pub tasks_completed: Option<u32>,
    pub success_rate: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenUsage {
    pub total: Option<u64>,
    pub token_rate: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentProfile {
    pub name: String,
    pub agent_type: AgentType,
    pub capabilities: Vec<String>,
    pub description: Option<String>,
    pub version: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentType {
    Coordinator,
    Researcher,
    Coder,
    Analyst,
    Architect,
    Tester,
    Reviewer,
    Optimizer,
    Documenter,
    Generic,
}

impl std::fmt::Display for AgentType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AgentType::Coordinator => "coordinator",
            AgentType::Researcher => "researcher",
            AgentType::Coder => "coder",
            AgentType::Analyst => "analyst",
            AgentType::Architect => "architect",
            AgentType::Tester => "tester",
            AgentType::Reviewer => "reviewer",
            AgentType::Optimizer => "optimizer",
            AgentType::Documenter => "documenter",
            AgentType::Generic => "generic",
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TaskPriority {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskReference {
    pub task_id: String,
    pub description: String,
    pub priority: TaskPriority,
}
