//! Domain-safe client message types.
//!
//! Blocked in webxr (stay in src/actors/messages/client_messages.rs):
//!   - `RegisterClient`        — refs `Addr<handlers::socket_flow_handler::SocketFlowServer>`
//!   - `PublishPositions`      — refs `utils::socket_flow_messages::BinaryNodeDataClient`
//!   - `SetGraphServiceAddress`— refs `Addr<actors::GraphServiceSupervisor>`
//!   - `SendInitialGraphLoad`  — refs `utils::socket_flow_messages::{InitialNodeData, InitialEdgeData}`
//!
//! Everything below depends only on `actix`, `serde`, `std`.

use actix::prelude::*;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Client Manager Actor Messages
// ---------------------------------------------------------------------------

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct UnregisterClient {
    pub client_id: usize,
}

/// What a session's authenticated identity may read beyond the public view.
///
/// Decided on the server when the session authenticates, from the same access
/// level the REST routes check, and never from anything the client states. A
/// session that has not authenticated is [`SessionReadAccess::General`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SessionReadAccess {
    /// Not signed in, or signed in below power user.
    #[default]
    General,
    /// The development token, which asserts a public key without proving it.
    /// The broker routes accept it; the memory cloud does not.
    DevAsserted,
    /// A verified power user or administrator.
    PowerUser,
}

/// Which sessions a [`BroadcastMessage`] is for. The sender names it every
/// time, so a new broadcast cannot reach everyone by omission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastAudience {
    /// Every session. Only for what an unauthenticated reader may see.
    Everyone,
    /// Sessions that may read the broker inbox (`/api/broker/*`).
    BrokerReaders,
    /// Sessions that may read the memory cloud (`/api/memory-cloud`).
    MemoryReaders,
}

impl BroadcastAudience {
    /// Whether a session with this access may be sent the message.
    pub fn admits(self, access: SessionReadAccess) -> bool {
        match self {
            Self::Everyone => true,
            Self::BrokerReaders => access != SessionReadAccess::General,
            Self::MemoryReaders => access == SessionReadAccess::PowerUser,
        }
    }
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct BroadcastMessage {
    pub message: String,
    pub audience: BroadcastAudience,
}

#[derive(Message)]
#[rtype(result = "Result<usize, String>")]
pub struct GetClientCount;

// Messages for ClientManagerActor to send to individual SocketFlowServer clients
#[derive(Message)]
#[rtype(result = "()")]
pub struct SendToClientBinary(pub Vec<u8>);

#[derive(Message)]
#[rtype(result = "()")]
pub struct SendToClientText(pub String);

/// Deliver a text frame to every OTHER session authenticated as `pubkey`
/// (ADR-2134 same-user relay: the desktop's beat clock and memory route to the
/// same user's headset). Never reaches a session with a different or no
/// pubkey. Returns how many sessions it was handed to.
#[derive(Message)]
#[rtype(result = "usize")]
pub struct RelayToUserSessions {
    pub pubkey: String,
    /// The sending session, excluded from delivery.
    pub exclude_client_id: Option<usize>,
    pub message: String,
}

// ---------------------------------------------------------------------------
// Client authentication
// ---------------------------------------------------------------------------

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct AuthenticateClient {
    pub client_id: usize,
    pub pubkey: String,
    pub is_power_user: bool,
    /// What this identity may read, from its server-side access level.
    pub read_access: SessionReadAccess,
    /// Whether this client uses an ephemeral (dev-mode) session identity
    pub ephemeral: bool,
}

// ---------------------------------------------------------------------------
// Client filter settings
// ---------------------------------------------------------------------------

#[derive(Message, Clone, Serialize, Deserialize)]
#[rtype(result = "Result<(), String>")]
pub struct UpdateClientFilter {
    pub client_id: usize,
    pub enabled: bool,
    pub quality_threshold: f64,
    pub authority_threshold: f64,
    pub filter_by_quality: bool,
    pub filter_by_authority: bool,
    pub filter_mode: String,
    pub max_nodes: Option<i32>,
    /// `None` (the frame does not say) leaves the session's scope as it is: the stored
    /// `nodeFilter` setting until the client states its own.
    #[serde(default)]
    pub include_linked_pages: Option<bool>,
    /// Opt-in server-side removal (absent = false: grey-out only, ADR-2183 D2).
    #[serde(default)]
    pub server_remove: bool,
    /// The graph the client says it already holds. Absent, the reply carries the graph.
    #[serde(default)]
    pub held_topology: Option<HeldTopology>,
}

/// The linked-page scope of the stored `nodeFilter` setting changed. It applies to every session
/// that has not stated its own in a `filter_update`: a headset never has to.
#[derive(Message, Debug, Clone, Copy)]
#[rtype(result = "()")]
pub struct StoredLinkedPageScope {
    pub include_linked_pages: bool,
}

/// What a `filter_update` says about the graph its client already holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldTopology {
    /// The `topologyRevision` of the reply that graph came with.
    pub revision: String,
    /// Most nodes the capped load sent on every connect can carry. That load may replace the held
    /// graph, so the server needs it to tell whether the client still holds it.
    pub connect_load_limit: usize,
}

// ---------------------------------------------------------------------------
// Client broadcast acknowledgement (end-to-end flow control)
// ---------------------------------------------------------------------------

/// Client-originated broadcast acknowledgement for true end-to-end flow control.
/// Sent by WebSocket clients after they process position updates.
#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct ClientBroadcastAck {
    /// Sequence ID from the original broadcast
    pub sequence_id: u64,
    /// Number of nodes the client actually processed
    pub nodes_received: u32,
    /// Client receive timestamp (ms since epoch)
    pub timestamp: u64,
    /// Client ID that sent this ACK (set by handler)
    pub client_id: Option<usize>,
}
