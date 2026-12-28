//! Real swarm agents on the ADR-2142 agent pathway: roster in, `0x23` frames out.
//!
//! Agents are not graph nodes. The demo director (`agent_demo_director.rs`) and this feed
//! are the two producers of agent `0x23 AGENT_ACTION` frames, and both clients embody
//! whatever those frames name: the headset's registry and choreography (ADR-2109), the
//! desktop's marker beside the target (ADR-2142 D7). This module is the pure state machine
//! behind `AgentBeamActor`, the real-agent producer: time and rosters in, events out.
//!
//! - **Ids.** A real agent's wire id is `AGENT_NODE_FLAG | REAL_AGENT_BASE | h`, with `h`
//!   the low 25 bits of the repo's content address of its upstream id
//!   ([`crate::uri::content_address`]). The band is the upper half of the 26-bit id space:
//!   disjoint from the demo range `0xD001..=0xD0FF` and from graph node ids (compact
//!   `0..N-1`). A collision with another live agent probes upward inside the band; an agent
//!   keeps its id for as long as it is on the roster.
//! - **Producers.** Each roster names its [`RosterSource`] and retires only the agents it
//!   spawned and no longer names, so two producers never retire each other's agents.
//! - **State frames.** Presence and state ride ordinary `0x23` events whose JSON payload has
//!   a `state` key (`working` | `done` | `retired`) plus `intent` and `name`. Clients draw no
//!   beam for them. A frame on spawn and on every state change, a keep-alive every 5 s (under
//!   the clients' 30 s evidence TTL), and one `retired` when an agent leaves the roster.
//! - **Finish.** The live Management API lists only running tasks (`getActiveTasks` in
//!   `management-api/utils/process-manager.js`), so a finished task just leaves the roster.
//!   Leaving is the finish: `done` at once (unless a `Completed`/`Failed` status already
//!   said so). A finished agent stays embodied on `done` keep-alives while the clients run it
//!   to the scene edge (30 s, ADR-2135) and then hold it there: **the server has no timer for
//!   that run and no copy of its 30 s.** `retired` is sent only on a departure: an agent whose
//!   producer stops naming it after it reported itself done, or the oldest finished agent once
//!   more than [`MAX_HELD_FINISHED`] are held (a bound on memory, not a lifetime). An agent
//!   named again while held is working again.
//! - **Join.** A hub action whose metadata names a roster task (`taskId` / `task_id`) is
//!   re-sourced to that agent's wire id ([`RosterFeed::join`]), and its target becomes the
//!   agent's work node. Every frame for one agent, from either producer path, passes one
//!   strictly-increasing timestamp guard ([`RosterFeed::stamp`]).
//! - **Blocked.** An agent that reports `blocked` (or `error`), by its roster status or in an
//!   action, needs its user. Every keep-alive says so with the key `blocked` until its next action
//!   or, for a roster status, until the roster says otherwise. `state` stays `working` for the
//!   desktop's sake, as below.
//! - **Agents known only by their actions.** A hub action that names no roster task still names
//!   an agent, and it is sent once. The clients drop an agent they have not heard of for a
//!   while, so one that stops to wait for its user used to vanish just when it was wanted. The
//!   feed names these agents too with every keep-alive ([`RosterFeed::hear`]), on the node of
//!   their last action. They say its name, never what it said about its work: that
//!   could reach people who may not see the node it was about. Nobody knows that it still works, so after [`HUB_NO_WORD_MS`] the
//!   payload also carries `quiet_s`, the seconds since that action. `state` stays `working`:
//!   the desktop takes any other word for an ordinary action and would draw a beam for each
//!   keep-alive. Nobody says when such an agent leaves, so it is `retired` after
//!   [`HUB_QUIET_MS`] without an action, or when an action's own payload says so. They are on
//!   no roster: [`RosterFeed::view`] leaves them out.

use std::collections::HashMap;

use visionclaw_domain::models::edge::Edge;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;

use crate::services::bots_client::Agent;
use crate::utils::binary_protocol::AgentActionEvent;

/// Agent flag on a wire id (bit 31).
pub const AGENT_NODE_FLAG: u32 = 0x8000_0000;
/// Real agents live in the upper half of the 26-bit id space.
pub const REAL_AGENT_BASE: u32 = 0x0200_0000;
/// The 25 bits a real agent's id varies in.
pub const REAL_AGENT_SPAN: u32 = 0x01FF_FFFF;
/// Keep-alive period, under the clients' 30 s evidence TTL (as the demo's).
pub const KEEPALIVE_MS: u64 = 5_000;
/// How many finished agents that left their roster the feed holds at the scene edge. Past this
/// the oldest is retired, so a long session cannot grow the roster without bound.
pub const MAX_HELD_FINISHED: usize = 64;
/// After this long without an action, the keep-alives of an agent known only by its actions say
/// how long it has been silent.
pub const HUB_NO_WORD_MS: u64 = 60 * 1_000;
/// How long an agent known only by its actions is still shown after the last of them. Long
/// enough to find the one that waits for an answer; an agent that has gone stands there as long.
pub const HUB_QUIET_MS: u64 = 30 * 60 * 1_000;
/// How many such agents are named. Past this the quietest is retired.
pub const MAX_HUB_AGENTS: usize = 64;
/// `state` payload values.
pub const STATE_WORKING: &str = "working";
pub const STATE_DONE: &str = "done";
pub const STATE_RETIRED: &str = "retired";

/// Which producer sent a roster. Each owns the agents it spawned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RosterSource {
    /// `AgentMonitorActor`, polling the Management API task list.
    ManagementApi,
    /// `BotsClient`, polling the MCP agent list.
    Mcp,
    /// The authenticated `POST /api/bots/update` (dev beam driver).
    Rest,
    /// `POST /api/bots/mock-agents`.
    Mock,
}

/// Whether a roster status means the agent has finished.
pub fn is_finished_status(status: &str) -> bool {
    matches!(
        status.to_ascii_lowercase().as_str(),
        "completed" | "failed" | "done"
    )
}

/// Whether a reported state means that the agent cannot go on without its user.
pub fn is_blocked_status(status: &str) -> bool {
    matches!(status.to_ascii_lowercase().as_str(), "blocked" | "error")
}

/// The un-probed band id of an agent key: `REAL_AGENT_BASE | low 25 bits of its content
/// address`. No flag bit.
pub fn band_id(key: &str) -> u32 {
    let addr = crate::uri::content_address(key);
    let hex = addr.rsplit('-').next().unwrap_or("0");
    let bits = u64::from_str_radix(hex, 16).unwrap_or(0) as u32;
    REAL_AGENT_BASE | (bits & REAL_AGENT_SPAN)
}

/// Whether a (flagged or bare) wire id is in the real-agent band.
pub fn is_real_agent_id(wire: u32) -> bool {
    (wire & 0x03FF_FFFF) & REAL_AGENT_BASE != 0
}

/// The millisecond clock every agent frame uses (the hub's `to_binary_event` truncation).
pub fn wire_clock(epoch_ms: u64) -> u32 {
    (epoch_ms % u32::MAX as u64) as u32
}

#[derive(Debug, Clone)]
struct Live {
    /// Bare band id (no flag).
    id: u32,
    source: RosterSource,
    agent: Agent,
    done: bool,
    /// Wire-clock ms of the `done` frame: the run is timed from it.
    done_at: u32,
    /// No longer named by its producer: finished, embodied until the run ends.
    left: bool,
    /// Last work node from a joined hub action (0 = none).
    target: u32,
    /// Its last joined hub action said that it is blocked.
    said_blocked: bool,
}

impl Live {
    fn blocked(&self) -> bool {
        !self.done && (self.said_blocked || is_blocked_status(&self.agent.status))
    }
}

/// An agent that is on no roster, from its last hub action.
#[derive(Debug, Clone)]
struct Heard {
    target: u32,
    name: String,
    done: bool,
    /// Its last action said that it is blocked.
    blocked: bool,
    /// Time since its last action.
    quiet_ms: u64,
}

/// The real-agent roster and the frames it implies.
pub struct RosterFeed {
    agents: HashMap<String, Live>,
    /// Agents known only by their hub actions, by bare id.
    heard: HashMap<u32, Heard>,
    by_id: HashMap<u32, String>,
    since_keepalive: u64,
    last_ts: HashMap<u32, u32>,
    hasher: fn(&str) -> u32,
}

impl Default for RosterFeed {
    fn default() -> Self {
        Self::new()
    }
}

impl RosterFeed {
    pub fn new() -> Self {
        Self::with_hasher(band_id)
    }

    /// A feed with an injected band hash (tests force collisions with it).
    pub fn with_hasher(hasher: fn(&str) -> u32) -> Self {
        Self {
            agents: HashMap::new(),
            heard: HashMap::new(),
            by_id: HashMap::new(),
            since_keepalive: 0,
            last_ts: HashMap::new(),
            hasher,
        }
    }

    /// The flagged wire id of a live agent, by upstream key.
    pub fn wire_id(&self, key: &str) -> Option<u32> {
        self.agents.get(key).map(|l| AGENT_NODE_FLAG | l.id)
    }

    pub fn len(&self) -> usize {
        self.agents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.agents.is_empty()
    }

    /// Allocate a band id for a new key: its hash, or the next free id above it.
    fn allocate(&self, key: &str) -> u32 {
        let start = (self.hasher)(key) & REAL_AGENT_SPAN;
        let mut off = start;
        loop {
            let id = REAL_AGENT_BASE | off;
            if !self.by_id.contains_key(&id) {
                return id;
            }
            off = (off + 1) & REAL_AGENT_SPAN;
            if off == start {
                // 33M live agents; unreachable in practice.
                return REAL_AGENT_BASE | start;
            }
        }
    }

    /// A strictly increasing timestamp for one agent's frames, shared by the roster frames
    /// and the joined hub actions so the clients' precedence rule never drops either.
    pub fn stamp(&mut self, wire: u32, now_ts: u32) -> u32 {
        let key = wire & 0x03FF_FFFF;
        let ts = match self.last_ts.get(&key) {
            Some(&last) if now_ts <= last => last.wrapping_add(1),
            _ => now_ts,
        };
        self.last_ts.insert(key, ts);
        ts
    }

    fn state_event(&mut self, key: &str, state: &str, now_ts: u32) -> Option<AgentActionEvent> {
        let l = self.agents.get(key)?;
        let wire = AGENT_NODE_FLAG | l.id;
        let target = l.target;
        let intent = if l.agent.name.is_empty() {
            key.to_string()
        } else {
            l.agent.name.clone()
        };
        let mut payload = serde_json::json!({
            "state": state,
            "name": l.agent.name,
            "intent": intent,
        });
        if state == STATE_WORKING && l.blocked() {
            payload["blocked"] = serde_json::Value::Bool(true);
        }
        let payload = payload.to_string().into_bytes();
        let ts = self.stamp(wire, now_ts);
        Some(AgentActionEvent {
            source_agent_id: wire,
            target_node_id: target,
            action_type: 0,
            timestamp: ts,
            duration_ms: 0,
            payload,
        })
    }

    fn current_state(l: &Live) -> &'static str {
        if l.done {
            STATE_DONE
        } else {
            STATE_WORKING
        }
    }

    /// Apply one producer's roster. Returns the frames to broadcast now. `targets` are the
    /// producer's work nodes by agent id (the mock roster picks real knowledge nodes); they are
    /// recorded before any frame is built, so a spawn frame already names its node.
    pub fn apply(
        &mut self,
        source: RosterSource,
        agents: &[Agent],
        targets: &[(String, u32)],
        now_ts: u32,
    ) -> Vec<AgentActionEvent> {
        let mut out = Vec::new();
        for (key, node) in targets {
            if let Some(l) = self.agents.get_mut(key) {
                l.target = *node;
            }
        }
        let mut named: Vec<&Agent> = Vec::with_capacity(agents.len());
        let mut seen = std::collections::HashSet::with_capacity(agents.len());
        for a in agents {
            if !a.id.is_empty() && seen.insert(a.id.as_str()) {
                named.push(a);
            }
        }

        // An agent its producer no longer names has left. One that had not reported itself done
        // has finished (the live Management API lists only running tasks): `done` now, and it is held at
        // the edge. One that had already reported itself done is gone for good: `retired`.
        let mut gone: Vec<String> = self
            .agents
            .iter()
            .filter(|(k, l)| l.source == source && !l.left && !seen.contains(k.as_str()))
            .map(|(k, _)| k.clone())
            .collect();
        gone.sort();
        let mut departed = Vec::new();
        for k in gone {
            let l = self.agents.get_mut(&k).expect("listed");
            l.left = true;
            if l.done {
                departed.push(k);
            } else {
                l.done = true;
                l.done_at = now_ts;
                if let Some(ev) = self.state_event(&k, STATE_DONE, now_ts) {
                    out.push(ev);
                }
            }
        }
        out.extend(self.retire(departed, now_ts));
        out.extend(self.retire_overflow(now_ts));

        for a in named {
            let done = is_finished_status(&a.status);
            match self.agents.get_mut(&a.id) {
                Some(l) => {
                    let was_blocked = l.blocked();
                    let renamed = l.done != done || l.agent.name != a.name;
                    if done && !l.done {
                        l.done_at = now_ts;
                    }
                    l.done = done;
                    l.left = false;
                    l.agent = a.clone();
                    if renamed || l.blocked() != was_blocked {
                        let st = Self::current_state(self.agents.get(&a.id).expect("present"));
                        if let Some(ev) = self.state_event(&a.id, st, now_ts) {
                            out.push(ev);
                        }
                    }
                }
                None => {
                    let id = self.allocate(&a.id);
                    self.by_id.insert(id, a.id.clone());
                    self.agents.insert(
                        a.id.clone(),
                        Live {
                            id,
                            source,
                            agent: a.clone(),
                            done,
                            done_at: now_ts,
                            left: false,
                            target: targets
                                .iter()
                                .find(|(k, _)| *k == a.id)
                                .map_or(0, |(_, n)| *n),
                            said_blocked: false,
                        },
                    );
                    let st = if done { STATE_DONE } else { STATE_WORKING };
                    if let Some(ev) = self.state_event(&a.id, st, now_ts) {
                        out.push(ev);
                    }
                }
            }
        }
        out
    }

    /// Advance the keep-alive clock. Every `KEEPALIVE_MS` it returns every live agent's
    /// current state, so a late client learns the roster and a finished agent stays.
    /// Retires nothing: only a roster departure (or the held-finished bound) does.
    pub fn tick(&mut self, dt_ms: u64, now_ts: u32) -> Vec<AgentActionEvent> {
        let mut out = self.retire_quiet(dt_ms, now_ts);
        self.since_keepalive += dt_ms;
        if self.since_keepalive < KEEPALIVE_MS {
            return out;
        }
        self.since_keepalive = 0;
        let mut keys: Vec<String> = self.agents.keys().cloned().collect();
        keys.sort();
        out.extend(keys.iter().filter_map(|k| {
            let st = Self::current_state(self.agents.get(k)?);
            self.state_event(k, st, now_ts)
        }));
        let mut ids: Vec<u32> = self.heard.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            let done = self.heard.get(&id).is_some_and(|h| h.done);
            let st = if done { STATE_DONE } else { STATE_WORKING };
            out.extend(self.heard_event(id, st, now_ts));
        }
        out
    }

    /// Note who sent a hub action that joined no roster agent, so that the keep-alives name
    /// them, and put the action on that agent's clock. A roster agent's own id and the demo's
    /// ids have their own producers.
    pub fn hear(&mut self, event: &mut AgentActionEvent, metadata: &serde_json::Value) {
        let id = event.source_agent_id & 0x03FF_FFFF;
        if id == 0 || self.by_id.contains_key(&id) || (0xD001..=0xD0FF).contains(&id) {
            return;
        }
        event.timestamp = self.stamp(id, event.timestamp);
        let text = |key: &str| metadata.get(key).and_then(|v| v.as_str()).unwrap_or("");
        let state = text("state");
        if state == STATE_RETIRED {
            self.heard.remove(&id);
            self.last_ts.remove(&id);
            return;
        }
        let h = self.heard.entry(id).or_insert(Heard {
            target: 0,
            name: String::new(),
            done: false,
            blocked: false,
            quiet_ms: 0,
        });
        h.quiet_ms = 0;
        h.done = state == STATE_DONE;
        h.blocked = is_blocked_status(state);
        if event.target_node_id != 0 {
            h.target = event.target_node_id;
        }
        if !text("name").is_empty() {
            h.name = text("name").to_string();
        }
    }

    fn heard_event(&mut self, id: u32, state: &str, now_ts: u32) -> Option<AgentActionEvent> {
        let h = self.heard.get(&id)?;
        let mut payload = serde_json::json!({ "state": state });
        if !h.name.is_empty() {
            payload["name"] = serde_json::Value::from(h.name.as_str());
        }
        if state == STATE_WORKING && h.blocked {
            payload["blocked"] = serde_json::Value::Bool(true);
        } else if state == STATE_WORKING && h.quiet_ms >= HUB_NO_WORD_MS {
            payload["quiet_s"] = serde_json::Value::from(h.quiet_ms / 1_000);
        }
        let target_node_id = h.target;
        Some(AgentActionEvent {
            source_agent_id: AGENT_NODE_FLAG | id,
            target_node_id,
            action_type: 0,
            timestamp: self.stamp(id, now_ts),
            duration_ms: 0,
            payload: payload.to_string().into_bytes(),
        })
    }

    /// Age the agents known only by their actions, and retire those quiet for too long or over
    /// the limit. One that a roster has meanwhile given its id to is only forgotten here.
    fn retire_quiet(&mut self, dt_ms: u64, now_ts: u32) -> Vec<AgentActionEvent> {
        for h in self.heard.values_mut() {
            h.quiet_ms = h.quiet_ms.saturating_add(dt_ms);
        }
        let by_id = &self.by_id;
        self.heard.retain(|id, _| !by_id.contains_key(id));
        // Over the limit, one that needs its user is the last to go.
        let mut order: Vec<(bool, u64, u32)> = self
            .heard
            .iter()
            .map(|(&k, h)| (!h.blocked, h.quiet_ms, k))
            .collect();
        order.sort_unstable();
        let gone: Vec<u32> = order
            .iter()
            .enumerate()
            .filter(|(i, (_, quiet, _))| *i >= MAX_HUB_AGENTS || *quiet >= HUB_QUIET_MS)
            .map(|(_, (_, _, id))| *id)
            .collect();
        let mut out = Vec::with_capacity(gone.len());
        for id in gone {
            out.extend(self.heard_event(id, STATE_RETIRED, now_ts));
            self.heard.remove(&id);
            self.last_ts.remove(&id);
        }
        out
    }

    /// Retire the oldest held finished agents beyond [`MAX_HELD_FINISHED`].
    fn retire_overflow(&mut self, now_ts: u32) -> Vec<AgentActionEvent> {
        let mut held: Vec<(u32, String)> = self
            .agents
            .iter()
            .filter(|(_, l)| l.left && l.done)
            .map(|(k, l)| (l.done_at, k.clone()))
            .collect();
        if held.len() <= MAX_HELD_FINISHED {
            return Vec::new();
        }
        held.sort();
        let excess = held.len() - MAX_HELD_FINISHED;
        let keys = held.into_iter().take(excess).map(|(_, k)| k).collect();
        self.retire(keys, now_ts)
    }

    /// One `retired` frame for each of `keys`; frees the ids.
    fn retire(&mut self, mut keys: Vec<String>, now_ts: u32) -> Vec<AgentActionEvent> {
        keys.sort();
        let mut out = Vec::with_capacity(keys.len());
        for k in keys {
            if let Some(ev) = self.state_event(&k, STATE_RETIRED, now_ts) {
                out.push(ev);
            }
            if let Some(l) = self.agents.remove(&k) {
                self.by_id.remove(&l.id);
                self.last_ts.remove(&l.id);
            }
        }
        out
    }

    /// Re-source a hub action to the roster agent it belongs to, when its metadata names a
    /// roster task (`taskId` / `task_id`). Records the action's target as the agent's work
    /// node and stamps it on the agent's clock. Returns whether it joined.
    pub fn join(&mut self, event: &mut AgentActionEvent, metadata: &serde_json::Value) -> bool {
        let task = metadata
            .get("taskId")
            .or_else(|| metadata.get("task_id"))
            .and_then(|v| v.as_str());
        let Some(task) = task else { return false };
        let Some(l) = self.agents.get_mut(task) else {
            return false;
        };
        let wire = AGENT_NODE_FLAG | l.id;
        if event.target_node_id != 0 {
            l.target = event.target_node_id;
        }
        l.said_blocked = metadata
            .get("state")
            .and_then(|v| v.as_str())
            .is_some_and(is_blocked_status);
        event.source_agent_id = wire;
        event.timestamp = self.stamp(wire, event.timestamp);
        true
    }

    /// The `/bots/data` view: one record per live agent keyed by its bare wire id, with the
    /// roster's fields and the collaboration edges between agents. No positions: agents
    /// are drawn from frames, never from this.
    pub fn view(&self) -> GraphData {
        let mut g = GraphData::new();
        let mut live: Vec<(&String, &Live)> = self.agents.iter().collect();
        live.sort_by_key(|(_, l)| l.id);
        for (key, l) in &live {
            let a = &l.agent;
            let mut n = Node::new_with_id((*key).clone(), Some(l.id));
            n.id = l.id;
            n.label = a.name.clone();
            n.node_type = Some("agent".to_string());
            let m = &mut n.metadata;
            m.insert("type".into(), "agent".into());
            m.insert("is_agent".into(), "true".into());
            m.insert("agent_type".into(), a.agent_type.clone());
            m.insert("status".into(), a.status.clone());
            // A map of strings has no null: a figure nobody told is left out.
            let figures = [
                ("cpu_usage", a.cpu_usage.map(|v| v.to_string())),
                ("memory_usage", a.memory_usage.map(|v| v.to_string())),
                ("health", a.health.map(|v| v.to_string())),
                ("workload", a.workload.map(|v| v.to_string())),
                ("tokens", a.tokens.map(|v| v.to_string())),
            ];
            for (key, figure) in figures {
                if let Some(figure) = figure {
                    m.insert(key.into(), figure);
                }
            }
            if let Some(c) = &a.created_at {
                m.insert("created_at".into(), c.clone());
            }
            if let Some(age) = a.age {
                m.insert("age".into(), age.to_string());
            }
            if let Some(did) = a.did_nostr.as_deref().filter(|d| !d.is_empty()) {
                m.insert("did_nostr".into(), did.to_string());
            }
            if l.target != 0 {
                m.insert("target_node_id".into(), l.target.to_string());
            }
            g.nodes.push(n);
        }
        for (_, s) in &live {
            for (_, t) in &live {
                if s.id == t.id {
                    continue;
                }
                let w =
                    if s.agent.agent_type == "coordinator" || t.agent.agent_type == "coordinator" {
                        0.8
                    } else if s.agent.status == "active" && t.agent.status == "active" {
                        0.5
                    } else {
                        0.2
                    };
                let mut e = Edge::new(s.id, t.id, w);
                e.edge_type = Some("agent_collaboration".to_string());
                let md = e.metadata.get_or_insert_with(HashMap::new);
                md.insert(
                    "communication_type".to_string(),
                    "agent_collaboration".to_string(),
                );
                md.insert("intensity".to_string(), w.to_string());
                g.edges.push(e);
            }
        }
        g
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::binary_protocol::{decode_agent_actions, encode_agent_actions};

    /// An agent exactly as `AgentMonitorActor` builds it from a Management API task
    /// (`agent_monitor_actor.rs:674-693`): the task id is a string.
    fn agent(id: &str, status: &str) -> Agent {
        Agent {
            id: id.to_string(),
            name: format!("agent {id}"),
            agent_type: "coder".to_string(),
            status: status.to_string(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            cpu_usage: Some(1.0),
            memory_usage: Some(2.0),
            health: Some(100.0),
            workload: Some(0.5),
            tokens: None,
            created_at: None,
            age: None,
            did_nostr: None,
        }
    }

    fn state_of(ev: &AgentActionEvent) -> String {
        let v: serde_json::Value = serde_json::from_slice(&ev.payload).unwrap();
        v["state"].as_str().unwrap().to_string()
    }

    fn action(source: u32, target: u32, ts: u32) -> AgentActionEvent {
        AgentActionEvent {
            source_agent_id: AGENT_NODE_FLAG | source,
            target_node_id: target,
            action_type: 1,
            timestamp: ts,
            duration_ms: 0,
            payload: Vec::new(),
        }
    }

    /// An event is hidden by the number of its target alone (`broadcast_agent_actions`). The agent
    /// moves on, and the number can pass to another page, so what was said about a private node
    /// would reach people who may not see it.
    #[test]
    fn what_an_agent_said_about_its_work_is_never_repeated() {
        let mut f = RosterFeed::new();
        let said = serde_json::json!({ "name": "coder 1", "intent": "Editing my diary" });
        f.hear(&mut action(7, 2, 1_000), &said);
        let mut words = Vec::new();
        for (target, now) in [(2, 6_000), (0, 11_000), (1, 16_000)] {
            f.hear(&mut action(7, target, now - 100), &serde_json::Value::Null);
            words.extend(f.tick(KEEPALIVE_MS, now));
        }
        assert_eq!(
            words.iter().map(|e| e.target_node_id).collect::<Vec<_>>(),
            [2, 2, 1]
        );
        for event in &words {
            let payload: serde_json::Value = serde_json::from_slice(&event.payload).unwrap();
            let want = serde_json::json!({ "state": STATE_WORKING, "name": "coder 1" });
            assert_eq!(payload, want);
        }
        // Nor what it needs, when it waits for its user on that node.
        let asks = serde_json::json!({ "name": "coder 1", "state": "blocked", "intent": "Read my diary?" });
        f.hear(&mut action(7, 2, 17_000), &asks);
        for event in f.tick(KEEPALIVE_MS, 21_000) {
            let payload: serde_json::Value = serde_json::from_slice(&event.payload).unwrap();
            let want =
                serde_json::json!({ "state": STATE_WORKING, "name": "coder 1", "blocked": true });
            assert_eq!(payload, want);
            words.push(event);
        }
        assert_eq!(words.len(), 4);
    }

    /// An agent on no roster that stops to wait for its user stays named, on its node.
    #[test]
    fn an_agent_known_only_by_its_actions_is_named_until_it_has_long_been_quiet() {
        let mut f = RosterFeed::new();
        let said = serde_json::json!({"intent": "Which gate?", "name": "coder 1"});
        f.hear(&mut action(7, 42, 1_000), &said);
        let mut named = 0;
        let mut ts = 1_000;
        for second in 1..=(HUB_QUIET_MS / 1_000) {
            ts += 1_000;
            for ev in f.tick(1_000, ts) {
                assert_eq!(ev.source_agent_id, AGENT_NODE_FLAG | 7);
                assert_eq!(ev.target_node_id, 42);
                if second * 1_000 < HUB_QUIET_MS {
                    assert_eq!(state_of(&ev), STATE_WORKING);
                    let v: serde_json::Value = serde_json::from_slice(&ev.payload).unwrap();
                    assert_eq!(v["name"], "coder 1");
                    let quiet = (second >= 60).then_some(second);
                    assert_eq!(v["quiet_s"].as_u64(), quiet, "after {second} s");
                    named += 1;
                } else {
                    assert_eq!(state_of(&ev), STATE_RETIRED);
                }
            }
        }
        assert_eq!(named as u64, HUB_QUIET_MS / KEEPALIVE_MS - 1);
        assert!(
            f.tick(KEEPALIVE_MS, ts + 5_000).is_empty(),
            "and then never"
        );
        assert!(f.view().nodes.is_empty(), "it is on no roster");
    }

    #[test]
    fn an_action_after_a_keep_alive_is_newer_and_starts_the_wait_again() {
        let mut f = RosterFeed::new();
        let none = serde_json::json!({});
        f.hear(&mut action(7, 42, 1_000), &none);
        let kept = f.tick(HUB_QUIET_MS - 1_000, 9_000);
        assert_eq!(kept.len(), 1);
        // The agent's clock is behind the server's.
        let mut late = action(7, 43, 2_000);
        f.hear(&mut late, &none);
        assert!(late.timestamp > kept[0].timestamp);
        let next = f.tick(KEEPALIVE_MS, 14_000);
        assert_eq!(state_of(&next[0]), STATE_WORKING);
        assert_eq!(next[0].target_node_id, 43);
        let said = |ev: &AgentActionEvent| String::from_utf8(ev.payload.clone()).unwrap();
        assert!(said(&kept[0]).contains("quiet_s"));
        assert!(!said(&next[0]).contains("quiet_s"), "at work again at once");
    }

    /// Only silence that nobody explains is reported: not a finished agent's, and not that of
    /// one on a roster, whose producer knows its state.
    #[test]
    fn a_finished_agent_and_one_on_a_roster_are_never_reported_silent() {
        let mut f = RosterFeed::new();
        f.apply(RosterSource::Mcp, &[agent("t", "active")], &[], 1_000);
        let done = serde_json::json!({"state": "done"});
        f.hear(&mut action(7, 42, 1_000), &done);
        let out = f.tick(10 * HUB_NO_WORD_MS, 601_000);
        assert_eq!(out.len(), 2);
        assert!(out
            .iter()
            .all(|ev| !String::from_utf8_lossy(&ev.payload).contains("quiet_s")));
    }

    fn says_blocked(ev: &AgentActionEvent) -> bool {
        let v: serde_json::Value = serde_json::from_slice(&ev.payload).unwrap();
        assert_eq!(v["state"], STATE_WORKING, "a word the desktop knows");
        assert!(v["blocked"].as_bool() != Some(true) || v.get("quiet_s").is_none());
        v["blocked"].as_bool().unwrap_or(false)
    }

    #[test]
    fn an_agent_that_says_it_is_blocked_stays_so_until_its_next_action() {
        let mut f = RosterFeed::new();
        let blocked = serde_json::json!({"state": "blocked", "intent": "Which gate?"});
        f.hear(&mut action(7, 42, 1_000), &blocked);
        assert!(says_blocked(&f.tick(KEEPALIVE_MS, 6_000)[0]));
        let late = f.tick(10 * HUB_NO_WORD_MS, 700_000);
        assert!(says_blocked(&late[0]), "however long it waits");
        f.hear(&mut action(7, 42, 701_000), &serde_json::json!({}));
        assert!(!says_blocked(&f.tick(KEEPALIVE_MS, 706_000)[0]));
    }

    #[test]
    fn a_roster_agent_is_blocked_by_its_own_word_or_its_rosters() {
        let mut f = RosterFeed::new();
        f.apply(RosterSource::Mcp, &[agent("t", "active")], &[], 1_000);
        let said = serde_json::json!({"taskId": "t", "state": "blocked"});
        assert!(f.join(&mut action(9, 42, 1_100), &said));
        assert!(says_blocked(&f.tick(KEEPALIVE_MS, 6_000)[0]));
        let polled = f.apply(RosterSource::Mcp, &[agent("t", "active")], &[], 7_000);
        assert!(polled.is_empty(), "the same roster again is no news");
        assert!(says_blocked(&f.tick(KEEPALIVE_MS, 11_000)[0]));
        assert!(f.join(
            &mut action(9, 42, 12_000),
            &serde_json::json!({"taskId": "t"})
        ));
        assert!(!says_blocked(&f.tick(KEEPALIVE_MS, 16_000)[0]));

        let polled = f.apply(RosterSource::Mcp, &[agent("t", "Blocked")], &[], 17_000);
        assert!(says_blocked(&polled[0]), "at once");
        let polled = f.apply(RosterSource::Mcp, &[agent("t", "active")], &[], 18_000);
        assert!(!says_blocked(&polled[0]));
    }

    #[test]
    fn over_the_limit_a_blocked_agent_stays() {
        let mut f = RosterFeed::new();
        let blocked = serde_json::json!({"state": "blocked"});
        f.hear(&mut action(1, 1, 1_000), &blocked);
        f.tick(1_000, 2_000);
        for id in 2..=MAX_HUB_AGENTS as u32 + 1 {
            f.hear(&mut action(id, 1, 2_100), &serde_json::json!({}));
        }
        let out = f.tick(1_000, 3_000);
        assert_eq!(out.len(), 1);
        assert_ne!(out[0].source_agent_id, AGENT_NODE_FLAG | 1);
    }

    #[test]
    fn only_so_many_agents_are_named_from_their_actions() {
        let mut f = RosterFeed::new();
        let none = serde_json::json!({});
        for id in 1..=MAX_HUB_AGENTS as u32 {
            f.hear(&mut action(id, 1, 1_000), &none);
        }
        f.tick(1_000, 2_000);
        f.hear(&mut action(9_999, 1, 2_500), &none);
        let out = f.tick(1_000, 3_000);
        assert_eq!(out.len(), 1);
        assert_eq!(state_of(&out[0]), STATE_RETIRED);
        assert_ne!(out[0].source_agent_id, AGENT_NODE_FLAG | 9_999);
        assert_eq!(f.tick(KEEPALIVE_MS, 9_000).len(), MAX_HUB_AGENTS);
    }

    #[test]
    fn agents_with_a_producer_of_their_own_are_not_named_twice() {
        let mut f = RosterFeed::new();
        let none = serde_json::json!({});
        f.apply(RosterSource::Mcp, &[agent("t", "active")], &[], 1_000);
        f.hear(&mut action(band_id("t"), 5, 1_100), &none);
        f.hear(&mut action(0xD001, 5, 1_100), &none);
        f.hear(&mut action(0, 5, 1_100), &none);
        assert_eq!(f.tick(KEEPALIVE_MS, 6_000).len(), 1, "the roster's one");
        // One that says it leaves has left.
        f.hear(&mut action(8, 5, 7_000), &none);
        f.hear(
            &mut action(8, 0, 7_100),
            &serde_json::json!({"state": "retired"}),
        );
        assert_eq!(f.tick(KEEPALIVE_MS, 12_000).len(), 1);
    }

    fn said(ev: &AgentActionEvent) -> serde_json::Value {
        serde_json::from_slice(&ev.payload).unwrap()
    }

    #[test]
    fn the_view_names_only_the_figures_the_producer_told() {
        let mut f = RosterFeed::new();
        let mut bare = agent("bare", "active");
        (bare.cpu_usage, bare.memory_usage) = (None, None);
        (bare.health, bare.workload) = (None, None);
        let mut full = agent("full", "active");
        full.tokens = Some(7);
        f.apply(RosterSource::Mcp, &[bare, full], &[], 1_000);
        let view = f.view();
        let of = |id: &str| {
            &view
                .nodes
                .iter()
                .find(|n| n.metadata_id == id)
                .unwrap()
                .metadata
        };
        for (key, told) in [
            ("cpu_usage", "1"),
            ("memory_usage", "2"),
            ("health", "100"),
            ("workload", "0.5"),
            ("tokens", "7"),
        ] {
            assert_eq!(of("bare").get(key), None, "{key}");
            assert_eq!(of("full").get(key).map(String::as_str), Some(told), "{key}");
        }
    }

    #[test]
    fn an_agent_that_said_done_is_named_done() {
        let mut f = RosterFeed::new();
        f.hear(
            &mut action(7, 42, 1_000),
            &serde_json::json!({"state": "done"}),
        );
        assert_eq!(said(&f.tick(KEEPALIVE_MS, 6_000)[0])["state"], STATE_DONE);
    }

    #[test]
    fn an_action_with_no_target_leaves_the_agent_on_its_node() {
        let mut f = RosterFeed::new();
        let none = serde_json::json!({});
        f.hear(&mut action(7, 42, 1_000), &none);
        f.hear(&mut action(7, 0, 2_000), &none);
        assert_eq!(f.tick(KEEPALIVE_MS, 6_000)[0].target_node_id, 42);
    }

    #[test]
    fn an_id_a_roster_takes_over_is_not_named_twice() {
        let mut f = RosterFeed::new();
        f.hear(&mut action(band_id("t"), 5, 500), &serde_json::json!({}));
        f.apply(RosterSource::Mcp, &[agent("t", "active")], &[], 1_000);
        assert_eq!(f.tick(KEEPALIVE_MS, 6_000).len(), 1);
    }

    /// F8: a producer that knows an agent's work node (the mock roster) has it on the spawn
    /// frame itself, so the desktop marker spawns beside its node instead of jumping there on
    /// the first keep-alive five seconds later.
    #[test]
    fn the_spawn_frame_carries_the_producers_target() {
        let mut f = RosterFeed::new();
        let out = f.apply(
            RosterSource::Mock,
            &[agent("m1", "active")],
            &[("m1".to_string(), 77)],
            1_000,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].target_node_id, 77,
            "the spawn frame already names the work node"
        );
        // A later roster that names a different node updates it on the next frame.
        let out = f.apply(
            RosterSource::Mock,
            &[agent("m1", "Completed")],
            &[("m1".to_string(), 78)],
            2_000,
        );
        assert_eq!(out[0].target_node_id, 78);
    }

    #[test]
    fn a_spawned_agent_gets_a_working_frame_in_the_real_band() {
        let mut f = RosterFeed::new();
        let out = f.apply(
            RosterSource::ManagementApi,
            &[agent("task-1", "Running")],
            &[],
            1_000,
        );
        assert_eq!(out.len(), 1);
        let id = out[0].source_agent_id;
        assert_eq!(id, f.wire_id("task-1").unwrap());
        assert_eq!(id & AGENT_NODE_FLAG, AGENT_NODE_FLAG);
        assert!(is_real_agent_id(id));
        let bare = id & 0x03FF_FFFF;
        assert!(!(0xD001..=0xD0FF).contains(&bare), "never the demo range");
        assert!(bare >= REAL_AGENT_BASE, "never a compact graph node id");
        assert_eq!(state_of(&out[0]), STATE_WORKING);
        assert_eq!(out[0].target_node_id, 0);
    }

    #[test]
    fn the_id_is_stable_across_roster_updates_and_derived_from_the_key() {
        let mut f = RosterFeed::new();
        f.apply(
            RosterSource::ManagementApi,
            &[agent("task-1", "Running")],
            &[],
            1_000,
        );
        let first = f.wire_id("task-1").unwrap();
        let out = f.apply(
            RosterSource::ManagementApi,
            &[agent("task-0", "Running"), agent("task-1", "Running")],
            &[],
            2_000,
        );
        assert_eq!(f.wire_id("task-1"), Some(first));
        assert_eq!(out.len(), 1, "only the new agent gets a frame");
        assert_eq!(first & 0x03FF_FFFF, band_id("task-1"));
        // A fresh feed (a server restart) derives the same id.
        let mut g = RosterFeed::new();
        g.apply(
            RosterSource::ManagementApi,
            &[agent("task-1", "Running")],
            &[],
            1,
        );
        assert_eq!(g.wire_id("task-1"), Some(first));
    }

    #[test]
    fn a_hash_collision_probes_upward_and_both_ids_stay_stable() {
        fn same(_: &str) -> u32 {
            REAL_AGENT_BASE | 7
        }
        let mut f = RosterFeed::with_hasher(same);
        f.apply(
            RosterSource::ManagementApi,
            &[agent("a", "Running"), agent("b", "Running")],
            &[],
            1,
        );
        assert_eq!(f.wire_id("a"), Some(AGENT_NODE_FLAG | REAL_AGENT_BASE | 7));
        assert_eq!(f.wire_id("b"), Some(AGENT_NODE_FLAG | REAL_AGENT_BASE | 8));
        f.apply(
            RosterSource::ManagementApi,
            &[agent("b", "Running"), agent("a", "Running")],
            &[],
            2,
        );
        assert_eq!(f.wire_id("a"), Some(AGENT_NODE_FLAG | REAL_AGENT_BASE | 7));
        assert_eq!(f.wire_id("b"), Some(AGENT_NODE_FLAG | REAL_AGENT_BASE | 8));
    }

    #[test]
    fn finishing_sends_done_and_keepalives_keep_a_finished_agent_present() {
        let mut f = RosterFeed::new();
        f.apply(
            RosterSource::ManagementApi,
            &[agent("task-1", "Running")],
            &[],
            1_000,
        );
        let out = f.apply(
            RosterSource::ManagementApi,
            &[agent("task-1", "Completed")],
            &[],
            2_000,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(state_of(&out[0]), STATE_DONE);
        // Nothing for 4.9 s, then a keep-alive with the done state; repeated past the TTL.
        assert!(f.tick(4_900, 6_900).is_empty());
        for k in 0..8 {
            let ka = f.tick(5_000, 12_000 + k * 5_000);
            assert_eq!(ka.len(), 1);
            assert_eq!(state_of(&ka[0]), STATE_DONE);
        }
        // An unchanged roster sends nothing.
        assert!(f
            .apply(
                RosterSource::ManagementApi,
                &[agent("task-1", "Completed")],
                &[],
                60_000
            )
            .is_empty());
    }

    /// Owner decision 2026-11-01 (F2): leaving the roster is finishing, and a finished agent is
    /// held at the scene edge until it actually leaves. The feed has no timer: `done` at once,
    /// `done` keep-alives for as long as it is held, and no `retired` however long that is.
    #[test]
    fn a_finished_agent_is_held_with_no_timer_and_never_retired_by_time() {
        let mut f = RosterFeed::new();
        f.apply(
            RosterSource::ManagementApi,
            &[agent("task-1", "Running")],
            &[],
            1_000,
        );
        let id = f.wire_id("task-1").unwrap();

        let out = f.apply(RosterSource::ManagementApi, &[], &[], 2_000);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].source_agent_id, id);
        assert_eq!(state_of(&out[0]), STATE_DONE);
        assert_eq!(f.wire_id("task-1"), Some(id), "present once done");

        // Many frames later (an hour of keep-alives, and rosters that still omit it) it is
        // still embodied on `done`, and nothing retired it.
        let mut now = 2_000u32;
        for _ in 0..720 {
            now += KEEPALIVE_MS as u32;
            let ka = f.tick(KEEPALIVE_MS, now);
            assert_eq!(ka.len(), 1);
            assert_eq!(ka[0].source_agent_id, id);
            assert_eq!(state_of(&ka[0]), STATE_DONE);
            assert!(f
                .apply(RosterSource::ManagementApi, &[], &[], now)
                .is_empty());
        }
        assert_eq!(f.wire_id("task-1"), Some(id));
    }

    /// An agent that reported itself done and is then no longer named has left the roster: one
    /// `retired`, and the id is freed. The only retirement by departure.
    #[test]
    fn a_done_agent_that_leaves_the_roster_is_retired_once_and_frees_its_id() {
        let mut f = RosterFeed::new();
        f.apply(RosterSource::Rest, &[agent("dev-1", "active")], &[], 1_000);
        let id = f.wire_id("dev-1").unwrap();
        let out = f.apply(
            RosterSource::Rest,
            &[agent("dev-1", "Completed")],
            &[],
            3_000,
        );
        assert_eq!(state_of(&out[0]), STATE_DONE);
        // Still listed, still done: held, however long.
        assert!(f
            .apply(
                RosterSource::Rest,
                &[agent("dev-1", "Completed")],
                &[],
                900_000
            )
            .is_empty());
        assert_eq!(f.wire_id("dev-1"), Some(id));
        // It leaves.
        let end = f.apply(RosterSource::Rest, &[], &[], 901_000);
        assert_eq!(end.len(), 1);
        assert_eq!(end[0].source_agent_id, id);
        assert_eq!(state_of(&end[0]), STATE_RETIRED);
        assert_eq!(f.wire_id("dev-1"), None);
        assert!(f.tick(KEEPALIVE_MS, 910_000).is_empty());
        assert!(f.apply(RosterSource::Rest, &[], &[], 911_000).is_empty());
    }

    /// The memory bound: past `MAX_HELD_FINISHED` the oldest held agent is retired, one frame each.
    #[test]
    fn held_finished_agents_are_bounded_and_the_oldest_goes_first() {
        let mut f = RosterFeed::new();
        let mut now = 1_000u32;
        for n in 0..=MAX_HELD_FINISHED {
            let key = format!("t{n}");
            f.apply(
                RosterSource::ManagementApi,
                &[agent(&key, "Running")],
                &[],
                now,
            );
            now += 10;
            let out = f.apply(RosterSource::ManagementApi, &[], &[], now);
            now += 10;
            let states: Vec<String> = out.iter().map(state_of).collect();
            if n < MAX_HELD_FINISHED {
                assert_eq!(states, vec![STATE_DONE], "agent {n} is held");
            } else {
                // the 65th finish pushes the oldest (t0) out
                assert_eq!(
                    states,
                    vec![STATE_DONE.to_string(), STATE_RETIRED.to_string()]
                );
            }
        }
        assert_eq!(f.wire_id("t0"), None, "the oldest was retired");
        assert!(f.wire_id("t1").is_some());
        assert_eq!(f.len(), MAX_HELD_FINISHED);
    }

    /// A task that reappears while held is working again and is not retired.
    #[test]
    fn an_agent_back_in_the_roster_during_its_run_is_working_again() {
        let mut f = RosterFeed::new();
        f.apply(
            RosterSource::ManagementApi,
            &[agent("task-1", "Running")],
            &[],
            1_000,
        );
        let id = f.wire_id("task-1").unwrap();
        f.apply(RosterSource::ManagementApi, &[], &[], 2_000);
        let back = f.apply(
            RosterSource::ManagementApi,
            &[agent("task-1", "Running")],
            &[],
            5_000,
        );
        assert_eq!(back.len(), 1);
        assert_eq!(state_of(&back[0]), STATE_WORKING);
        assert_eq!(f.wire_id("task-1"), Some(id));
        assert!(f
            .tick(KEEPALIVE_MS, 40_000)
            .iter()
            .all(|e| state_of(e) != STATE_RETIRED));
    }

    #[test]
    fn a_producer_never_retires_another_producers_agents() {
        let mut f = RosterFeed::new();
        f.apply(RosterSource::Rest, &[agent("dev-1", "active")], &[], 1);
        let out = f.apply(
            RosterSource::ManagementApi,
            &[agent("task-1", "Running")],
            &[],
            2,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(state_of(&out[0]), STATE_WORKING);
        assert_eq!(f.len(), 2);
        let task = f.wire_id("task-1").unwrap();
        let out = f.apply(RosterSource::ManagementApi, &[], &[], 3);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].source_agent_id, task);
        assert_eq!(state_of(&out[0]), STATE_DONE);
        // Nothing retires by time; and an empty ManagementApi roster never touches dev-1.
        assert!(f.tick(1, 3_000_000).is_empty());
        assert!(f
            .apply(RosterSource::ManagementApi, &[], &[], 3_000_001)
            .is_empty());
        assert!(f.wire_id("dev-1").is_some());
        assert!(
            f.wire_id("task-1").is_some(),
            "held at the edge until it leaves"
        );
    }

    #[test]
    fn a_hub_action_naming_a_roster_task_joins_that_agent_on_one_clock() {
        let mut f = RosterFeed::new();
        f.apply(
            RosterSource::ManagementApi,
            &[agent("task-1", "Running")],
            &[],
            5_000,
        );
        let mut ev = AgentActionEvent {
            source_agent_id: AGENT_NODE_FLAG | 1003,
            target_node_id: 42,
            action_type: 1,
            timestamp: 5_000, // same millisecond as the spawn frame
            duration_ms: 900,
            payload: Vec::new(),
        };
        assert!(f.join(&mut ev, &serde_json::json!({ "taskId": "task-1" })));
        assert_eq!(ev.source_agent_id, f.wire_id("task-1").unwrap());
        assert!(ev.timestamp > 5_000, "strictly after the spawn frame");
        // Its target is the agent's work node in the next keep-alive.
        let ka = f.tick(KEEPALIVE_MS, 9_000);
        assert_eq!(ka[0].target_node_id, 42);
        // No task id, or an unknown one: untouched.
        let mut other = ev.clone();
        other.source_agent_id = AGENT_NODE_FLAG | 1004;
        assert!(!f.join(&mut other, &serde_json::json!({ "agent": "coder" })));
        assert!(!f.join(&mut other, &serde_json::json!({ "task_id": "task-9" })));
        assert_eq!(other.source_agent_id, AGENT_NODE_FLAG | 1004);
    }

    #[test]
    fn the_view_is_keyed_by_wire_id_and_carries_no_position_source() {
        let mut f = RosterFeed::new();
        let mut a = agent("task-1", "Running");
        a.did_nostr = Some(format!("did:nostr:{}", "a".repeat(64)));
        f.apply(
            RosterSource::ManagementApi,
            &[a, agent("task-2", "Running")],
            &[],
            1,
        );
        let v = f.view();
        assert_eq!(v.nodes.len(), 2);
        let n = v.nodes.iter().find(|n| n.metadata_id == "task-1").unwrap();
        assert_eq!(n.id | AGENT_NODE_FLAG, f.wire_id("task-1").unwrap());
        assert!(n.metadata.contains_key("did_nostr"));
        assert_eq!(v.edges.len(), 2);
    }

    /// The shared fixture both clients decode (`tests/fixtures/agents/real-agent-frames.v1.json`):
    /// the real encoder's bytes for a `task-1` spawn, keep-alive, done and retirement. Run with
    /// `UPDATE_FIXTURES=1` to rewrite it after an intended wire change.
    #[test]
    fn the_shared_real_agent_frame_fixture_is_current() {
        let mut f = RosterFeed::new();
        // Evaluated in order: the feed's state advances spawn → keep-alive → done → retired.
        let frames: Vec<(&str, Vec<AgentActionEvent>)> = vec![
            (
                "spawn",
                f.apply(
                    RosterSource::ManagementApi,
                    &[agent("task-1", "Running")],
                    &[],
                    1_000,
                ),
            ),
            ("keepalive", f.tick(KEEPALIVE_MS, 6_000)),
            (
                "done",
                f.apply(
                    RosterSource::ManagementApi,
                    &[agent("task-1", "Completed")],
                    &[],
                    7_000,
                ),
            ),
            // The agent leaves the roster: the one `retired`.
            (
                "retired",
                f.apply(RosterSource::ManagementApi, &[], &[], 9_000),
            ),
        ];
        let json_frames: Vec<serde_json::Value> = frames
            .iter()
            .map(|(name, evs)| {
                let frame = encode_agent_actions(evs);
                // The batch payload as the clients' decoders take it: the frame minus its
                // leading message-type byte (`0x23`).
                assert_eq!(frame[0], 0x23);
                let bytes = &frame[1..];
                let decoded = decode_agent_actions(bytes).expect("round-trips");
                assert_eq!(decoded.len(), evs.len());
                let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                serde_json::json!({
                    "name": name,
                    "hex": hex,
                    "events": evs.iter().map(|e| serde_json::json!({
                        "sourceAgentId": e.source_agent_id,
                        "targetNodeId": e.target_node_id,
                        "actionType": e.action_type,
                        "timestamp": e.timestamp,
                        "durationMs": e.duration_ms,
                        "payload": serde_json::from_slice::<serde_json::Value>(&e.payload).unwrap(),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let doc = serde_json::json!({
            "schema": "visionclaw.real-agent-frames.v1",
            "agentKey": "task-1",
            "wireId": f_wire_id_for("task-1"),
            "frames": json_frames,
        });
        let text = serde_json::to_string_pretty(&doc).unwrap() + "\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/agents/real-agent-frames.v1.json");
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &text).unwrap();
        }
        let committed = std::fs::read_to_string(&path).expect("fixture committed");
        assert_eq!(
            committed, text,
            "the real-agent frame fixture is stale; rerun with UPDATE_FIXTURES=1"
        );
    }

    fn f_wire_id_for(key: &str) -> u32 {
        AGENT_NODE_FLAG | band_id(key)
    }
}
