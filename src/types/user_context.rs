//! User context for cross-boundary identity propagation.
//!
//! When a VisionClaw user triggers agent work (via UI, voice, or API), this
//! struct carries their identity across the container boundary into the
//! multi-agent Docker environment. Agents use this to create user-scoped
//! workspaces and attribute beads.

use serde::{Deserialize, Serialize};

/// User identity context propagated to the agent container.
///
/// Built from `NostrUser` in the Rust backend and included in every
/// Management API task creation request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserContext {
    /// Bech32-encoded Nostr public key (npub1...). Primary user identifier.
    pub user_id: String,

    /// Hex-encoded secp256k1 public key. Used for cryptographic verification.
    pub pubkey: String,

    /// Human-readable display name, used for folder paths (e.g., "dinis_cruz").
    /// Derived from Nostr profile metadata or configured per user.
    pub display_name: String,

    /// Active session UUID. Ties the agent task back to the originating session.
    pub session_id: String,

    /// Whether this user has elevated privileges (from POWER_USER_PUBKEYS).
    pub is_power_user: bool,
}

/// Options for task creation that extend the base agent/task/provider triple.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTaskOptions {
    /// The agent skill to invoke (e.g., "ontology-core", "build-with-quality").
    pub agent: String,

    /// The task description or prompt for the agent.
    pub task: String,

    /// The execution provider (e.g., "claude-flow", "gemini").
    pub provider: String,

    /// User context for identity propagation. None for system-initiated tasks.
    pub user_context: Option<UserContext>,

    /// Whether to create a Beads epic for this task.
    pub with_beads: bool,

    /// Optional brief ID if this task was triggered by a briefing workflow.
    pub brief_id: Option<String>,

    /// Optional parent bead ID for sub-task creation (swarm/team coordination).
    pub parent_bead_id: Option<String>,
}
