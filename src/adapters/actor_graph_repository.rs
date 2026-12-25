//! Actor-based Graph Repository Adapter
//!
//! Implements GraphRepository port using the existing GraphServiceActor.
//! This allows gradual migration - queries use CQRS while actor handles writes.

use actix::Addr;
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;

use crate::actors::graph_actor::{AutoBalanceNotification, PhysicsState};
use crate::actors::graph_state_actor::GraphStateActor;
use crate::actors::messages as actor_msgs;
use crate::ports::graph_repository::{GraphRepository, GraphRepositoryError, Result};
use glam::Vec3;
use visionclaw_domain::models::edge::Edge;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;

pub struct ActorGraphRepository {
    actor_addr: Addr<GraphStateActor>,
}

impl ActorGraphRepository {
    pub fn new(actor_addr: Addr<GraphStateActor>) -> Self {
        Self { actor_addr }
    }
}

#[async_trait]
impl GraphRepository for ActorGraphRepository {
    async fn add_nodes(&self, nodes: Vec<Node>) -> Result<Vec<u32>> {
        let mut added_ids = Vec::with_capacity(nodes.len());

        for node in nodes {
            let node_id = node.id;

            self.actor_addr
                .send(actor_msgs::AddNode { node })
                .await
                .map_err(|e| GraphRepositoryError::AccessError(format!("Mailbox error: {}", e)))?
                .map_err(GraphRepositoryError::AccessError)?;

            added_ids.push(node_id);
        }

        Ok(added_ids)
    }

    async fn add_edges(&self, edges: Vec<Edge>) -> Result<Vec<String>> {
        let mut added_ids = Vec::with_capacity(edges.len());

        for edge in edges {
            let edge_id = edge.id.clone();

            self.actor_addr
                .send(actor_msgs::AddEdge { edge })
                .await
                .map_err(|e| GraphRepositoryError::AccessError(format!("Mailbox error: {}", e)))?
                .map_err(GraphRepositoryError::AccessError)?;

            added_ids.push(edge_id);
        }

        Ok(added_ids)
    }

    async fn update_positions(
        &self,
        updates: Vec<(u32, crate::ports::graph_repository::BinaryNodeData)>,
    ) -> Result<()> {
        // GraphStateActor doesn't handle physics operations
        // Physics updates are handled by PhysicsOrchestratorActor
        log::debug!("ActorGraphRepository: update_node_positions called with {} updates but GraphStateActor doesn't handle physics", updates.len());
        Ok(())
    }

    async fn get_graph(&self) -> Result<Arc<GraphData>> {
        self.actor_addr
            .send(actor_msgs::GetGraphData)
            .await
            .map_err(|e| GraphRepositoryError::AccessError(format!("Mailbox error: {}", e)))?
            .map_err(GraphRepositoryError::AccessError)
    }

    async fn get_node_map(&self) -> Result<Arc<HashMap<u32, Node>>> {
        self.actor_addr
            .send(actor_msgs::GetNodeMap)
            .await
            .map_err(|e| GraphRepositoryError::AccessError(format!("Mailbox error: {}", e)))?
            .map_err(GraphRepositoryError::AccessError)
    }

    async fn get_physics_state(&self) -> Result<PhysicsState> {
        // GraphStateActor doesn't handle physics operations
        // Return default/empty physics state
        log::debug!("ActorGraphRepository: get_physics_state called but GraphStateActor doesn't handle physics");
        Ok(PhysicsState::default())
    }

    async fn get_node_positions(&self) -> Result<Vec<(u32, Vec3)>> {
        let node_map = self.get_node_map().await?;

        let positions: Vec<(u32, Vec3)> = node_map
            .iter()
            .map(|(id, node)| (*id, Vec3::new(node.data.x, node.data.y, node.data.z)))
            .collect();

        Ok(positions)
    }

    async fn get_auto_balance_notifications(&self) -> Result<Vec<AutoBalanceNotification>> {
        // GraphStateActor doesn't handle physics operations
        // Return empty notification list
        log::debug!("ActorGraphRepository: get_auto_balance_notifications called but GraphStateActor doesn't handle physics");
        Ok(Vec::new())
    }
}
