use actix::prelude::*;
use log::{error, info, warn};

use super::types::SocketFlowServer;
use crate::adapters::sqlite_settings_repository::CURRENT_OWNER_PUBKEY;
use crate::ports::settings_repository::{SettingValue, SettingsRepository};
use crate::services::ontology_visibility::HiddenClasses;
use crate::services::owl_validator::ValidationReport;
use crate::settings::api::settings_routes::UserFilter;

/// The `filter_update` frame's filter as the coordinator message. The frame's keys are snake
/// case (`includeLinkedPages`/`serverRemove` are also read in camel case); a key the frame
/// omits takes its shipped default, except the linked-page scope, which then stays as it is.
pub(crate) fn filter_update_from_wire(
    client_id: usize,
    filter_data: &serde_json::Value,
) -> crate::actors::messages::UpdateClientFilter {
    use crate::actors::messages::UpdateClientFilter;
    let d = crate::settings::models::NodeFilterSettings::default();
    let flag = |keys: &[&str], fallback: bool| {
        keys.iter()
            .find_map(|k| filter_data.get(*k))
            .and_then(|v| v.as_bool())
            .unwrap_or(fallback)
    };
    let number = |key: &str, fallback: f64| {
        filter_data
            .get(key)
            .and_then(|v| v.as_f64())
            .unwrap_or(fallback)
    };
    UpdateClientFilter {
        client_id,
        enabled: flag(&["enabled"], d.enabled),
        quality_threshold: number("quality_threshold", d.quality_threshold),
        authority_threshold: number("authority_threshold", d.authority_threshold),
        filter_by_quality: flag(&["filter_by_quality"], d.filter_by_quality),
        filter_by_authority: flag(&["filter_by_authority"], d.filter_by_authority),
        filter_mode: filter_data
            .get("filter_mode")
            .and_then(|v| v.as_str())
            .map_or(d.filter_mode, str::to_string),
        max_nodes: filter_data
            .get("max_nodes")
            .and_then(|v| v.as_i64())
            .map(|n| n as i32),
        include_linked_pages: ["includeLinkedPages", "include_linked_pages"]
            .iter()
            .find_map(|k| filter_data.get(*k))
            .and_then(|v| v.as_bool()),
        server_remove: flag(&["server_remove", "serverRemove"], d.server_remove),
        held_topology: None,
    }
}

/// The `topologyRevision` a `filter_update` names, if any: the graph the client still holds from
/// an earlier connection. Opaque to clients, which return the string they were given.
fn claimed_revision(filter_data: &serde_json::Value) -> Option<String> {
    filter_data
        .get("topologyRevision")
        .and_then(|v| v.as_str())
        .filter(|r| !r.is_empty())
        .map(str::to_string)
}

/// Add the graph the client claims to hold, and pass the update on. The connect-time load's cap
/// comes from the settings; without it the claim is dropped and the client is sent the graph.
fn apply_with_held_topology(
    act: &SocketFlowServer,
    update: crate::actors::messages::UpdateClientFilter,
    revision: String,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    use crate::actors::messages::{GetSettings, HeldTopology};
    let settings = act
        .app_state
        .settings_addr
        .send(GetSettings)
        .timeout(std::time::Duration::from_secs(1));
    // `wait`, not `spawn`: a later filter_update must not overtake this one.
    ctx.wait(
        actix::fut::wrap_future::<_, SocketFlowServer>(settings).map(move |settings, act, ctx| {
            let held_topology = match settings {
                Ok(Ok(s)) => Some(HeldTopology {
                    revision,
                    connect_load_limit: super::types::resolve_initial_node_limit(
                        s.visualisation.graphs.knowledge.physics.initial_node_limit,
                    ),
                }),
                _ => {
                    warn!("filter_update: settings not read, sending the graph");
                    None
                }
            };
            let update = crate::actors::messages::UpdateClientFilter {
                held_topology,
                ..update
            };
            apply_filter(act, update, ctx);
        }),
    );
}

/// Handle "authenticate" message -- NIP-98 and legacy token/pubkey paths.
pub(crate) fn handle_authenticate(
    act: &mut SocketFlowServer,
    msg: &serde_json::Value,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    info!("Client sent authenticate message");

    // LAN-local full dev mode (VISIONCLAW_DEV_MODE=1): accept the authenticate
    // frame as dev admin with no NIP-98/token verification — the WS parity of the
    // REST full bypass. This grants power_user the moment the client sends its
    // `authenticate` frame (the Godot XR client always does), NOT passively at
    // TCP-connect; a client that never authenticates stays anon, same as normal
    // mode. The 403-ing HUD write buttons are REST and are covered unconditionally
    // by `verify_access` regardless of this WS path — this only lets the owner's
    // private nodes render and ungates WS-side writes (filter_update). Dev builds
    // only; stripped and boot-refused in release. See `utils::auth::dev_full_bypass_active`.
    #[cfg(any(debug_assertions, feature = "dev-auth"))]
    {
        if crate::utils::auth::dev_full_bypass_active() {
            let pubkey = crate::utils::auth::DEV_MODE_PUBKEY.to_string();
            act.pubkey = Some(pubkey.clone());
            act.is_power_user = true;
            act.access = crate::utils::auth::AccessLevel::Admin;
            act.dev_asserted = false;
            act.standing.set(None);
            act.desk.signed_in_as(None);
            // identity changed — invalidate any in-flight (pre-auth) sync.
            act.bump_sync_generation();
            if let Some(cid) = act.client_id {
                use crate::actors::messages::AuthenticateClient;
                act.client_manager_addr.do_send(AuthenticateClient {
                    client_id: cid,
                    pubkey: pubkey.clone(),
                    is_power_user: true,
                    read_access: super::ws_auth::read_access(&act.access, act.dev_asserted),
                    ephemeral: false,
                });
            }
            let response = serde_json::json!({
                "type": "authenticate_success",
                "pubkey": pubkey,
                "is_power_user": true,
                "timestamp": chrono::Utc::now().timestamp_millis()
            });
            if let Ok(msg_str) = serde_json::to_string(&response) {
                ctx.text(msg_str);
            }
            info!(
                "dev-mode: VISIONCLAW_DEV_MODE full bypass — WS authenticated as {} (power_user)",
                pubkey
            );
            // re-push a fresh filtered sync now that pubkey is set.
            act.send_full_state_sync(ctx);
            return;
        }
    }

    // VCX-01: the frame's credential (`event`, or `token` with `pubkey`) goes
    // through the same shared check as the upgrade carriers.
    #[cfg(any(debug_assertions, feature = "dev-auth"))]
    {
        // ADR-06 §D1 parity: the REST extractor accepts the literal
        // dev-session-token in dev builds (auth_extractor.rs). Same compile-time
        // gate as REST: stripped from release builds unless the dev-auth
        // feature is on, and only when the handshake marked this connection
        // dev-bypass-eligible (DEV_AUTH_LOOPBACK=1 + loopback peer).
        let token = msg.get("token").and_then(|t| t.as_str());
        let pubkey = msg.get("pubkey").and_then(|p| p.as_str());
        if let (Some("dev-session-token"), Some(_)) = (token, pubkey) {
            let is_ephemeral = msg
                .get("ephemeral")
                .and_then(|e| e.as_bool())
                .unwrap_or(false);
            if !act.dev_bypass_ok {
                warn!(
                    "dev-auth: rejected WS dev-session-token — requires DEV_AUTH_LOOPBACK=1 and a loopback peer"
                );
                let response = serde_json::json!({
                    "type": "authenticate_error",
                    "error": "dev-session-token not permitted (requires loopback + DEV_AUTH_LOOPBACK)",
                });
                if let Ok(msg_str) = serde_json::to_string(&response) {
                    ctx.text(msg_str);
                }
                return;
            }
            // A development token proves no key, so it signs in as the same user as over
            // REST, whatever key the frame names.
            let pubkey = crate::utils::auth::DEV_TOKEN_USER.to_string();
            act.pubkey = Some(pubkey.clone());
            act.is_power_user = true;
            act.access = crate::utils::auth::AccessLevel::Admin;
            act.dev_asserted = true;
            act.standing.set(None);
            act.desk.signed_in_as(None);
            // codex round-2: identity changed — invalidate in-flight sync.
            act.bump_sync_generation();
            if let Some(cid) = act.client_id {
                use crate::actors::messages::AuthenticateClient;
                act.client_manager_addr.do_send(AuthenticateClient {
                    client_id: cid,
                    pubkey: pubkey.clone(),
                    is_power_user: true,
                    read_access: super::ws_auth::read_access(&act.access, act.dev_asserted),
                    ephemeral: is_ephemeral,
                });
            }
            let response = serde_json::json!({
                "type": "authenticate_success",
                "pubkey": pubkey,
                "is_power_user": true,
                "ephemeral": is_ephemeral,
                "timestamp": chrono::Utc::now().timestamp_millis()
            });
            if let Ok(msg_str) = serde_json::to_string(&response) {
                ctx.text(msg_str);
            }
            info!(
                "dev-auth: WS dev-session-token accepted for pubkey {} (dev build)",
                pubkey
            );
            act.send_full_state_sync(ctx);
            return;
        }
    }

    let Some((carrier, credential)) = super::ws_auth::frame_credential(msg) else {
        let error_msg = serde_json::json!({
            "type": "error",
            "message": "Authentication requires 'event' (NIP-98) or both 'token' and 'pubkey'"
        });
        if let Ok(msg_str) = serde_json::to_string(&error_msg) {
            ctx.text(msg_str);
        }
        return;
    };
    // A legacy frame's `ephemeral` flag is the client's own statement about
    // its session; NIP-98 is a real identity and never ephemeral.
    let is_ephemeral = carrier == super::ws_auth::WsCarrier::AuthenticateToken
        && msg
            .get("ephemeral")
            .and_then(|e| e.as_bool())
            .unwrap_or(false);
    let nostr_service = act.app_state.nostr_service.clone();
    let client_id = act.client_id;
    let cm_addr = act.client_manager_addr.clone();
    let ws_url = act.connection_url.clone();

    ctx.spawn(
        actix::fut::wrap_future::<_, SocketFlowServer>(async move {
            let verified = super::ws_auth::verify(
                nostr_service.as_ref().map(|n| n.get_ref()),
                &credential,
                &ws_url,
            )
            .await;
            (verified, client_id, cm_addr)
        })
        .map(
            move |(verified, client_id, cm_addr), act, ctx| match verified {
                Ok(id) => {
                    act.standing.set(Some(id.clone()));
                    act.desk.signed_in_as(Some(&id.pubkey));
                    act.pubkey = Some(id.pubkey.clone());
                    act.is_power_user = id.is_power_user;
                    act.access = id.access.clone();
                    act.dev_asserted = false;
                    // codex round-2: identity changed — invalidate any in-flight
                    // (pre-auth) sync so its public-only result cannot land after
                    // the post-auth sync below.
                    act.bump_sync_generation();

                    if let Some(cid) = client_id {
                        use crate::actors::messages::AuthenticateClient;
                        cm_addr.do_send(AuthenticateClient {
                            client_id: cid,
                            pubkey: id.pubkey.clone(),
                            is_power_user: id.is_power_user,
                            read_access: super::ws_auth::read_access(&id.access, false),
                            ephemeral: is_ephemeral,
                        });
                    }

                    let mut response = serde_json::json!({
                        "type": "authenticate_success",
                        "pubkey": id.pubkey,
                        "is_power_user": id.is_power_user,
                        "timestamp": chrono::Utc::now().timestamp_millis()
                    });
                    if carrier == super::ws_auth::WsCarrier::AuthenticateToken {
                        response["ephemeral"] = serde_json::json!(is_ephemeral);
                    }
                    if let Ok(msg_str) = serde_json::to_string(&response) {
                        ctx.text(msg_str);
                    }
                    info!(
                        "WS authenticated ({:?}): pubkey={}, power_user={}, access={:?}",
                        carrier, id.pubkey, id.is_power_user, id.access
                    );
                    // #1 (codex): the visibility drop-set in `send_full_state_sync`
                    // snapshots `pubkey` at send time. A client that requested
                    // initial data BEFORE authenticating received the anon
                    // (public-only) view; now that `act.pubkey` is set, re-push a
                    // fresh filtered sync so the owner's private nodes appear
                    // without needing to reconnect.
                    act.send_full_state_sync(ctx);
                }
                Err(e) => {
                    // A refused frame leaves the socket's existing identity as it
                    // was (the upgrade already decided whether it may be open).
                    let message = match carrier {
                        super::ws_auth::WsCarrier::AuthenticateEvent => {
                            "NIP-98 WebSocket authentication failed"
                        }
                        _ => "Authentication failed: invalid token or pubkey mismatch",
                    };
                    let error_msg = serde_json::json!({ "type": "error", "message": message });
                    if let Ok(msg_str) = serde_json::to_string(&error_msg) {
                        ctx.text(msg_str);
                    }
                    warn!("WS authentication ({:?}) refused: {}", carrier, e);
                }
            },
        ),
    );
}

/// Handle "filter_update" message -- per-client node filtering with optional SQLite persistence (ADR-11).
pub(crate) fn handle_filter_update(
    act: &mut SocketFlowServer,
    msg: &serde_json::Value,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    info!("Client sent filter_update message");

    if let Some(client_id) = act.client_id {
        // Check both nested "filter" key and "data" key (client sends in data)
        let filter_data = msg.get("filter").or_else(|| msg.get("data")).unwrap_or(msg);

        let update = filter_update_from_wire(client_id, filter_data);

        info!(
            "Processing filter update: enabled={}, quality_threshold={}, filter_by_quality={}",
            update.enabled, update.quality_threshold, update.filter_by_quality
        );

        match claimed_revision(filter_data) {
            Some(revision) => apply_with_held_topology(act, update, revision, ctx),
            None => apply_filter(act, update, ctx),
        }
    } else {
        warn!("filter_update received but client_id not yet assigned - registration may still be in progress");
        let error_msg = serde_json::json!({
            "type": "error",
            "message": "Client registration in progress, please retry filter update in a moment"
        });
        if let Ok(msg_str) = serde_json::to_string(&error_msg) {
            ctx.text(msg_str);
        }
    }
}

/// Hand a filter to the coordinator, which answers the client, and store a signed-in user's.
fn apply_filter(
    act: &SocketFlowServer,
    update: crate::actors::messages::UpdateClientFilter,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    let cm_addr = act.client_manager_addr.clone();
    let pubkey = act.pubkey.clone();

    ctx.spawn(
            actix::fut::wrap_future::<_, SocketFlowServer>(async move {
                match cm_addr.send(update.clone()).await {
                    Ok(Ok(())) => (true, pubkey, update),
                    Ok(Err(e)) => {
                        error!("Failed to update client filter: {}", e);
                        (false, pubkey, update)
                    }
                    Err(e) => {
                        error!("Failed to send filter update: {}", e);
                        (false, pubkey, update)
                    }
                }
            })
            .map(|(success, pubkey_opt, update), act, ctx| {
                if success {
                    // Persist the per-user filter to SQLite (ADR-11 §D5) so it
                    // round-trips with GET /api/user/filter. The filter is already
                    // applied in-memory by the ClientCoordinatorActor above; this
                    // writes the authenticated owner's layer via the same
                    // `user_filter` key + task-local scope the REST handler uses.
                    if let Some(pubkey) = pubkey_opt {
                        let repo = act.app_state.sqlite_settings_repository.clone();
                        let user_filter = UserFilter {
                            pubkey: pubkey.clone(),
                            enabled: update.enabled,
                            quality_threshold: update.quality_threshold,
                            authority_threshold: update.authority_threshold,
                            filter_by_quality: update.filter_by_quality,
                            filter_by_authority: update.filter_by_authority,
                            filter_mode: update.filter_mode.clone(),
                            max_nodes: update.max_nodes.map(|n| n as i64),
                            server_remove: update.server_remove,
                        };
                        ctx.spawn(actix::fut::wrap_future::<_, SocketFlowServer>(async move {
                            match serde_json::to_value(&user_filter) {
                                Ok(json) => {
                                    let persisted = CURRENT_OWNER_PUBKEY
                                        .scope(Some(pubkey.clone()), async move {
                                            repo.set_setting(
                                                "user_filter",
                                                SettingValue::Json(json),
                                                Some("Per-user node visibility filter (ADR-11 §D5, WS filter_update)"),
                                            )
                                            .await
                                        })
                                        .await;
                                    match persisted {
                                        Ok(()) => info!(
                                            "Persisted WS filter update for pubkey {} to SQLite",
                                            pubkey
                                        ),
                                        Err(e) => error!(
                                            "Failed to persist WS filter for {}: {}",
                                            pubkey, e
                                        ),
                                    }
                                }
                                Err(e) => {
                                    error!("Failed to serialize WS filter for {}: {}", pubkey, e)
                                }
                            }
                        }));
                    }

                    // No reply here: the client coordinator answers with
                    // `filter_update_success` carrying the visible / total counts
                    // once its recompute is done (ADR-2192). The reply sent here
                    // before carried no counts, so the client's count was never set.
                } else {
                    let error_msg = serde_json::json!({
                        "type": "error",
                        "message": "Failed to update filter"
                    });
                    if let Ok(msg_str) = serde_json::to_string(&error_msg) {
                        ctx.text(msg_str);
                    }
                }
            }),
        );
}

fn report_unavailable() -> serde_json::Value {
    serde_json::json!({
        "type": "ontology_validation_update",
        "status": "error",
        "message": "Failed to retrieve validation report",
        "timestamp": chrono::Utc::now().timestamp_millis()
    })
}

/// The counts of a report for somebody from whom the `hidden` classes are hidden and who sees every
/// page or not, as
/// `GET /api/ontology/report` lists them.
fn validation_reply(
    ontology_id: &str,
    (hidden, sees_all): (&HiddenClasses, bool),
    report: ValidationReport,
) -> serde_json::Value {
    let told = hidden.told_report(report, sees_all);
    let count = |list: &str| told[list].as_array().map(Vec::len);
    serde_json::json!({
        "type": "ontology_validation_update",
        "ontologyId": ontology_id,
        "status": "completed",
        "violations": count("violations"),
        "inferredTriples": count("inferred_triples"),
        "constraints": told["constraint_summary"]["total_constraints"],
        "timestamp": chrono::Utc::now().timestamp_millis()
    })
}

/// Handle ontology validation requests.
pub(crate) fn handle_ontology_validation(
    act: &mut SocketFlowServer,
    msg: &serde_json::Value,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    info!("[WebSocket] Ontology validation request received");
    let ontology_id = msg
        .get("ontologyId")
        .and_then(|v| v.as_str())
        .unwrap_or("default")
        .to_string();

    if let Some(ref ontology_addr) = act.app_state.ontology_actor_addr {
        let addr = ontology_addr.clone();
        let supervisor = act.app_state.graph_service_addr.clone();
        let ontology = act.app_state.ontology_repository.clone();
        let pubkey = act.pubkey.clone();
        let whole = act.app_state.ontology_repository.clone();
        let reply = async move {
            use crate::actors::messages::GetOntologyReport;
            use crate::handlers::graph_access::report_reader;
            let (hidden, sees_all) =
                match report_reader(&supervisor, ontology.as_ref(), pubkey.as_deref()).await {
                    Ok(reader) => reader,
                    Err(e) => {
                        warn!("[WebSocket] Nothing to judge the validation report by: {e}");
                        return report_unavailable();
                    }
                };
            match addr
                .send(GetOntologyReport {
                    report_id: Some(ontology_id.clone()),
                })
                .await
            {
                Ok(Ok(Some(report))) => validation_reply(&ontology_id, (&hidden, sees_all), report),
                Ok(Ok(None)) => {
                    serde_json::json!({
                        "type": "ontology_validation_update",
                        "ontologyId": ontology_id,
                        "status": "not_found",
                        "message": "No validation report available. Run validation first.",
                        "timestamp": chrono::Utc::now().timestamp_millis()
                    })
                }
                _ => report_unavailable(),
            }
        };
        let fut = async move {
            use crate::middleware::classes_of_one_moment::unless_overtaken;
            let (reply, good) = unless_overtaken(whole.as_ref(), reply).await;
            if let Err(why) = good {
                warn!("[WebSocket] The validation report is withheld: {why}");
                let mut told = report_unavailable();
                told["message"] = "The classes changed during this read; ask again".into();
                return told;
            }
            reply
        };

        let fut = actix::fut::wrap_future::<_, SocketFlowServer>(fut);
        ctx.spawn(fut.map(|response, _act, ctx| {
            if let Ok(msg_str) = serde_json::to_string(&response) {
                ctx.text(msg_str);
            }
        }));
    } else {
        let response = serde_json::json!({
            "type": "ontology_validation_update",
            "status": "unavailable",
            "message": "Ontology system not initialized"
        });
        if let Ok(msg_str) = serde_json::to_string(&response) {
            ctx.text(msg_str);
        }
    }
}

/// Handle ontology constraint update/toggle requests.
pub(crate) fn handle_ontology_constraint_update(ctx: &mut <SocketFlowServer as Actor>::Context) {
    info!("[WebSocket] Ontology constraint update request");
    let response = serde_json::json!({
        "type": "ontology_constraint_update",
        "status": "acknowledged",
        "message": "Use REST API /api/ontology-physics/enable for constraint management",
        "timestamp": chrono::Utc::now().timestamp_millis()
    });
    if let Ok(msg_str) = serde_json::to_string(&response) {
        ctx.text(msg_str);
    }
}

/// Handle ontology reasoning requests.
pub(crate) fn handle_ontology_reasoning(
    act: &mut SocketFlowServer,
    msg: &serde_json::Value,
    ctx: &mut <SocketFlowServer as Actor>::Context,
) {
    info!("[WebSocket] Ontology reasoning request received");
    if let Some(ref ontology_addr) = act.app_state.ontology_actor_addr {
        let addr = ontology_addr.clone();
        let ontology_id = msg.get("ontologyId").and_then(|v| v.as_i64()).unwrap_or(0);
        let source = msg
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("websocket")
            .to_string();

        let fut = async move {
            use crate::actors::ontology_actor::TriggerReasoning;
            match addr
                .send(TriggerReasoning {
                    ontology_id,
                    source,
                })
                .await
            {
                Ok(Ok(job_id)) => serde_json::json!({
                    "type": "ontology_reasoning_started",
                    "jobId": job_id,
                    "timestamp": chrono::Utc::now().timestamp_millis()
                }),
                _ => serde_json::json!({
                    "type": "ontology_reasoning_error",
                    "message": "Failed to trigger reasoning",
                    "timestamp": chrono::Utc::now().timestamp_millis()
                }),
            }
        };
        let fut = actix::fut::wrap_future::<_, SocketFlowServer>(fut);
        ctx.spawn(fut.map(|response, _act, ctx| {
            if let Ok(msg_str) = serde_json::to_string(&response) {
                ctx.text(msg_str);
            }
        }));
    }
}

#[cfg(test)]
mod filter_update_wire_tests {
    use super::filter_update_from_wire;

    fn fixture_default_case() -> serde_json::Value {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/node-filter-parity.json")).unwrap();
        v["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["default"].as_bool() == Some(true))
            .unwrap()["filter"]
            .clone()
    }

    /// The fourth copy of the node-filter defaults: a frame that omits every key gets the
    /// shipped defaults (`tests/node-filter-parity.json`, its `default` case).
    #[test]
    fn an_empty_filter_update_takes_the_shipped_defaults() {
        let d = fixture_default_case();
        let u = filter_update_from_wire(7, &serde_json::json!({}));
        assert_eq!(u.client_id, 7);
        assert_eq!(serde_json::json!(u.enabled), d["enabled"]);
        assert_eq!(
            serde_json::json!(u.quality_threshold),
            d["qualityThreshold"]
        );
        assert_eq!(
            serde_json::json!(u.authority_threshold),
            d["authorityThreshold"]
        );
        assert_eq!(serde_json::json!(u.filter_by_quality), d["filterByQuality"]);
        assert_eq!(
            serde_json::json!(u.filter_by_authority),
            d["filterByAuthority"]
        );
        assert_eq!(serde_json::json!(u.filter_mode), d["filterMode"]);
        // Not stated, so the session keeps its scope; a fresh filter's is the shipped default.
        assert_eq!(u.include_linked_pages, None);
        let mut filter = crate::actors::client_coordinator_actor::ClientFilter::default();
        crate::actors::client_filter::apply_filter_update(&mut filter, &u).unwrap();
        assert_eq!(
            serde_json::json!(filter.include_linked_pages),
            d["includeLinkedPages"]
        );
        assert_eq!(serde_json::json!(u.server_remove), d["serverRemove"]);
        assert_eq!(u.max_nodes, None);
    }

    #[test]
    fn only_a_non_empty_string_is_a_claimed_revision() {
        use super::claimed_revision;
        let of = |v: serde_json::Value| claimed_revision(&v);
        assert_eq!(
            of(serde_json::json!({ "topologyRevision": "a-1-b" })),
            Some("a-1-b".to_string())
        );
        for absent in [
            serde_json::json!({}),
            serde_json::json!({ "topologyRevision": null }),
            serde_json::json!({ "topologyRevision": "" }),
            serde_json::json!({ "topologyRevision": 3 }),
        ] {
            assert_eq!(of(absent), None);
        }
    }

    #[test]
    fn sent_keys_win_over_the_defaults() {
        let u = filter_update_from_wire(
            1,
            &serde_json::json!({
                "enabled": true, "quality_threshold": 0.9, "includeLinkedPages": true,
                "server_remove": true, "filter_mode": "and", "max_nodes": 50
            }),
        );
        assert!(u.enabled && u.server_remove);
        assert_eq!(u.include_linked_pages, Some(true));
        assert_eq!(u.quality_threshold, 0.9);
        assert_eq!(u.filter_mode, "and");
        assert_eq!(u.max_nodes, Some(50));
    }
}

#[cfg(test)]
mod validation_reply_tests {
    use super::{validation_reply, HiddenClasses, ValidationReport};
    use serde_json::{json, Value};

    /// Two inferred triples, one of them naming `urn:hidden`.
    fn report() -> ValidationReport {
        let triple = |s: &str| {
            json!({ "subject": s, "predicate": "urn:p", "object": "urn:o",
                    "is_literal": false, "datatype": null, "language": null })
        };
        serde_json::from_value(json!({
            "id": "r", "timestamp": "2026-01-01T00:00:00Z", "duration_ms": 1,
            "graph_signature": "sig", "total_triples": 10, "violations": [],
            "inferred_triples": [triple("urn:seen"), triple("urn:hidden")],
            "statistics": {
                "classes_checked": 2, "properties_checked": 0, "individuals_checked": 0,
                "constraints_evaluated": 7, "inference_rules_applied": 0,
                "cache_hits": 0, "cache_misses": 0
            },
            "constraint_summary": {
                "total_constraints": 7, "semantic_constraints": 7, "structural_constraints": 0
            }
        }))
        .expect("a report")
    }

    #[test]
    fn a_reply_does_not_count_what_is_hidden() {
        let hidden = HiddenClasses::from(std::collections::HashSet::from(["urn:hidden".into()]));
        let told = validation_reply("o", (&hidden, false), report());
        assert_eq!(
            (&told["violations"], &told["inferredTriples"]),
            (&json!(0), &json!(1))
        );
        assert_eq!(told["constraints"], Value::Null);

        let told = validation_reply("o", (&HiddenClasses::none(), true), report());
        assert_eq!(
            (&told["inferredTriples"], &told["constraints"]),
            (&json!(2), &json!(7))
        );
    }
}
