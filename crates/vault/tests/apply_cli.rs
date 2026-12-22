//! `vault apply` through the built binary, end to end: argument parsing, the
//! environment it reads, exit codes and output, against a fake forum (the
//! decisions API and the receipt endpoint over real HTTP, NIP-98 checked with
//! the forum kit's own verifier) and a fake relay over a real websocket.
//!
//! The library tests in `visionclaw_server::services::vault_apply` drive the
//! same implementation through its parts; these run the command an operator
//! runs, in a process of its own, so its build profile and environment are the
//! operator's (independent review 19, B1 and Q9).
//!
//! The fake receipt endpoint copies the forum's (`nostr-bbs-auth-worker`
//! `governance_api.rs`, `handle_receipt_application` and
//! `plan_application_advance`, at `fix/estate-audit-2026-12-20` `d4702f65`):
//! authority first (an admin, or a registered agent that raised the case),
//! then the ladder (`nostr_bbs_core::governance::can_advance_stage`), then the
//! compare-and-swap, with the forum's status codes and messages.
#![cfg(feature = "apply")]

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use nostr_bbs_core::event::{NostrEvent, UnsignedEvent};
use nostr_bbs_core::governance::{can_advance_stage, ReceiptStage};
use serde_json::{json, Value};

/// The key `vault propose` signs with (and `vault apply` posts receipts with).
const PROPOSER: &str = "0101010101010101010101010101010101010101010101010101010101010101";
/// A roster human.
const HUMAN: &str = "7f3b6c1a2d4e5f60718293a4b5c6d7e8f90112233445566778899aabbccddeef";
/// A roster key labelled custodial (an agent's).
const CUSTODIAN: &str = "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f809";

const VOCABULARY: &str = r#"version: 3
namespace: "urn:ngm:class:"
types:
  Class: { owl: "owl:Class", required: [resource, status] }
relations:
  is-a: { owl: "rdfs:subClassOf" }
scalars:
  quality: { type: number, min: 0, max: 1 }
"#;

const PAGE: &str = "Golden";
const BEFORE: &str = "---\ntype: Class\npublic: true\nresource: urn:ngm:class:golden\nstatus: draft\nquality: 0.35\n---\nbody\n";
const AFTER: &str = "---\ntype: Class\npublic: true\nresource: urn:ngm:class:golden\nstatus: draft\nquality: 0.55\n---\nbody\n";

fn pk(secret: &str) -> String {
    vault::nostr::public_key_hex(&vault::nostr::signing_key_from_hex(secret).unwrap())
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

fn sign(secret: &str, kind: u64, tags: Vec<Vec<String>>, content: String, created_at: u64) -> NostrEvent {
    let key = vault::nostr::signing_key_from_hex(secret).unwrap();
    vault::nostr::sign(UnsignedEvent { pubkey: pk(secret), created_at, kind, tags, content }, &key).unwrap()
}

fn tag(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_string()).collect()
}

fn d_tag(e: &NostrEvent) -> Option<&str> {
    e.tags.iter().find(|t| t.len() >= 2 && t[0] == "d").map(|t| t[1].as_str())
}

// ---------------------------------------------------------------------------
// The fake relay: NIP-01 `REQ`/`EVENT`/`CLOSE` over a real websocket.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Relay {
    events: Vec<NostrEvent>,
}

fn filter_matches(f: &Value, e: &NostrEvent) -> bool {
    let any = |key: &str, value: &str| {
        f.get(key)
            .and_then(Value::as_array)
            .is_none_or(|vs| vs.iter().any(|v| v.as_str().is_some_and(|v| v.eq_ignore_ascii_case(value))))
    };
    let kind_ok = f
        .get("kinds")
        .and_then(Value::as_array)
        .is_none_or(|ks| ks.iter().any(|k| k.as_u64() == Some(e.kind)));
    let d_ok = f.get("#d").and_then(Value::as_array).is_none_or(|ds| {
        d_tag(e).is_some_and(|d| ds.iter().any(|v| v.as_str() == Some(d)))
    });
    kind_ok && d_ok && any("authors", &e.pubkey) && any("ids", &e.id)
}

fn serve_relay(state: Arc<Mutex<Relay>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let state = state.clone();
            std::thread::spawn(move || relay_connection(stream, &state));
        }
    });
    url
}

fn relay_connection(stream: TcpStream, state: &Mutex<Relay>) {
    use tungstenite::Message;
    let Ok(mut ws) = tungstenite::accept(stream) else { return };
    loop {
        let text = match ws.read() {
            Ok(Message::Text(t)) => t,
            Ok(Message::Ping(p)) => {
                let _ = ws.send(Message::Pong(p));
                continue;
            }
            Ok(Message::Close(_)) | Err(_) => return,
            Ok(_) => continue,
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        match v[0].as_str() {
            Some("REQ") => {
                let sub = v[1].clone();
                let filters: Vec<Value> = v.as_array().map(|a| a[2..].to_vec()).unwrap_or_default();
                let events = state.lock().unwrap().events.clone();
                for e in events.iter().filter(|e| filters.iter().any(|f| filter_matches(f, e))) {
                    let _ = ws.send(Message::Text(json!(["EVENT", sub, e]).to_string()));
                }
                let _ = ws.send(Message::Text(json!(["EOSE", sub]).to_string()));
            }
            Some("EVENT") => {
                let Ok(e) = serde_json::from_value::<NostrEvent>(v[1].clone()) else { continue };
                let id = e.id.clone();
                state.lock().unwrap().events.push(e);
                let _ = ws.send(Message::Text(json!(["OK", id, true, ""]).to_string()));
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// The fake forum: its decisions API and receipt endpoint.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Forum {
    /// `broker_decisions`, as the API serves them.
    rows: Vec<Value>,
    /// `broker_cases.created_by`.
    cases: HashMap<String, String>,
    /// Active `agent_registry` rows.
    agents: HashSet<String>,
    admins: HashSet<String>,
    /// `governance_receipts`: event id → (stage, case).
    receipts: HashMap<String, (String, String)>,
    /// Every stage the endpoint accepted: (decision, stage, caller).
    accepted: Vec<(String, String, String)>,
    /// The next receipt write loses its compare-and-swap (another writer
    /// moved the row between the read and the write).
    lose_next_swap: bool,
    /// Every request answers 503.
    down: bool,
}

impl Forum {
    /// A 31402 the relay took: its author raised the case.
    fn raise(&mut self, request: &NostrEvent) {
        let case = d_tag(request).unwrap().to_string();
        self.cases.entry(case).or_insert_with(|| request.pubkey.clone());
    }

    /// A 31403 the relay projected: a decision row and its receipt at
    /// `projection-committed`; a supersession marks the row it names.
    fn project(&mut self, e: &NostrEvent) {
        let action = serde_json::from_str::<Value>(&e.content).unwrap()["action"].as_str().unwrap().to_string();
        let id = format!("dec-{}", &e.id[..16]);
        let prior = e
            .tags
            .iter()
            .find(|t| t.len() >= 4 && t[0] == "e" && t[3] == "supersedes")
            .map(|t| format!("dec-{}", &t[1][..16]));
        if let Some(prior) = &prior {
            for r in &mut self.rows {
                if r["decision_id"].as_str() == Some(prior.as_str()) {
                    r["superseded_by"] = json!(id);
                }
            }
        }
        let case = d_tag(e).unwrap().to_string();
        self.receipts.insert(e.id.clone(), ("projection-committed".into(), case.clone()));
        self.rows.push(json!({
            "decision_id": id, "case_id": case, "outcome": action, "outcome_detail": null,
            "broker_pubkey": e.pubkey, "reasoning": "", "prior_decision_id": prior, "superseded_by": null,
            "decided_at": e.created_at as f64, "signed_event": e,
        }));
    }

    fn decisions(&self, url: &reqwest_free::Url) -> (u16, String) {
        let case = url.query("case_id").unwrap_or_default();
        let limit: usize = url.query("limit").and_then(|l| l.parse().ok()).unwrap_or(100).clamp(1, 200);
        let offset: usize = url.query("offset").and_then(|o| o.parse().ok()).unwrap_or(0);
        let mut rows: Vec<&Value> = self.rows.iter().filter(|r| r["case_id"].as_str() == Some(case.as_str())).collect();
        rows.sort_by(|a, b| b["decided_at"].as_f64().partial_cmp(&a["decided_at"].as_f64()).unwrap());
        let page: Vec<&Value> = rows.into_iter().skip(offset).take(limit).collect();
        (200, json!({ "decisions": page, "limit": limit, "offset": offset }).to_string())
    }

    /// `POST /api/governance/receipts/{id}/application`, in the forum's order.
    fn receipt(&mut self, event_id: &str, caller: &str, body: &[u8]) -> (u16, String) {
        let err = |s: u16, m: &str| (s, json!({ "error": m }).to_string());
        let Ok(v) = serde_json::from_slice::<Value>(body) else { return err(400, "bad body: not JSON") };
        let unknown = "stage must be one of consumer-received, applied, not-applied, applied-manually";
        let Some(requested) = v["stage"].as_str().and_then(ReceiptStage::parse) else { return err(400, unknown) };
        let Some((current, case)) = self.receipts.get(event_id).cloned() else { return err(404, "receipt not found") };
        let current = ReceiptStage::parse(&current).unwrap();
        if !requested.is_application_stage() {
            return err(400, unknown);
        }
        let admin = self.admins.contains(caller);
        if !admin {
            if !self.agents.contains(caller) {
                return err(403, "only a registered agent or an admin may report an application stage");
            }
            if self.cases.get(&case).map(String::as_str) != Some(caller) {
                return err(403, "only the agent that raised this case, or an admin, may report its application stage");
            }
        }
        if let Err(e) = can_advance_stage(current, requested) {
            return err(409, &format!("receipt stage would not advance: {e}"));
        }
        if std::mem::take(&mut self.lose_next_swap) {
            return err(409, "receipt stage changed concurrently; re-read and retry");
        }
        self.receipts.insert(event_id.to_string(), (requested.as_str().to_string(), case.clone()));
        self.accepted.push((event_id.to_string(), requested.as_str().to_string(), caller.to_string()));
        (
            200,
            json!({
                "ok": true, "event_id": event_id, "case_id": case, "stage": requested.as_str(),
                "previous_stage": current.as_str(), "applied_at": now(), "applied_by": caller,
            })
            .to_string(),
        )
    }

    fn applied_count(&self, decision: &str) -> usize {
        self.accepted.iter().filter(|(d, s, _)| d == decision && s == "applied").count()
    }
}

/// Just enough URL handling for the fake (no HTTP client crate here).
mod reqwest_free {
    pub struct Url {
        pub path: String,
        pub query: Vec<(String, String)>,
    }
    impl Url {
        pub fn parse(target: &str) -> Self {
            let (path, q) = target.split_once('?').unwrap_or((target, ""));
            let query = q
                .split('&')
                .filter(|p| !p.is_empty())
                .map(|p| {
                    let (k, v) = p.split_once('=').unwrap_or((p, ""));
                    (k.to_string(), v.replace("%3A", ":").replace("%2F", "/"))
                })
                .collect();
            Self { path: path.to_string(), query }
        }
        pub fn query(&self, key: &str) -> Option<String> {
            self.query.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
        }
    }
}

fn serve_forum(state: Arc<Mutex<Forum>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let o = origin.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let state = state.clone();
            let origin = o.clone();
            std::thread::spawn(move || forum_connection(stream, &state, &origin));
        }
    });
    origin
}

fn forum_connection(mut stream: TcpStream, state: &Mutex<Forum>, origin: &str) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let header = |name: &str| {
        head.split("\r\n")
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim().to_string())
    };
    let length: usize = header("content-length").and_then(|l| l.parse().ok()).unwrap_or(0);
    while buf.len() < head_end + length {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let body = buf[head_end..head_end + length].to_vec();
    let line = head.split("\r\n").next().unwrap_or_default().to_string();
    let method = line.split(' ').next().unwrap_or("GET").to_string();
    let target = line.split(' ').nth(1).unwrap_or("/").to_string();
    let url = reqwest_free::Url::parse(&target);
    let payload = (method == "POST").then_some(body.as_slice());
    let caller = header("authorization")
        .and_then(|a| nostr_bbs_core::nip98::verify_token(&a, &format!("{origin}{target}"), &method, payload).ok())
        .map(|t| t.pubkey.to_ascii_lowercase());
    let receipt_of = url
        .path
        .strip_prefix("/api/governance/receipts/")
        .and_then(|r| r.strip_suffix("/application"))
        .map(str::to_string);
    let (status, reply) = {
        let mut forum = state.lock().unwrap();
        if forum.down {
            (503, r#"{"error":"unavailable"}"#.to_string())
        } else {
            match (method.as_str(), url.path.as_str(), receipt_of, caller) {
                (_, _, _, None) => (401, r#"{"error":"Invalid NIP-98 token"}"#.to_string()),
                ("GET", "/api/governance/decisions", _, Some(_)) => forum.decisions(&url),
                ("POST", _, Some(id), Some(caller)) => forum.receipt(&id, &caller, &body),
                _ => (404, "{}".to_string()),
            }
        }
    };
    let response = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

// ---------------------------------------------------------------------------
// A corpus checkout, the binary, and the steps of a case.
// ---------------------------------------------------------------------------

struct World {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    data: PathBuf,
    relay_url: String,
    forum_url: String,
    relay: Arc<Mutex<Relay>>,
    forum: Arc<Mutex<Forum>>,
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("ontology")).unwrap();
        std::fs::create_dir_all(repo.join("knowledge")).unwrap();
        std::fs::create_dir_all(repo.join("working")).unwrap();
        std::fs::write(repo.join("ontology/vocabulary.yaml"), VOCABULARY).unwrap();
        std::fs::write(
            repo.join("ontology/attribution.yaml"),
            format!("principals:\n  - did: did:nostr:{}\n    label: owner\n    kind: human\n", pk(HUMAN)),
        )
        .unwrap();
        std::fs::write(repo.join(format!("knowledge/{PAGE}.md")), BEFORE).unwrap();
        let relay = Arc::new(Mutex::new(Relay::default()));
        let forum = Arc::new(Mutex::new(Forum::default()));
        forum.lock().unwrap().agents.insert(pk(PROPOSER));
        let relay_url = serve_relay(relay.clone());
        let forum_url = serve_forum(forum.clone());
        let data = dir.path().join("applier");
        Self { repo, data, relay_url, forum_url, relay, forum, _dir: dir }
    }

    fn page_path(&self) -> PathBuf {
        self.repo.join(format!("knowledge/{PAGE}.md"))
    }

    fn page(&self) -> String {
        std::fs::read_to_string(self.page_path()).unwrap()
    }

    /// The binary, with the operator's environment reduced to what this test
    /// sets: no profile declared, no custodial switch, the roster given.
    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vault"));
        for var in [
            "VISIONCLAW_SECURITY_PROFILE",
            "APP_ENV",
            "NODE_ENV",
            "VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF",
            "VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION",
            "FORUM_API_URL",
            "VAULT_APPLY_DATA_DIR",
            "VAULT_RELAY_URL",
            "VAULT_NOSTR_SECRET",
            "RUST_LOG",
            "http_proxy",
            "https_proxy",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "all_proxy",
            "ALL_PROXY",
        ] {
            cmd.env_remove(var);
        }
        cmd.env("NO_PROXY", "127.0.0.1,localhost").env("no_proxy", "127.0.0.1,localhost");
        cmd.env("VISIONCLAW_DECISION_APPROVERS", format!("{},{}:custodial", pk(HUMAN), pk(CUSTODIAN)));
        cmd.arg("--repo").arg(&self.repo);
        cmd
    }

    fn run(mut cmd: Command) -> Run {
        let out = cmd.output().expect("the vault binary runs");
        Run {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    /// `vault propose` through the binary, publishing to the fake relay; the
    /// forum raises the case under its author. Returns the case id and the
    /// signed request.
    fn propose(&self, after: &str) -> (String, NostrEvent) {
        let staged = self.repo.parent().unwrap().join("staged.md");
        std::fs::write(&staged, after).unwrap();
        let mut cmd = self.command();
        cmd.arg("--json")
            .arg("propose")
            .args(["--relay", &self.relay_url, "--level", "content", "--hypothesis", "quality is understated"])
            .arg("--diff")
            .arg(&staged)
            .arg(PAGE)
            .env("VAULT_NOSTR_SECRET", PROPOSER);
        let run = Self::run(cmd);
        assert_eq!(run.code, 0, "vault propose failed: {}{}", run.stdout, run.stderr);
        let out: Value = serde_json::from_str(&run.stdout).unwrap();
        let case_id = out["case_id"].as_str().unwrap().to_string();
        let event_id = out["event_id"].as_str().unwrap().to_string();
        let request = self.relay.lock().unwrap().events.iter().find(|e| e.id == event_id).cloned().unwrap();
        self.forum.lock().unwrap().raise(&request);
        (case_id, request)
    }

    /// A first-order decision by `secret` on `request`, projected by the
    /// forum and stored by the relay.
    fn decide(&self, secret: &str, request: &NostrEvent, action: &str) -> NostrEvent {
        let d = sign(
            secret,
            31403,
            vec![tag(&["d", d_tag(request).unwrap()]), tag(&["e", &request.id])],
            json!({ "action": action, "reasoning": "Checked against the cited source." }).to_string(),
            request.created_at.max(now()),
        );
        self.publish(&d);
        d
    }

    fn publish(&self, e: &NostrEvent) {
        self.forum.lock().unwrap().project(e);
        self.relay.lock().unwrap().events.push(e.clone());
    }

    /// `vault [--json] apply <case>` with the applier's settings and `extra`
    /// arguments.
    fn apply(&self, case_id: &str, json: bool, extra: &[&str]) -> Run {
        let mut cmd = self.command();
        if json {
            cmd.arg("--json");
        }
        cmd.arg("apply")
            .arg(case_id)
            .arg("--data-dir")
            .arg(&self.data)
            .args(["--forum-api", &self.forum_url, "--relay", &self.relay_url])
            .args(extra)
            .env("VAULT_NOSTR_SECRET", PROPOSER);
        Self::run(cmd)
    }
}

/// Item 1a (independent review 19, B1): in the build an operator runs (a
/// debug build, no profile declared), a custodial key's approval is refused
/// unless the command line names the exception; nothing is written or posted.
#[test]
fn a_custodial_approval_is_refused_by_the_command_line_without_the_flag() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    w.decide(CUSTODIAN, &request, "approve");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 2, "applied without a human: {}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("REFUSED"), "{}", run.stdout);
    assert_eq!(w.page(), BEFORE);
    assert!(w.forum.lock().unwrap().accepted.is_empty());
}

/// Item 1a: `--allow-no-human-signer` names the exception on a development
/// vault: the change is written, labelled, and the warning is printed; the same
/// flag is refused when a production profile is declared.
#[test]
fn the_no_human_signer_flag_is_loud_and_refused_in_production() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    w.decide(CUSTODIAN, &request, "approve");
    let mut cmd = w.command();
    cmd.env("VISIONCLAW_SECURITY_PROFILE", "public")
        .arg("apply")
        .arg(&case_id)
        .arg("--data-dir")
        .arg(&w.data)
        .args(["--forum-api", &w.forum_url, "--relay", &w.relay_url, "--allow-no-human-signer"])
        .env("VAULT_NOSTR_SECRET", PROPOSER);
    let run = World::run(cmd);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("NO_HUMAN_SIGNER_REFUSED"), "{}", run.stdout);
    assert_eq!(w.page(), BEFORE);
    let run = w.apply(&case_id, false, &["--allow-no-human-signer"]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stderr.contains("NO HUMAN SIGNER"), "{}", run.stderr);
    assert!(w.page().contains("signer: no human signer"), "{}", w.page());
}

/// Item 4a (B4): a page that already carries a hand-written stamp naming the
/// decision is not taken as applied, and nothing is posted to the forum.
#[test]
fn a_hand_written_stamp_naming_the_decision_is_not_receipted() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    let decision = w.decide(HUMAN, &request, "approve");
    let forged = format!(
        "---\ntype: Class\npublic: true\nresource: urn:ngm:class:golden\nstatus: stable\nquality: 0.99\nverified:\n- by: did:nostr:{}\n  at: 2026-12-21T09:30:00Z\n  decision: {}\n  case: {case_id}\n---\nunrelated\n",
        pk(HUMAN),
        decision.id
    );
    std::fs::write(w.page_path(), &forged).unwrap();
    let run = w.apply(&case_id, false, &[]);
    assert_ne!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert_eq!(w.page(), forged);
    assert!(w.forum.lock().unwrap().accepted.is_empty(), "the forum was told it was applied");
}

/// `vault verify` through the binary: after a real apply, the page is
/// UNVERIFIABLE OFFLINE with no events, VERIFIED against the forum and
/// against a directory of the signed events, and INVALID (exit 1) once the
/// page is edited by hand.
#[test]
fn vault_verify_gives_each_verdict() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    let decision = w.decide(HUMAN, &request, "approve");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    let verify = |extra: &[&str]| {
        let mut cmd = w.command();
        cmd.arg("verify").args(extra);
        World::run(cmd)
    };
    let offline = verify(&[]);
    assert_eq!(offline.code, 0, "{}{}", offline.stdout, offline.stderr);
    assert!(offline.stdout.contains(&format!("UNVERIFIABLE OFFLINE {PAGE}")), "{}", offline.stdout);
    let online = verify(&["--forum-api", &w.forum_url, "--relay", &w.relay_url]);
    assert_eq!(online.code, 0, "{}{}", online.stdout, online.stderr);
    assert!(online.stdout.contains(&format!("VERIFIED {PAGE}")), "{}", online.stdout);
    let events = w.repo.parent().unwrap().join("events");
    std::fs::create_dir_all(&events).unwrap();
    std::fs::write(events.join("case.json"), json!([request, decision]).to_string()).unwrap();
    let from_dir = verify(&["--events", events.to_str().unwrap()]);
    assert_eq!(from_dir.code, 0, "{}{}", from_dir.stdout, from_dir.stderr);
    assert!(from_dir.stdout.contains(&format!("VERIFIED {PAGE}")), "{}", from_dir.stdout);
    std::fs::write(w.page_path(), w.page().replace("body", "body, edited by hand")).unwrap();
    let edited = verify(&[]);
    assert_eq!(edited.code, 1, "{}{}", edited.stdout, edited.stderr);
    assert!(edited.stdout.contains(&format!("INVALID {PAGE}")), "{}", edited.stdout);
}

/// Item 6b (B7): when the forum already holds a different terminal stage
/// (an admin recorded `not-applied`), its 409 is not read as "the forum
/// holds the applied receipt".
#[test]
fn a_receipt_the_forum_holds_at_another_stage_is_not_claimed() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    let decision = w.decide(HUMAN, &request, "approve");
    w.forum.lock().unwrap().receipts.insert(decision.id.clone(), ("not-applied".into(), case_id.clone()));
    let run = w.apply(&case_id, false, &[]);
    assert_ne!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert!(!run.stdout.contains("the forum holds the applied receipt"), "{}", run.stdout);
    assert!(run.stdout.contains("receipt state unknown"), "{}", run.stdout);
    assert_eq!(w.forum.lock().unwrap().applied_count(&decision.id), 0);
}

/// Item 6c (B8): the library's warnings reach stderr, and the command's own
/// output carries "confirmed by API only" when the relay was not consulted.
#[test]
fn the_libraries_warnings_and_the_api_only_note_are_shown() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    // A first run opens the case from the relay (no decision yet).
    let first = w.apply(&case_id, false, &[]);
    assert_eq!(first.code, 2, "{}{}", first.stdout, first.stderr);
    w.decide(HUMAN, &request, "approve");
    // Then the relay is gone: the case is confirmed by the API alone.
    let mut cmd = w.command();
    cmd.arg("apply")
        .arg(&case_id)
        .arg("--data-dir")
        .arg(&w.data)
        .args(["--forum-api", &w.forum_url, "--relay", "ws://127.0.0.1:9"])
        .env("VAULT_NOSTR_SECRET", PROPOSER);
    let run = World::run(cmd);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("confirmed by API only"), "stdout: {}", run.stdout);
    assert!(run.stderr.contains("confirmed by the API only"), "stderr: {}", run.stderr);
}

/// Item 7: the command line end to end. Propose, decide with a human key,
/// apply with `--json`: exit 0, the outcome named, the page holding the
/// change and a stamp citing both events, exactly one `applied` posted by the
/// key that raised the case; again: exit 0, nothing written or posted.
#[test]
fn propose_decide_apply_end_to_end_through_the_binary() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    assert!(case_id.starts_with("vault-"), "{case_id}");
    let decision = w.decide(HUMAN, &request, "approve");
    let run = w.apply(&case_id, true, &[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    let out: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(out["outcome"], "applied");
    assert_eq!(out["decision_event_id"].as_str(), Some(decision.id.as_str()));
    assert_eq!(out["proposal_event_id"].as_str(), Some(request.id.as_str()));
    assert_eq!(out["state"], "human-reviewed");
    let page = w.page();
    assert!(page.contains("quality: 0.55") && page.contains(&format!("decision: {}", decision.id)), "{page}");
    assert!(page.contains(&format!("proposal: {}", request.id)) && page.contains("page_digest: sha256:"), "{page}");
    {
        let f = w.forum.lock().unwrap();
        assert_eq!(f.applied_count(&decision.id), 1);
        assert!(f.accepted.iter().all(|(_, _, caller)| *caller == pk(PROPOSER)));
    }
    let again = w.apply(&case_id, true, &[]);
    assert_eq!(again.code, 0, "{}{}", again.stdout, again.stderr);
    assert_eq!(serde_json::from_str::<Value>(&again.stdout).unwrap()["outcome"], "already-applied");
    assert_eq!(w.page(), page);
    assert_eq!(w.forum.lock().unwrap().applied_count(&decision.id), 1);
}

/// Item 7: the refusals and their exit codes through the binary: an old id
/// form (2), a foreign id (2), no decision yet (2), a rejection (2), the
/// forum down (3, held), a missing data directory argument (2, the parser)
/// and a missing key (1).
#[test]
fn refusals_and_exit_codes_through_the_binary() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    let digest = case_id.strip_prefix("vault-").unwrap().to_string();
    for (id, code) in [(format!("vc-vault-{digest}"), "LEGACY_CASE_ID"), (digest.clone(), "LEGACY_CASE_ID"), ("vc-elev-x".to_string(), "NOT_A_VAULT_CASE")] {
        let run = w.apply(&id, false, &[]);
        assert_eq!(run.code, 2, "{id}: {}{}", run.stdout, run.stderr);
        assert!(run.stdout.contains(&format!("[{code}]")), "{id}: {}", run.stdout);
    }
    let legacy = w.apply(&format!("vc-vault-{digest}"), false, &[]);
    assert!(legacy.stdout.contains("vault-<digest>"), "{}", legacy.stdout);
    let none = w.apply(&case_id, false, &[]);
    assert_eq!(none.code, 2);
    assert!(none.stdout.contains("[NO_DECISION]"), "{}", none.stdout);
    w.forum.lock().unwrap().down = true;
    w.decide(HUMAN, &request, "approve");
    let down = w.apply(&case_id, false, &[]);
    assert_eq!(down.code, 3, "{}{}", down.stdout, down.stderr);
    assert!(down.stdout.starts_with("HELD"), "{}", down.stdout);
    assert_eq!(w.page(), BEFORE);
    let mut cmd = w.command();
    cmd.args(["apply", &case_id]).env("VAULT_NOSTR_SECRET", PROPOSER);
    assert_eq!(World::run(cmd).code, 2, "clap refuses a missing --data-dir");
    let mut cmd = w.command();
    cmd.args(["apply", &case_id, "--data-dir"]).arg(&w.data);
    let nokey = World::run(cmd);
    assert_eq!(nokey.code, 1, "{}{}", nokey.stdout, nokey.stderr);
    assert!(nokey.stderr.contains("signing key is required"), "{}", nokey.stderr);

    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    w.decide(HUMAN, &request, "reject");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 2);
    assert!(run.stdout.contains("[NOT_APPROVED]"), "{}", run.stdout);
}

/// Item 7: the receipt endpoint's registered-agent rule. A vault key the
/// forum has not registered as an agent writes the page but cannot post the
/// receipt: held, not-configured (exit 3); once it is registered, the next run
/// posts the receipt once and nothing is written again. A lost
/// compare-and-swap is retried.
#[test]
fn the_receipt_needs_a_registered_agent_and_survives_a_lost_swap() {
    let w = World::new();
    w.forum.lock().unwrap().agents.clear();
    let (case_id, request) = w.propose(AFTER);
    let decision = w.decide(HUMAN, &request, "approve");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 3, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("[not-configured]") && run.stdout.contains("registered agent"), "{}", run.stdout);
    let written = w.page();
    assert!(written.contains("quality: 0.55"));
    {
        let mut f = w.forum.lock().unwrap();
        f.agents.insert(pk(PROPOSER));
        f.lose_next_swap = true;
    }
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert_eq!(w.page(), written);
    assert_eq!(w.forum.lock().unwrap().applied_count(&decision.id), 1);
}

/// Item 5 through the binary: a request (signed by the vault key, as any
/// 31402 could be) naming a page outside the vault is refused before
/// anything is read or written.
#[test]
fn a_page_outside_the_vault_is_refused_through_the_binary() {
    let w = World::new();
    let diff = "--- a/../../outside\n+++ b/../../outside\n@@ -1,1 +1,1 @@\n-x\n+y\n";
    let p = vault_core::proposal::PatchProposal::new(
        vault_core::proposal::Level::Content, "urn:x", "../../outside", "h", diff, vec![], "process:vault/1.0", "g",
        "2027-01-04T00:00:00Z",
    )
    .with_base(vault_core::apply::page_digest(Some("x\n")));
    let case_id = vault_core::apply::case_id_for(&p);
    let request = sign(PROPOSER, 31402, vec![tag(&["d", &case_id])], serde_json::to_string(&p).unwrap(), now() - 10);
    w.relay.lock().unwrap().events.push(request.clone());
    w.forum.lock().unwrap().raise(&request);
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("[BAD_PAGE]"), "{}", run.stdout);
    assert!(!w.repo.parent().unwrap().parent().unwrap().join("outside.md").exists());
}

