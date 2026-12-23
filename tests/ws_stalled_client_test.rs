//! A `/wss`-style client that stays connected but never reads is closed by
//! the server once it has been congested for its stall timeout, and the
//! coordinator's client count drops, while a session that reads is still served.
//!
//! Real actix-web server, real `ClientCoordinatorActor`, real
//! `transport::capture_transport` on-connect hook; the session actor mirrors
//! how `SocketFlowServer` registers. The peer is a raw TCP client that does
//! the WebSocket handshake and then never reads, so the server's writes stall
//! and actix stops running the session actor: only the transport closer can
//! end the connection.

use actix::prelude::*;
use actix_web::{web, App, HttpRequest, HttpServer};
use actix_web_actors::ws;
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use visionclaw_domain::models::{graph::GraphData, node::Node};
use visionclaw_server::actors::client_coordinator_actor::ClientCoordinatorActor;
use visionclaw_server::actors::messages::{
    ClientBroadcastAck, ClientRecipients, CloseClientSession, ConfigureStream, GetClientCount,
    GetGraphData, NodeTypeArrays, PublishPositions, RegisterClient, SendInitialGraphLoad,
    SendToClientBinary, SendToClientText, UpdateNodeTypeArrays,
};
use visionclaw_server::handlers::socket_flow_handler::transport::{
    capture_transport, ConnTransport,
};
use visionclaw_server::utils::socket_flow_messages::BinaryNodeDataClient;

const STALL_TIMEOUT: Duration = Duration::from_secs(1);

struct Session {
    coordinator: Addr<ClientCoordinatorActor>,
    transport: Option<visionclaw_server::actors::messages::TransportCloser>,
    stopped: Arc<AtomicBool>,
}

impl Actor for Session {
    type Context = ws::WebsocketContext<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        let addr = ctx.address();
        let mut recipients = ClientRecipients::new(
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.clone().recipient(),
            addr.recipient(),
        )
        .with_stall_timeout(STALL_TIMEOUT);
        if let Some(t) = self.transport.clone() {
            recipients = recipients.with_transport(t);
        }
        self.coordinator.do_send(RegisterClient { recipients });
    }

    fn stopped(&mut self, _: &mut Self::Context) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

impl StreamHandler<Result<ws::Message, ws::ProtocolError>> for Session {
    fn handle(&mut self, _: Result<ws::Message, ws::ProtocolError>, _: &mut Self::Context) {}
}
impl Handler<SendToClientBinary> for Session {
    type Result = ();
    fn handle(&mut self, m: SendToClientBinary, ctx: &mut Self::Context) {
        // As `SocketFlowServer`: an empty frame only checks that the mailbox drains.
        if !m.0.is_empty() {
            ctx.binary(m.0);
        }
    }
}
impl Handler<SendToClientText> for Session {
    type Result = ();
    fn handle(&mut self, m: SendToClientText, ctx: &mut Self::Context) {
        ctx.text(m.0);
    }
}
impl Handler<SendInitialGraphLoad> for Session {
    type Result = ();
    fn handle(&mut self, _: SendInitialGraphLoad, _: &mut Self::Context) {}
}
impl Handler<CloseClientSession> for Session {
    type Result = ();
    fn handle(&mut self, _: CloseClientSession, ctx: &mut Self::Context) {
        ctx.close(None);
        ctx.stop();
    }
}

/// Stands in for the graph supervisor. A session is streamed only the nodes of the graph.
struct Graph(Arc<GraphData>);
impl Actor for Graph {
    type Context = Context<Self>;
}
impl Handler<GetGraphData> for Graph {
    type Result = Result<Arc<GraphData>, String>;
    fn handle(&mut self, _: GetGraphData, _: &mut Self::Context) -> Self::Result {
        Ok(self.0.clone())
    }
}

const NODES: u32 = 9478;

fn public_graph() -> Arc<GraphData> {
    let mut graph = GraphData::new();
    for id in 1..=NODES {
        let mut node = Node::new_with_id(format!("n{id}"), Some(id));
        node.metadata.insert("public".into(), "true".into());
        graph.nodes.push(node);
    }
    Arc::new(graph)
}

/// A second session that reads and acknowledges every chunk at once.
struct Reader {
    coordinator: Addr<ClientCoordinatorActor>,
    client_id: Option<usize>,
    acknowledged: Arc<AtomicUsize>,
}
impl Actor for Reader {
    type Context = Context<Self>;
    fn started(&mut self, ctx: &mut Self::Context) {
        let me = ctx.address();
        let recipients = ClientRecipients::new(
            me.clone().recipient(),
            me.clone().recipient(),
            me.clone().recipient(),
            me.recipient(),
        );
        self.coordinator
            .send(RegisterClient { recipients })
            .into_actor(self)
            .map(|id, act, _| act.client_id = Some(id.unwrap().unwrap()))
            .wait(ctx);
    }
}
impl Handler<SendToClientBinary> for Reader {
    type Result = ();
    fn handle(&mut self, m: SendToClientBinary, _: &mut Self::Context) {
        if m.0.is_empty() {
            return;
        }
        self.acknowledged.fetch_add(1, Ordering::SeqCst);
        self.coordinator.do_send(ClientBroadcastAck {
            sequence_id: u64::from_le_bytes(m.0[1..9].try_into().unwrap()),
            nodes_received: 0,
            timestamp: 0,
            client_id: self.client_id,
        });
    }
}
impl Handler<SendToClientText> for Reader {
    type Result = ();
    fn handle(&mut self, _: SendToClientText, _: &mut Self::Context) {}
}
impl Handler<SendInitialGraphLoad> for Reader {
    type Result = ();
    fn handle(&mut self, _: SendInitialGraphLoad, _: &mut Self::Context) {}
}
impl Handler<CloseClientSession> for Reader {
    type Result = ();
    fn handle(&mut self, _: CloseClientSession, ctx: &mut Self::Context) {
        ctx.stop();
    }
}

async fn client_count(c: &Addr<ClientCoordinatorActor>) -> usize {
    c.send(GetClientCount).await.unwrap().unwrap()
}

#[actix_rt::test]
async fn a_client_that_never_reads_is_closed_after_the_stall_timeout() {
    let mut actor = ClientCoordinatorActor::new();
    actor.set_graph_source(Graph(public_graph()).start().recipient());
    let coordinator = actor.start();
    let stopped = Arc::new(AtomicBool::new(false));

    let (coord, stop_flag) = (coordinator.clone(), stopped.clone());
    let server = HttpServer::new(move || {
        let (coord, stop_flag) = (coord.clone(), stop_flag.clone());
        App::new().route(
            "/wss",
            web::get().to(move |req: HttpRequest, stream: web::Payload| {
                let (coord, stop_flag) = (coord.clone(), stop_flag.clone());
                async move {
                    let transport = req.conn_data::<ConnTransport>().map(|t| t.closer());
                    ws::start(
                        Session {
                            coordinator: coord,
                            transport,
                            stopped: stop_flag,
                        },
                        &req,
                        stream,
                    )
                }
            }),
        )
    })
    .on_connect(capture_transport)
    .workers(1)
    .bind(("127.0.0.1", 0))
    .unwrap();
    let addr = server.addrs()[0];
    let srv = server.run();
    let handle = srv.handle();
    actix_rt::spawn(srv);
    // Let the server start its worker before the blocking client I/O below
    // (the client's std reads would otherwise block this runtime first).
    actix_rt::time::sleep(Duration::from_millis(300)).await;

    // Handshake, then never read again.
    let mut peer = std::net::TcpStream::connect(addr).unwrap();
    write!(
        peer,
        "GET /wss HTTP/1.1\r\nHost: t\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    )
    .unwrap();
    let mut buf = [0u8; 512];
    let n = peer.read(&mut buf).unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 101"));

    let registered_by = Instant::now() + Duration::from_secs(2);
    while client_count(&coordinator).await == 0 {
        assert!(Instant::now() < registered_by, "session never registered");
        actix_rt::time::sleep(Duration::from_millis(20)).await;
    }

    // Its acknowledgements must not keep the stalled session alive.
    let acknowledged = Arc::new(AtomicUsize::new(0));
    let _reader = Reader {
        coordinator: coordinator.clone(),
        client_id: None,
        acknowledged: acknowledged.clone(),
    }
    .start();

    // The classification (visibility policy) must have arrived before anything is streamed.
    coordinator.do_send(UpdateNodeTypeArrays {
        arrays: NodeTypeArrays {
            loaded: true,
            ..Default::default()
        },
    });
    // Fast chunk timeout: this peer never acknowledges, so each timeout rebuilds and resends a
    // chunk, which is what fills its socket buffer (and then its mailbox) in test time.
    coordinator.do_send(ConfigureStream {
        chunk_nodes: 2500,
        move_threshold: 0.0,
        ack_timeout_ms: 20,
    });

    // A moving ~9.5k-node layout: every tick every node is somewhere new, so there is always a
    // chunk to send to a client that has acknowledged nothing.
    let mut tick = 0f32;
    let started = Instant::now();
    let deadline = started + Duration::from_secs(20);
    while !stopped.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < deadline,
            "the never-reading client was not closed within 20 s"
        );
        tick += 1.0;
        coordinator.do_send(PublishPositions {
            positions: (1..=NODES)
                .map(|id| BinaryNodeDataClient {
                    node_id: id,
                    x: id as f32 + tick,
                    y: 0.0,
                    z: 0.0,
                    vx: 0.0,
                    vy: 0.0,
                    vz: 0.0,
                })
                .collect(),
        });
        actix_rt::time::sleep(Duration::from_millis(50)).await;
    }
    let closed_after = started.elapsed();
    eprintln!("never-reading client closed {closed_after:?} after streaming began");
    assert_eq!(
        client_count(&coordinator).await,
        1,
        "coordinator dropped it and kept the session that reads"
    );
    let acks = acknowledged.load(Ordering::SeqCst);
    assert!(
        acks > 20,
        "the reading session was served throughout: {acks}"
    );

    // The peer sees the connection gone: draining what was buffered ends in
    // EOF or a reset, never in "would block" on a live socket.
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut sink = vec![0u8; 1 << 20];
    let outcome = loop {
        match peer.read(&mut sink) {
            Ok(0) => break "eof",
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::ConnectionReset => break "reset",
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                break "still open"
            }
            Err(_) => break "error",
        }
    };
    assert_ne!(
        outcome, "still open",
        "the server must have closed the socket"
    );

    handle.stop(false).await;
}
