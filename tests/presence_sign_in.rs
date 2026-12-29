//! What a sign-in to a room is good for (ADR-2264): one server, one room, one challenge, one use,
//! one person, now. Over real sockets, with the headers each arrangement of proxies in this
//! repository sends.

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use actix_web::{web, App, HttpServer};
use serde_json::json;
use visionclaw_server::handlers::presence_handler::{
    new_room_registry, new_seen_nonce_cache, ws_presence, PresenceHandlerState,
};
use visionclaw_server::services::node_sight::NoSight;
use visionclaw_server::services::nostr_identity_verifier::NostrIdentityVerifier;
use visionclaw_server::services::room_admission::{ConfiguredRoomAdmission, PresenceRoomSettings};

mod presence_client;
use presence_client::{
    answer, auth, enter_claiming, key, knock, pubkey, sign_in, Entry, DEMO_ROOM,
};

const OTHER_ROOM: &str = "urn:visionclaw:room:sha256-12-aaaaaaaaaaaa";
const OWN_ADDRESSES: &str = "https://kg.example,http://desk.lan:3001,http://192.0.2.10:3001,\
                             http://[2001:db8::7]:3001,http://localhost:3001";

/// Everything this process logs.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Once for the process: the server's addresses, and a record of its log.
fn log() -> &'static Log {
    static LOG: OnceLock<Log> = OnceLock::new();
    LOG.get_or_init(|| {
        std::env::set_var("VISIONCLAW_PUBLIC_ORIGINS", OWN_ADDRESSES);
        // As `env.example` and the production compose file have it: pages of other sites.
        std::env::set_var("CORS_ALLOWED_ORIGINS", "https://pages.example");
        std::env::remove_var("VISIONCLAW_INTERNAL_URL");
        let log = Log::default();
        let writer = log.clone();
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .init();
        log
    })
}

/// A server at the addresses above that lets any key in, and where its socket is.
async fn serve() -> String {
    log();
    let settings = PresenceRoomSettings::from_values(None, None, None).admitting_any_key(Some("1"));
    let state = web::Data::new(PresenceHandlerState {
        registry: new_room_registry(),
        identity_verifier: Arc::new(NostrIdentityVerifier::new()),
        seen_nonces: new_seen_nonce_cache(),
        max_members_per_room: settings.max_members_per_room,
        admission: Arc::new(ConfiguredRoomAdmission::new(settings, None)),
        node_sight: Arc::new(NoSight),
        question_sight: None,
    });
    let server = HttpServer::new(move || {
        App::new()
            .app_data(state.clone())
            .route("/ws/presence", web::get().to(ws_presence))
    })
    .workers(1)
    .bind("127.0.0.1:0")
    .unwrap();
    let url = format!("ws://{}/ws/presence", server.addrs()[0]);
    actix_web::rt::spawn(server.run());
    url
}

#[track_caller]
fn refused(entry: Entry, why: &str) {
    let Entry::Closed(code, reason) = entry else {
        panic!("let in, not refused as {why:?}")
    };
    assert_eq!(code, 4401, "{reason}");
    assert!(reason.contains(why), "{reason:?}, not {why:?}");
}

#[actix_web::test]
async fn a_signature_for_one_room_opens_no_other() {
    let url = serve().await;
    let (socket, challenge) = knock(&url, &[]).await;
    let event = sign_in(&url, OTHER_ROOM, &challenge).event(&key());
    refused(
        answer(socket, auth(&event, DEMO_ROOM)).await,
        "another room",
    );
}

#[actix_web::test]
async fn an_answer_is_good_for_its_own_challenge_and_once() {
    let url = serve().await;
    let k = key();
    // Another connection's challenge, not yet answered.
    let (_other, theirs) = knock(&url, &[]).await;
    let (socket, _) = knock(&url, &[]).await;
    let event = sign_in(&url, DEMO_ROOM, &theirs).event(&k);
    let entry = answer(socket, auth(&event, DEMO_ROOM)).await;
    refused(entry, "another challenge");
    // An answer that has been taken, sent again. It answers no new connection's challenge, which
    // is looked at before its use.
    let (socket, challenge) = knock(&url, &[]).await;
    let event = sign_in(&url, DEMO_ROOM, &challenge).event(&k);
    let entry = answer(socket, auth(&event, DEMO_ROOM)).await;
    assert_eq!(entry.close_code(), None, "{entry:?}");
    let (socket, _) = knock(&url, &[]).await;
    refused(
        answer(socket, auth(&event, DEMO_ROOM)).await,
        "another challenge",
    );
}

#[actix_web::test]
async fn an_answer_is_good_for_a_short_time() {
    let url = serve().await;
    for age in [120, -120] {
        let (socket, challenge) = knock(&url, &[]).await;
        let mut old = sign_in(&url, DEMO_ROOM, &challenge);
        old.age = age;
        let entry = answer(socket, auth(&old.event(&key()), DEMO_ROOM)).await;
        refused(entry, "clocks");
    }
    // Signed in time and sent after the ten seconds a challenge is good for.
    let (socket, challenge) = knock(&url, &[]).await;
    let event = sign_in(&url, DEMO_ROOM, &challenge).event(&key());
    tokio::time::sleep(Duration::from_millis(10_500)).await;
    refused(answer(socket, auth(&event, DEMO_ROOM)).await, "timeout");
}

#[actix_web::test]
async fn nobody_enters_with_another_persons_key() {
    let url = serve().await;
    let entry = enter_claiming(&url, DEMO_ROOM, &key(), &pubkey(&key())).await;
    refused(entry, "does not verify");
}

/// A headset from before ADR-2264 still reads the challenge, and is told why its answer is not
/// taken. There is no setting that takes it.
#[actix_web::test]
async fn an_old_headset_is_told_that_it_is_too_old() {
    use secp256k1::{Message, SECP256K1};
    use sha2::{Digest, Sha256};
    let url = serve().await;
    let k = key();
    let (socket, challenge) = knock(&url, &[]).await;
    let (nonce, ts) = (&challenge["nonce"], challenge["ts"].as_u64().unwrap());
    let digest = Sha256::new()
        .chain_update(hex::decode(nonce.as_str().unwrap()).unwrap())
        .chain_update(ts.to_le_bytes())
        .finalize();
    let signature = SECP256K1.sign_schnorr(&Message::from_digest(digest.into()), &k);
    let old = json!({
        "type": "auth",
        "did": format!("did:nostr:{}", pubkey(&k)),
        "signature": signature.to_string(),
        "room_id": DEMO_ROOM,
        "metadata": { "display_name": "old", "model_uri": null },
    });
    refused(answer(socket, old).await, "update the headset app");
}

/// Dial `dialled` through something that passes `headers` on, and sign what was dialled.
async fn through(server: &str, dialled: &str, headers: &[(&'static str, &str)]) -> Entry {
    let (socket, challenge) = knock(server, headers).await;
    let event = sign_in(&format!("{dialled}/ws/presence"), DEMO_ROOM, &challenge).event(&key());
    answer(socket, auth(&event, DEMO_ROOM)).await
}

#[actix_web::test]
async fn every_way_to_reach_the_server_by_its_own_address_works() {
    let url = serve().await;
    let port = url.rsplit(':').next().unwrap().split('/').next().unwrap();
    let (by_name, by_v6) = (format!("localhost:{port}"), format!("[::1]:{port}"));
    // `headers` as nginx.production.conf and nginx.dev.conf write them, or the dialled Host.
    for (what, dialled, headers) in [
        (
            "LAN, no proxy",
            "ws://192.0.2.10:3001",
            vec![("Host", "192.0.2.10:3001")],
        ),
        (
            "https at the tunnel, http behind it",
            "wss://kg.example",
            vec![
                ("Host", "kg.example"),
                ("X-Forwarded-Host", "kg.example"),
                ("X-Forwarded-Proto", "https"),
                ("X-Forwarded-For", "203.0.113.9, 172.18.0.4"),
            ],
        ),
        (
            "LAN name and port at nginx, which drops the port from Host",
            "ws://desk.lan:3001",
            vec![
                ("Host", "desk.lan"),
                ("X-Forwarded-Host", "desk.lan:3001"),
                ("X-Forwarded-Proto", "https"),
                ("X-Forwarded-For", "192.0.2.44"),
            ],
        ),
        (
            "the usual port written out",
            "wss://kg.example:443",
            vec![("Host", "kg.example:443")],
        ),
        (
            "capitals",
            "ws://Desk.LAN:3001",
            vec![("Host", "Desk.LAN:3001")],
        ),
        (
            "IPv6, spelled differently",
            "ws://[2001:DB8:0::7]:3001",
            vec![("Host", "[2001:DB8:0::7]:3001")],
        ),
        (
            "this machine by name",
            &format!("ws://{by_name}"),
            vec![("Host", &by_name)],
        ),
        (
            "this machine by IPv6",
            &format!("ws://{by_v6}"),
            vec![("Host", &by_v6)],
        ),
        (
            "this machine, through its own nginx",
            "ws://localhost:3001",
            vec![
                ("Host", "localhost"),
                ("X-Forwarded-Host", "localhost:3001"),
                ("X-Forwarded-For", "127.0.0.1"),
            ],
        ),
    ] {
        let entry = through(&url, dialled, &headers).await;
        assert_eq!(entry.close_code(), None, "{what}: {entry:?}");
    }
}

#[actix_web::test]
async fn no_header_makes_another_address_the_servers_own() {
    let url = serve().await;
    let port = url.rsplit(':').next().unwrap().split('/').next().unwrap();
    let here = format!("localhost:{port}");
    let here_dialled = format!("ws://{here}");
    const ADDRESS: &str = "another address";
    const LOCALHOST: &str = "localhost names every machine";
    for (what, dialled, headers, why) in [
        (
            "forged Host",
            "ws://evil.example",
            vec![("Host", "evil.example")],
            ADDRESS,
        ),
        (
            "forged forwarded host",
            "wss://evil.example",
            vec![
                ("X-Forwarded-Host", "evil.example"),
                ("X-Forwarded-Proto", "https"),
                ("Forwarded", "host=evil.example;proto=https"),
                ("X-Original-Host", "evil.example"),
            ],
            ADDRESS,
        ),
        (
            "a name that begins like ours",
            "wss://kg.example.evil.example",
            vec![("Host", "kg.example.evil.example")],
            ADDRESS,
        ),
        (
            "a page that may call us, served from somewhere else",
            "wss://pages.example",
            vec![("Host", "pages.example")],
            ADDRESS,
        ),
        (
            "the name every container has",
            "ws://visionclaw_container:4000",
            vec![("Host", "visionclaw_container:4000")],
            ADDRESS,
        ),
        (
            "our name as a user name",
            "wss://kg.example@evil.example",
            vec![("Host", "kg.example")],
            ADDRESS,
        ),
        (
            "one of ours, dialled at another",
            "ws://desk.lan:3001",
            vec![("Host", "kg.example")],
            ADDRESS,
        ),
        (
            "without the port",
            "ws://desk.lan",
            vec![("Host", "desk.lan")],
            ADDRESS,
        ),
        (
            "another port",
            "ws://desk.lan:9",
            vec![("Host", "desk.lan:9")],
            ADDRESS,
        ),
        (
            "http where https is listed",
            "ws://kg.example",
            vec![("Host", "kg.example")],
            ADDRESS,
        ),
        (
            "a dot at the end",
            "wss://kg.example.",
            vec![("Host", "kg.example.")],
            ADDRESS,
        ),
        (
            "another port of this machine",
            "ws://localhost:9",
            vec![("Host", "localhost:9")],
            "does not list this localhost port",
        ),
        (
            "localhost, from another machine at nginx",
            "ws://localhost:3001",
            vec![
                ("X-Forwarded-Host", "localhost:3001"),
                ("X-Forwarded-For", "192.0.2.66"),
            ],
            LOCALHOST,
        ),
        (
            "the same, claiming to have begun here",
            "ws://localhost:3001",
            vec![
                ("X-Forwarded-Host", "localhost:3001"),
                ("X-Forwarded-For", "127.0.0.1, 192.0.2.66"),
            ],
            LOCALHOST,
        ),
        (
            "our own port, from another machine",
            &here_dialled,
            vec![("Host", &here), ("X-Real-IP", "192.0.2.66")],
            LOCALHOST,
        ),
    ] {
        let Entry::Closed(code, reason) = through(&url, dialled, &headers).await else {
            panic!("{what}: let in")
        };
        assert_eq!(code, 4401, "{what}: {reason}");
        assert!(reason.contains(why), "{what}: {reason}");
    }
}

/// Both nginx files pass on the host as it was dialled, port included, to this route.
#[test]
fn nginx_tells_the_room_which_address_was_dialled() {
    for (conf, location) in [
        (include_str!("../nginx.production.conf"), "|ws/presence)$ {"),
        (include_str!("../nginx.dev.conf"), "location /ws/presence {"),
    ] {
        let from = conf.find(location).expect(location);
        let block = &conf[from..from + conf[from..].find("\n        }").unwrap()];
        assert!(block.contains("proxy_set_header X-Forwarded-Host $http_host;"));
        assert!(block.contains("proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;"));
    }
}

/// No route of either file drops the port: a request is signed for the address with it.
#[test]
fn nginx_never_drops_the_dialled_port() {
    for conf in [
        include_str!("../nginx.production.conf"),
        include_str!("../nginx.dev.conf"),
    ] {
        let mut passed = 0;
        // Each `location`, up to the brace that closes it; nothing in a comment.
        for block in conf.split("\n        location ").skip(1) {
            let block = block.split("\n        }").next().unwrap_or_default();
            let mut lines = block
                .lines()
                .map(|l| l.split('#').next().unwrap_or("").trim());
            let route = lines.next().unwrap_or_default();
            let lines: Vec<&str> = lines.collect();
            if !lines
                .iter()
                .any(|l| l.starts_with("proxy_pass http://rust_backend"))
            {
                continue;
            }
            // Asked by machines, with no signature.
            if ["/healthz", "/readyz", "/.well-known/"]
                .iter()
                .any(|r| route.contains(r))
            {
                continue;
            }
            let hosts: Vec<&&str> = lines
                .iter()
                .filter(|l| l.starts_with("proxy_set_header X-Forwarded-Host "))
                .collect();
            assert_eq!(
                hosts,
                [&"proxy_set_header X-Forwarded-Host $http_host;"],
                "{route}"
            );
            passed += 1;
        }
        // /api/, the three pod routes and the sockets.
        assert!(passed >= 5, "{passed} routes were read");
    }
}

/// Neither a key nor a signed event, which is as good as one for a minute, is logged.
#[actix_web::test]
async fn the_log_holds_no_key_and_no_signature() {
    let url = serve().await;
    let k = key();
    let (socket, challenge) = knock(&url, &[]).await;
    let event = sign_in(&url, DEMO_ROOM, &challenge).event(&k);
    let entry = answer(socket, auth(&event, DEMO_ROOM)).await;
    assert_eq!(entry.close_code(), None, "{entry:?}");
    let elsewhere = through(&url, "ws://evil.example", &[("Host", "evil.example")]).await;
    refused(elsewhere, "another address");
    let (socket, challenge) = knock(&url, &[]).await;
    let other = sign_in(&url, OTHER_ROOM, &challenge).event(&k);
    refused(
        answer(socket, auth(&other, DEMO_ROOM)).await,
        "another room",
    );
    let text = String::from_utf8_lossy(&log().0.lock().unwrap()).into_owned();
    assert!(
        text.contains("refused a room sign-in"),
        "the log is recorded"
    );
    assert!(!text.contains(&hex::encode(k.secret_bytes())));
    // Below debug, the socket library writes out what it receives.
    let ours: String = text.lines().filter(|l| !l.contains(" TRACE ")).collect();
    for signed in [&event, &other] {
        assert!(!ours.contains(signed.as_str()));
    }
}
