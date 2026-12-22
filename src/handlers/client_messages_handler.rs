use actix::{Actor, ActorContext, AsyncContext, StreamHandler};
use actix_web::{web, HttpRequest, HttpResponse};
use actix_web_actors::ws;
use log::{debug, info, warn};
use serde_json::json;
use std::time::{Duration, Instant};

use crate::AppState;

pub struct ClientMessagesWs {
    app_state: web::Data<AppState>,
    last_heartbeat: Instant,
}

impl ClientMessagesWs {
    pub fn new(app_state: web::Data<AppState>) -> Self {
        Self {
            app_state,
            last_heartbeat: Instant::now(),
        }
    }

    fn start_heartbeat(&self, ctx: &mut ws::WebsocketContext<Self>) {
        ctx.run_interval(Duration::from_secs(30), |act, ctx| {
            if Instant::now().duration_since(act.last_heartbeat) > Duration::from_secs(90) {
                warn!("Client messages WebSocket heartbeat timeout, disconnecting");
                ctx.stop();
                return;
            }
            ctx.ping(b"");
        });
    }

    fn start_message_stream(&self, ctx: &mut ws::WebsocketContext<Self>) {
        let rx = self.app_state.client_message_rx.clone();

        ctx.run_interval(Duration::from_millis(100), move |_act, ctx| {
            if let Ok(mut receiver) = rx.try_lock() {
                while let Ok(msg) = receiver.try_recv() {
                    let json = json!({
                        "type": "client_message",
                        "content": msg.content,
                        "timestamp": msg.timestamp.to_rfc3339(),
                        "session_id": msg.session_id,
                        "agent_id": msg.agent_id
                    });

                    ctx.text(json.to_string());
                    debug!("Forwarded a client message to WebSocket");
                }
            }
        });
    }
}

impl Actor for ClientMessagesWs {
    type Context = ws::WebsocketContext<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!("Client messages WebSocket connection established");
        self.start_heartbeat(ctx);
        self.start_message_stream(ctx);

        let init_json = json!({
            "type": "init",
            "status": "connected",
            "message": "Client message stream ready"
        });
        ctx.text(init_json.to_string());
    }

    fn stopped(&mut self, _ctx: &mut Self::Context) {
        info!("Client messages WebSocket connection closed");
    }
}

impl StreamHandler<Result<ws::Message, ws::ProtocolError>> for ClientMessagesWs {
    fn handle(&mut self, msg: Result<ws::Message, ws::ProtocolError>, ctx: &mut Self::Context) {
        match msg {
            Ok(ws::Message::Ping(msg)) => {
                self.last_heartbeat = Instant::now();
                ctx.pong(&msg);
            }
            Ok(ws::Message::Pong(_)) => {
                self.last_heartbeat = Instant::now();
            }
            Ok(ws::Message::Text(text)) => {
                debug!("Received WebSocket text of {} bytes", text.len());
            }
            Ok(ws::Message::Close(reason)) => {
                info!("Client messages WebSocket closing: {:?}", reason);
                ctx.stop();
            }
            Ok(ws::Message::Binary(_)) => {
                warn!("Binary messages not supported on client messages stream");
            }
            Err(e) => {
                warn!("WebSocket protocol error: {}", e);
                ctx.stop();
            }
            _ => {}
        }
    }
}

pub async fn websocket_client_messages(
    req: HttpRequest,
    stream: web::Payload,
    app_state: web::Data<AppState>,
) -> Result<HttpResponse, actix_web::Error> {
    info!("New client messages WebSocket connection request");

    let admission = match crate::handlers::socket_flow_handler::ws_upgrade::admit(
        &req,
        app_state.nostr_service.as_ref().map(|n| n.get_ref()),
    )
    .await
    {
        Ok(admission) => admission,
        Err(refused) => return Ok(refused),
    };

    let resp = admission.start(ClientMessagesWs::new(app_state), &req, stream);

    match resp {
        Ok(response) => Ok(response),
        Err(e) => {
            warn!("Failed to establish client messages WebSocket: {}", e);
            Err(e)
        }
    }
}
