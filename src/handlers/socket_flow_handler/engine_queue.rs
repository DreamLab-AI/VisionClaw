//! What one connection tells the physics engine, delivered in the order it was said.
//!
//! Finding the engine can take a moment, for one while it is being replaced. If each message
//! looked for it by itself, the release of a node could land behind the next grab of it and free
//! a node that is in the hand.

use std::sync::Arc;

use actix::dev::ToEnvelope;
use actix::{Actor, Addr, Handler, Message};
use tokio::sync::mpsc;

use crate::actors::gpu::force_compute_actor::ForceComputeActor;
use crate::app_state::AppState;

type Delivery = Box<dyn FnOnce(&Addr<ForceComputeActor>) + Send>;

/// The way of one connection to the engine. It ends with the connection, after the last delivery.
#[derive(Default)]
pub(crate) struct EngineQueue(Option<mpsc::UnboundedSender<Delivery>>);

impl EngineQueue {
    /// Deliver `msg` after everything told before it. Waits for no answer. Without an engine the
    /// message is dropped: a new engine holds nothing.
    pub(crate) fn tell<M>(&mut self, app_state: &Arc<AppState>, msg: M)
    where
        M: Message + Send + 'static,
        M::Result: Send,
        ForceComputeActor: Handler<M>,
        <ForceComputeActor as Actor>::Context: ToEnvelope<ForceComputeActor, M>,
    {
        let queue = self.0.get_or_insert_with(|| {
            let (queue, mut waiting) = mpsc::unbounded_channel::<Delivery>();
            let app_state = app_state.clone();
            actix::spawn(async move {
                while let Some(deliver) = waiting.recv().await {
                    match app_state.get_gpu_compute_addr().await {
                        Some(engine) => deliver(&engine),
                        // What came while it was looked for goes too, or the queue would grow.
                        None => while waiting.try_recv().is_ok() {},
                    }
                }
            });
            queue
        });
        // `do_send` and not `send`: that one keeps its place only once the mailbox has room.
        let _ = queue.send(Box::new(move |engine| engine.do_send(msg)));
    }
}
