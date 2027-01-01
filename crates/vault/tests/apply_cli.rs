//! `vault apply` through the built binary, end to end: argument parsing, the
//! environment it reads, exit codes and output, against a fake forum (the
//! decisions API and the receipt endpoint over real HTTP, NIP-98 checked with
//! the forum kit's own verifier) and a fake relay over a real websocket.
//!
//! The library tests in `visionclaw_server::services::vault_apply` drive the
//! same implementation through its parts; these run the command an operator
//! runs, in a process of its own, so its build profile and environment are the
//! operator's.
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
/// The page's subject.
const IRI: &str = "urn:ngm:class:golden";
const BEFORE: &str = "---\ntype: Class\npublic: true\nresource: urn:ngm:class:golden\nstatus: draft\nquality: 0.35\n---\nbody\n";
const AFTER: &str = "---\ntype: Class\npublic: true\nresource: urn:ngm:class:golden\nstatus: draft\nquality: 0.55\n---\nbody\n";

fn pk(secret: &str) -> String {
    vault::nostr::public_key_hex(&vault::nostr::signing_key_from_hex(secret).unwrap())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn sign(
    secret: &str,
    kind: u64,
    tags: Vec<Vec<String>>,
    content: String,
    created_at: u64,
) -> NostrEvent {
    let key = vault::nostr::signing_key_from_hex(secret).unwrap();
    vault::nostr::sign(
        UnsignedEvent {
            pubkey: pk(secret),
            created_at,
            kind,
            tags,
            content,
        },
        &key,
    )
    .unwrap()
}

fn tag(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_string()).collect()
}

fn d_tag(e: &NostrEvent) -> Option<&str> {
    e.tags
        .iter()
        .find(|t| t.len() >= 2 && t[0] == "d")
        .map(|t| t[1].as_str())
}

// ---------------------------------------------------------------------------
// The fake relay: NIP-01 `REQ`/`EVENT`/`CLOSE` over a real websocket.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Relay {
    events: Vec<NostrEvent>,
    /// What every read is closed with, if any.
    closes_reads: Option<String>,
}

fn filter_matches(f: &Value, e: &NostrEvent) -> bool {
    let any = |key: &str, value: &str| {
        f.get(key).and_then(Value::as_array).is_none_or(|vs| {
            vs.iter()
                .any(|v| v.as_str().is_some_and(|v| v.eq_ignore_ascii_case(value)))
        })
    };
    let kind_ok = f
        .get("kinds")
        .and_then(Value::as_array)
        .is_none_or(|ks| ks.iter().any(|k| k.as_u64() == Some(e.kind)));
    let d_ok = f
        .get("#d")
        .and_then(Value::as_array)
        .is_none_or(|ds| d_tag(e).is_some_and(|d| ds.iter().any(|v| v.as_str() == Some(d))));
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
    let Ok(mut ws) = tungstenite::accept(stream) else {
        return;
    };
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
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        match v[0].as_str() {
            Some("REQ") => {
                let sub = v[1].clone();
                if let Some(why) = state.lock().unwrap().closes_reads.clone() {
                    let _ = ws.send(Message::Text(json!(["CLOSED", sub, why]).to_string()));
                    continue;
                }
                let filters: Vec<Value> = v.as_array().map(|a| a[2..].to_vec()).unwrap_or_default();
                let events = state.lock().unwrap().events.clone();
                for e in events
                    .iter()
                    .filter(|e| filters.iter().any(|f| filter_matches(f, e)))
                {
                    let _ = ws.send(Message::Text(json!(["EVENT", sub, e]).to_string()));
                }
                let _ = ws.send(Message::Text(json!(["EOSE", sub]).to_string()));
            }
            Some("EVENT") => {
                let Ok(e) = serde_json::from_value::<NostrEvent>(v[1].clone()) else {
                    continue;
                };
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
        self.cases
            .entry(case)
            .or_insert_with(|| request.pubkey.clone());
    }

    /// A 31403 the relay projected: a decision row and its receipt at
    /// `projection-committed`; a supersession marks the row it names.
    fn project(&mut self, e: &NostrEvent) {
        let action = serde_json::from_str::<Value>(&e.content).unwrap()["action"]
            .as_str()
            .unwrap()
            .to_string();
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
        self.receipts
            .insert(e.id.clone(), ("projection-committed".into(), case.clone()));
        self.rows.push(json!({
            "decision_id": id, "case_id": case, "outcome": action, "outcome_detail": null,
            "broker_pubkey": e.pubkey, "reasoning": "", "prior_decision_id": prior, "superseded_by": null,
            "decided_at": e.created_at as f64, "signed_event": e,
        }));
    }

    fn decisions(&self, url: &reqwest_free::Url) -> (u16, String) {
        let case = url.query("case_id").unwrap_or_default();
        let limit: usize = url
            .query("limit")
            .and_then(|l| l.parse().ok())
            .unwrap_or(100)
            .clamp(1, 200);
        let offset: usize = url
            .query("offset")
            .and_then(|o| o.parse().ok())
            .unwrap_or(0);
        let mut rows: Vec<&Value> = self
            .rows
            .iter()
            .filter(|r| r["case_id"].as_str() == Some(case.as_str()))
            .collect();
        rows.sort_by(|a, b| {
            b["decided_at"]
                .as_f64()
                .partial_cmp(&a["decided_at"].as_f64())
                .unwrap()
        });
        let page: Vec<&Value> = rows.into_iter().skip(offset).take(limit).collect();
        (
            200,
            json!({ "decisions": page, "limit": limit, "offset": offset }).to_string(),
        )
    }

    /// `POST /api/governance/receipts/{id}/application`, in the forum's order.
    fn receipt(&mut self, event_id: &str, caller: &str, body: &[u8]) -> (u16, String) {
        let err = |s: u16, m: &str| (s, json!({ "error": m }).to_string());
        let Ok(v) = serde_json::from_slice::<Value>(body) else {
            return err(400, "bad body: not JSON");
        };
        let unknown =
            "stage must be one of consumer-received, applied, not-applied, applied-manually";
        let Some(requested) = v["stage"].as_str().and_then(ReceiptStage::parse) else {
            return err(400, unknown);
        };
        let Some((current, case)) = self.receipts.get(event_id).cloned() else {
            return err(404, "receipt not found");
        };
        let current = ReceiptStage::parse(&current).unwrap();
        if !requested.is_application_stage() {
            return err(400, unknown);
        }
        let admin = self.admins.contains(caller);
        if !admin {
            if !self.agents.contains(caller) {
                return err(
                    403,
                    "only a registered agent or an admin may report an application stage",
                );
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
        self.receipts.insert(
            event_id.to_string(),
            (requested.as_str().to_string(), case.clone()),
        );
        self.accepted.push((
            event_id.to_string(),
            requested.as_str().to_string(),
            caller.to_string(),
        ));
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
        self.accepted
            .iter()
            .filter(|(d, s, _)| d == decision && s == "applied")
            .count()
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
            Self {
                path: path.to_string(),
                query,
            }
        }
        pub fn query(&self, key: &str) -> Option<String> {
            self.query
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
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

/// What a proposal says of a page is signed and published. A forum whose answer cannot be
/// read makes the reason name the request, and so the forum's address.
#[test]
fn a_signed_proposal_holds_no_address() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    w.decide(HUMAN, &request, "approve");
    assert_eq!(w.apply(&case_id, false, &[]).code, 0);
    w.commit();
    let staged = w.repo.parent().unwrap().join("staged.md");
    std::fs::write(&staged, w.page().replace("0.55", "0.56")).unwrap();
    // A page that is not the API's JSON, and an answer over the limit of 4 MiB.
    for (length, expected) in [
        (64, "not the decisions API's shape"),
        (5 << 20, "more than the"),
    ] {
        let origin = serve_answer("200 OK", "Content-Type: text/html\r\n", length);
        let mut reasons = std::collections::BTreeSet::new();
        for host in ["127.0.0.1", "127.1"] {
            let forum = origin
                .replace("://", "://made-up-user:made-up-pass@")
                .replace("127.0.0.1", host)
                + "/made-up-path?key=made-up-key";
            for (json, dry) in [(true, true), (false, true), (true, false), (false, false)] {
                let before = w.relay.lock().unwrap().events.len();
                let mut cmd = w.command();
                if json {
                    cmd.arg("--json");
                }
                cmd.args(["propose", "--whole-page", "--hypothesis", "h", "--diff"])
                    .arg(&staged);
                if dry {
                    cmd.arg("--dry-run");
                }
                cmd.arg(PAGE)
                    .env("VAULT_RELAY_URL", &w.relay_url)
                    .env("FORUM_API_URL", &forum)
                    .env("VAULT_NOSTR_SECRET", PROPOSER);
                let said = World::run(cmd);
                assert_eq!(said.code, 0, "{}{}", said.stdout, said.stderr);
                let events = w.relay.lock().unwrap().events.split_off(before);
                assert_eq!(events.len(), usize::from(!dry));
                let mut texts = vec![said.stdout, said.stderr];
                for event in &events {
                    let told: vault_core::proposal::PatchProposal =
                        serde_json::from_str(&event.content).unwrap();
                    let check = told.page_check.unwrap();
                    assert_eq!(check.verdict, "INVALID");
                    assert!(check.reason.contains(expected), "{}", check.reason);
                    assert!(
                        check.reason.contains("<--forum-api or FORUM_API_URL>"),
                        "{}",
                        check.reason
                    );
                    texts.push(serde_json::to_string(event).unwrap());
                    reasons.insert(check.reason);
                }
                for text in &texts {
                    for part in ["made-up", "127.0.0.1", "127.1"] {
                        let line = text.lines().find(|line| line.contains(part));
                        assert!(line.is_none(), "{host}, dry {dry}: {part} in {line:?}");
                    }
                }
            }
        }
        // A user, a password and a key that are words of the reason leave no gap in it.
        let forum = origin.replace("://", "://forum:decisions@") + "/answer?key=could";
        let mut cmd = w.command();
        cmd.args(["--json", "propose", "--whole-page", "--hypothesis", "h"])
            .arg("--diff")
            .arg(&staged)
            .args(["--dry-run", PAGE])
            .env("VAULT_RELAY_URL", &w.relay_url)
            .env("FORUM_API_URL", &forum)
            .env("VAULT_NOSTR_SECRET", PROPOSER);
        let said = World::run(cmd);
        assert_eq!(said.code, 0, "{}{}", said.stdout, said.stderr);
        let told: Value = serde_json::from_str(&said.stdout).unwrap();
        let reason = told["proposal"]["page_check"]["reason"].as_str().unwrap();
        reasons.insert(reason.to_owned());
        assert_eq!(reasons.len(), 1, "{reasons:?}");
    }
}

/// A forum that gives every caller one answer, with a body of `length` letters.
fn serve_answer(status: &'static str, headers: &'static str, length: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (mut request, mut part) = (Vec::new(), [0; 4096]);
            while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                match stream.read(&mut part) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&part[..n]),
                }
            }
            let answer = format!(
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n{}",
                "x".repeat(length)
            );
            let _ = stream.write_all(answer.as_bytes());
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
    let length: usize = header("content-length")
        .and_then(|l| l.parse().ok())
        .unwrap_or(0);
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
        .and_then(|a| {
            nostr_bbs_core::nip98::verify_token(&a, &format!("{origin}{target}"), &method, payload)
                .ok()
        })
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
            format!(
                "principals:\n  - did: did:nostr:{}\n    label: owner\n    kind: human\n",
                pk(HUMAN)
            ),
        )
        .unwrap();
        std::fs::write(repo.join(format!("knowledge/{PAGE}.md")), BEFORE).unwrap();
        let relay = Arc::new(Mutex::new(Relay::default()));
        let forum = Arc::new(Mutex::new(Forum::default()));
        forum.lock().unwrap().agents.insert(pk(PROPOSER));
        let relay_url = serve_relay(relay.clone());
        let forum_url = serve_forum(forum.clone());
        let data = dir.path().join("applier");
        let world = Self {
            repo,
            data,
            relay_url,
            forum_url,
            relay,
            forum,
            _dir: dir,
        };
        world.commit();
        world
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
        self.command_in(&self.repo)
    }

    /// [`Self::command`] for the checkout at `repo`.
    fn command_in(&self, repo: &std::path::Path) -> Command {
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
        cmd.env("NO_PROXY", "127.0.0.1,localhost")
            .env("no_proxy", "127.0.0.1,localhost");
        cmd.env(
            "VISIONCLAW_DECISION_APPROVERS",
            format!("{},{}:custodial", pk(HUMAN), pk(CUSTODIAN)),
        );
        cmd.arg("--repo").arg(repo);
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
        self.propose_level("content", &["--diff", staged.to_str().unwrap()])
    }

    /// `vault propose --level demotion`: the same page, deprecated.
    fn propose_demotion(&self) -> (String, NostrEvent) {
        self.propose_level("demotion", &[])
    }

    fn propose_level(&self, level: &str, extra: &[&str]) -> (String, NostrEvent) {
        let mut cmd = self.command();
        cmd.arg("--json")
            .arg("propose")
            .args([
                "--relay",
                &self.relay_url,
                "--level",
                level,
                "--hypothesis",
                "quality is understated",
            ])
            .args(extra)
            .arg(PAGE)
            .env("VAULT_NOSTR_SECRET", PROPOSER);
        let run = Self::run(cmd);
        assert_eq!(
            run.code, 0,
            "vault propose failed: {}{}",
            run.stdout, run.stderr
        );
        let out: Value = serde_json::from_str(&run.stdout).unwrap();
        let case_id = out["case_id"].as_str().unwrap().to_string();
        let event_id = out["event_id"].as_str().unwrap().to_string();
        let request = self
            .relay
            .lock()
            .unwrap()
            .events
            .iter()
            .find(|e| e.id == event_id)
            .cloned()
            .unwrap();
        self.forum.lock().unwrap().raise(&request);
        (case_id, request)
    }

    /// A first-order decision by `secret` on `request`, projected by the
    /// forum and stored by the relay.
    fn decide(&self, secret: &str, request: &NostrEvent, action: &str) -> NostrEvent {
        self.decide_on(secret, request, action, IRI)
    }

    /// [`Self::decide`], naming `iri` as the subject. `promote` and `demote`
    /// carry it, as the contract's `DecisionOutcome` requires.
    fn decide_on(&self, secret: &str, request: &NostrEvent, action: &str, iri: &str) -> NostrEvent {
        let mut content =
            json!({ "action": action, "reasoning": "Checked against the cited source." });
        if matches!(action, "promote" | "demote") {
            content["iri"] = json!(iri);
        }
        let d = sign(
            secret,
            31403,
            vec![
                tag(&["d", d_tag(request).unwrap()]),
                tag(&["e", &request.id]),
            ],
            content.to_string(),
            request.created_at.max(now()),
        );
        self.publish(&d);
        d
    }

    /// A decision by `secret` superseding `of` on the same case.
    fn supersede(&self, secret: &str, of: &NostrEvent, action: &str) -> NostrEvent {
        let d = Self::superseding(secret, of, action);
        self.publish(&d);
        d
    }

    /// [`Self::supersede`], signed but not published.
    fn superseding(secret: &str, of: &NostrEvent, action: &str) -> NostrEvent {
        sign(
            secret,
            31403,
            vec![
                tag(&["d", d_tag(of).unwrap()]),
                tag(&["e", &of.id, "", "supersedes"]),
            ],
            json!({ "action": action, "reasoning": "After a second look at the cited source." })
                .to_string(),
            of.created_at + 1,
        )
    }

    /// A first-order decision by the human on `request` with these signed
    /// bytes.
    fn decide_with(&self, request: &NostrEvent, content: &str) -> NostrEvent {
        let d = sign(
            HUMAN,
            31403,
            vec![
                tag(&["d", d_tag(request).unwrap()]),
                tag(&["e", &request.id]),
            ],
            content.to_string(),
            request.created_at.max(now()),
        );
        self.publish(&d);
        d
    }

    /// Propose `after`, have the human approve it and apply it: the case, its
    /// request and its decision.
    fn change(&self, after: &str) -> (String, NostrEvent, NostrEvent) {
        let (case_id, request) = self.propose(after);
        let decision = self.decide(HUMAN, &request, "approve");
        let run = self.apply(&case_id, false, &[]);
        assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
        (case_id, request, decision)
    }

    /// [`Self::change`], whatever `vault apply` answers.
    fn try_change(&self, after: &str, extra: &[&str]) -> (String, Run) {
        let staged = self.repo.parent().unwrap().join("staged.md");
        std::fs::write(&staged, after).unwrap();
        let (case_id, request) = self.propose_level(
            "content",
            &[&["--diff", staged.to_str().unwrap()], extra].concat(),
        );
        self.decide(HUMAN, &request, "approve");
        let run = self.apply(&case_id, false, &[]);
        (case_id, run)
    }

    /// [`Self::try_change`] with the whole page shown to its signer, who is told
    /// what the forum's events say of it.
    fn try_whole(&self, after: &str) -> (String, Run) {
        self.try_change(after, &["--whole-page", "--forum-api", &self.forum_url])
    }

    /// The proposal the forum was last asked about.
    fn last_proposal(&self) -> vault_core::proposal::PatchProposal {
        let relay = self.relay.lock().unwrap();
        let request = relay.events.iter().rfind(|e| e.kind == 31402).unwrap();
        serde_json::from_str(&request.content).unwrap()
    }

    /// `p`, not made by `vault propose`, raised and approved by the human, and
    /// what `vault apply` answers.
    fn try_by_hand(&self, mut p: vault_core::proposal::PatchProposal) -> Run {
        p.digest = p.recompute_digest();
        let case_id = vault_core::apply::case_id_for(&p);
        let request = sign(
            PROPOSER,
            31402,
            vec![tag(&["d", &case_id])],
            serde_json::to_string(&p).unwrap(),
            now() - 10,
        );
        self.relay.lock().unwrap().events.push(request.clone());
        self.forum.lock().unwrap().raise(&request);
        self.decide(HUMAN, &request, "approve");
        self.apply(&case_id, false, &[])
    }

    /// Another operator's machine: a data directory that knows no case.
    fn another_applier(&mut self) {
        self.data = self.data.with_file_name("another");
    }

    /// The files in the vault's directory other than the page.
    fn others(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.repo.join("knowledge"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| *p != self.page_path())
            .collect()
    }

    /// The corpus as a git checkout with everything in it committed.
    fn commit(&self) {
        for args in [
            &["init", "-q"][..],
            &["add", "-A"],
            &["commit", "-q", "--allow-empty", "-m", "state"],
        ] {
            let out = Command::new("git")
                .arg("-C")
                .arg(&self.repo)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    /// `vault verify` against the fake forum and relay.
    fn verify(&self, extra: &[&str]) -> Run {
        let mut cmd = self.command();
        cmd.args([
            "verify",
            "--forum-api",
            &self.forum_url,
            "--relay",
            &self.relay_url,
        ])
        .args(extra);
        Self::run(cmd)
    }

    /// Take away the forum's receipt row for `decision` (its receipt is then
    /// held), returning it.
    fn hold_receipt(&self, decision: &NostrEvent) -> (String, String) {
        self.forum
            .lock()
            .unwrap()
            .receipts
            .remove(&decision.id)
            .unwrap()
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

/// Item 1a: in the build an operator runs (a
/// debug build, no profile declared), a custodial key's approval is refused
/// unless the command line names the exception; nothing is written or posted.
#[test]
fn a_custodial_approval_is_refused_by_the_command_line_without_the_flag() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    w.decide(CUSTODIAN, &request, "approve");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(
        run.code, 2,
        "applied without a human: {}{}",
        run.stdout, run.stderr
    );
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
        .args([
            "--forum-api",
            &w.forum_url,
            "--relay",
            &w.relay_url,
            "--allow-no-human-signer",
        ])
        .env("VAULT_NOSTR_SECRET", PROPOSER);
    let run = World::run(cmd);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("NO_HUMAN_SIGNER_REFUSED"),
        "{}",
        run.stdout
    );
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
    assert!(
        w.forum.lock().unwrap().accepted.is_empty(),
        "the forum was told it was applied"
    );
}

/// `vault verify` through the binary: after a real apply, the page is
/// UNVERIFIABLE OFFLINE with no events (14), VERIFIED against the forum and
/// against a directory of the signed events (0), and INVALID (10) once the page
/// is edited by hand.
#[test]
fn vault_verify_gives_each_verdict() {
    let w = World::new();
    w.commit();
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
    assert_eq!(offline.code, 14, "{}{}", offline.stdout, offline.stderr);
    assert!(
        offline
            .stdout
            .contains(&format!("UNVERIFIABLE OFFLINE {PAGE}")),
        "{}",
        offline.stdout
    );
    let online = verify(&["--forum-api", &w.forum_url, "--relay", &w.relay_url]);
    assert_eq!(online.code, 0, "{}{}", online.stdout, online.stderr);
    assert!(
        online.stdout.contains(&format!("VERIFIED {PAGE}")),
        "{}",
        online.stdout
    );
    let events = w.repo.parent().unwrap().join("events");
    std::fs::create_dir_all(&events).unwrap();
    std::fs::write(
        events.join("case.json"),
        json!([request, decision]).to_string(),
    )
    .unwrap();
    let from_dir = verify(&["--events", events.to_str().unwrap()]);
    assert_eq!(from_dir.code, 0, "{}{}", from_dir.stdout, from_dir.stderr);
    assert!(
        from_dir.stdout.contains(&format!("VERIFIED {PAGE}")),
        "{}",
        from_dir.stdout
    );
    std::fs::write(
        w.page_path(),
        w.page().replace("body", "body, edited by hand"),
    )
    .unwrap();
    let edited = verify(&[]);
    assert_eq!(edited.code, 10, "{}{}", edited.stdout, edited.stderr);
    assert!(
        edited.stdout.contains(&format!("INVALID {PAGE}")),
        "{}",
        edited.stdout
    );
}

/// Item 6b (B7): when the forum already holds a different terminal stage
/// (an admin recorded `not-applied`), its 409 is not read as "the forum
/// holds the applied receipt".
#[test]
fn a_receipt_the_forum_holds_at_another_stage_is_not_claimed() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    let decision = w.decide(HUMAN, &request, "approve");
    w.forum
        .lock()
        .unwrap()
        .receipts
        .insert(decision.id.clone(), ("not-applied".into(), case_id.clone()));
    let run = w.apply(&case_id, false, &[]);
    assert_ne!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert!(
        !run.stdout.contains("the forum holds the applied receipt"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.contains("receipt state unknown"),
        "{}",
        run.stdout
    );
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
    assert!(
        run.stdout.contains("confirmed by API only"),
        "stdout: {}",
        run.stdout
    );
    assert!(
        run.stderr.contains("confirmed by the API only"),
        "stderr: {}",
        run.stderr
    );
}

/// The addresses of the relay and the forum are in no line of `vault apply` and `vault
/// verify`: not in a reason, the source of the events or the log, at any level.
#[test]
fn the_addresses_of_the_relay_and_the_forum_are_not_printed() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    assert_eq!(w.apply(&case_id, false, &[]).code, 2);
    w.decide(HUMAN, &request, "approve");
    let with_password = |url: &str| url.replace("://", "://made-up-user:made-up-pass@");
    let relay = format!(
        "{}/made-up-path?key=made-up-key",
        with_password(&w.relay_url)
    );
    let forum = format!("{}/made-up-key", with_password(&w.forum_url));
    let nobody = "http://made-up-user:made-up-pass@127.0.0.1:9";
    let refused = "http://made-up-user:made-up-pass@made-up.example";
    let run = |forum: &str, json: bool, args: &[&str]| {
        let mut cmd = w.command();
        if json {
            cmd.arg("--json");
        }
        cmd.args(args)
            .env("VAULT_RELAY_URL", &relay)
            .env("FORUM_API_URL", forum)
            .env("VAULT_APPLY_DATA_DIR", &w.data)
            .env("VAULT_NOSTR_SECRET", PROPOSER)
            .env(
                "RUST_LOG",
                "debug,nostr_relay_pool=trace,tungstenite=trace,reqwest=trace",
            );
        let said = World::run(cmd);
        for text in [&said.stdout, &said.stderr] {
            for part in ["made-up", "127.0.0.1"] {
                let line = text.lines().find(|line| line.contains(part));
                assert!(line.is_none(), "{args:?} prints {part}: {line:?}");
            }
        }
        said
    };
    let apply = ["apply", case_id.as_str()];
    for forum in [&forum, nobody, refused] {
        for json in [false, true] {
            let said = run(forum, json, &apply);
            assert_eq!(said.code, 3, "{}{}", said.stdout, said.stderr);
            assert!(said.stdout.contains("FORUM_API_URL"), "{}", said.stdout);
        }
    }
    // A redirect that repeats the user and the key to another host, and an address that
    // the URL library writes another way.
    let elsewhere = serve_answer(
        "302 Found",
        "Location: https://made-up-user:made-up-pass@else.example/?key=made-up-key\r\n",
        0,
    );
    let elsewhere = with_password(&elsewhere);
    let query = serve_answer(
        "302 Found",
        "Location: https://else.example/login?next=made-up-key&user=made-up-user\r\n",
        0,
    );
    let query = format!("{}/made-up-key", with_password(&query));
    let short = with_password(&w.forum_url).replace("127.0.0.1", "127.1") + "/made-up-key";
    for forum in [&elsewhere, &query, &short] {
        for json in [false, true] {
            assert_eq!(run(forum, json, &apply).code, 3);
        }
    }
    // The page is applied, so that `verify` has a stamp to ask about.
    assert_eq!(run(&w.forum_url, false, &apply).code, 0);
    assert_eq!(run(nobody, true, &["verify"]).code, 3);
    assert_eq!(run(refused, false, &["verify"]).code, 1);
    let staged = w.repo.parent().unwrap().join("staged.md");
    std::fs::write(&staged, w.page().replace("0.55", "0.56")).unwrap();
    let whole = [
        "propose",
        "--whole-page",
        "--diff",
        staged.to_str().unwrap(),
        PAGE,
    ];
    for forum in [&elsewhere, &query, &short] {
        for json in [false, true] {
            assert_eq!(run(forum, json, &["verify"]).code, 3);
            let said = run(forum, json, &whole);
            assert_eq!(said.code, 1, "{}{}", said.stdout, said.stderr);
            assert!(
                said.stderr.contains("nothing can be said of"),
                "{}",
                said.stderr
            );
        }
    }
    // A user name that is a word of the setting's name does not change the name. The forum
    // here refuses a token that was signed for an address with a user.
    let relay_as_user = w.forum_url.replace("://", "://relay:made-up-pass@");
    for json in [false, true] {
        let said = run(&relay_as_user, json, &["verify"]);
        assert_eq!(said.code, 3, "{}{}", said.stdout, said.stderr);
        let told = "GET <--forum-api or FORUM_API_URL> answered 401";
        assert!(said.stdout.contains(told), "{}", said.stdout);
    }
    for json in [false, true] {
        let said = run(&w.forum_url, json, &["verify"]);
        assert_eq!(said.code, 0, "{}{}", said.stdout, said.stderr);
        let source = "the forum at <--forum-api or FORUM_API_URL> and the relay <--relay or VAULT_RELAY_URL>";
        assert!(said.stdout.contains(source), "{}", said.stdout);
    }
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
    assert_eq!(
        out["decision_event_id"].as_str(),
        Some(decision.id.as_str())
    );
    assert_eq!(out["proposal_event_id"].as_str(), Some(request.id.as_str()));
    assert_eq!(out["state"], "human-reviewed");
    let page = w.page();
    assert!(
        page.contains("quality: 0.55") && page.contains(&format!("decision: {}", decision.id)),
        "{page}"
    );
    assert!(
        page.contains(&format!("proposal: {}", request.id))
            && page.contains("page_digest: sha256:"),
        "{page}"
    );
    {
        let f = w.forum.lock().unwrap();
        assert_eq!(f.applied_count(&decision.id), 1);
        assert!(f
            .accepted
            .iter()
            .all(|(_, _, caller)| *caller == pk(PROPOSER)));
    }
    let again = w.apply(&case_id, true, &[]);
    assert_eq!(again.code, 0, "{}{}", again.stdout, again.stderr);
    assert_eq!(
        serde_json::from_str::<Value>(&again.stdout).unwrap()["outcome"],
        "already-applied"
    );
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
    for (id, code) in [
        (format!("vc-vault-{digest}"), "LEGACY_CASE_ID"),
        (digest.clone(), "LEGACY_CASE_ID"),
        ("vc-elev-x".to_string(), "NOT_A_VAULT_CASE"),
    ] {
        let run = w.apply(&id, false, &[]);
        assert_eq!(run.code, 2, "{id}: {}{}", run.stdout, run.stderr);
        assert!(
            run.stdout.contains(&format!("[{code}]")),
            "{id}: {}",
            run.stdout
        );
    }
    let legacy = w.apply(&format!("vc-vault-{digest}"), false, &[]);
    assert!(
        legacy.stdout.contains("vault-<digest>"),
        "{}",
        legacy.stdout
    );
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
    cmd.args(["apply", &case_id])
        .env("VAULT_NOSTR_SECRET", PROPOSER);
    assert_eq!(World::run(cmd).code, 2, "clap refuses a missing --data-dir");
    let mut cmd = w.command();
    cmd.args(["apply", &case_id, "--data-dir"]).arg(&w.data);
    let nokey = World::run(cmd);
    assert_eq!(nokey.code, 1, "{}{}", nokey.stdout, nokey.stderr);
    assert!(
        nokey.stderr.contains("signing key is required"),
        "{}",
        nokey.stderr
    );

    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    w.decide(HUMAN, &request, "reject");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 2);
    assert!(run.stdout.contains("[NOT_APPROVED]"), "{}", run.stdout);
}

/// Item 7: the receipt endpoint's registered-agent rule. A vault key the
/// forum has not registered as an agent writes the page but cannot post the
/// receipt: held, not-configured, the page written (exit 5); once it is registered, the next run
/// posts the receipt once and nothing is written again. A lost
/// compare-and-swap is retried.
#[test]
fn the_receipt_needs_a_registered_agent_and_survives_a_lost_swap() {
    let w = World::new();
    w.forum.lock().unwrap().agents.clear();
    let (case_id, request) = w.propose(AFTER);
    let decision = w.decide(HUMAN, &request, "approve");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 5, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[not-configured]") && run.stdout.contains("registered agent"),
        "{}",
        run.stdout
    );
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
        vault_core::proposal::Level::Content,
        "urn:x",
        "../../outside",
        "h",
        diff,
        vec![],
        "process:vault/1.0",
        "g",
    )
    .with_base(vault_core::apply::page_digest(Some("x\n")));
    let case_id = vault_core::apply::case_id_for(&p);
    let request = sign(
        PROPOSER,
        31402,
        vec![tag(&["d", &case_id])],
        serde_json::to_string(&p).unwrap(),
        now() - 10,
    );
    w.relay.lock().unwrap().events.push(request.clone());
    w.forum.lock().unwrap().raise(&request);
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("[BAD_PAGE]"), "{}", run.stdout);
    assert!(!w
        .repo
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("outside.md")
        .exists());
}

/// A header whose values a YAML writer would spell differently: the signed
/// diff shows only the change, and only that, `status` and `verified` are
/// written; the same for a demotion.
#[test]
fn only_what_the_signed_diff_shows_is_written() {
    let before = BEFORE.replace(
        "quality: 0.35\n",
        "quality: 0.35\n# why this version\nversion: 1.10\ncode: 0x1F   # hex\n",
    );
    for demotion in [false, true] {
        let w = World::new();
        std::fs::write(w.page_path(), &before).unwrap();
        w.commit();
        let after = before.replace("body\n", "a better body\n");
        let (case_id, request) = if demotion {
            w.propose_demotion()
        } else {
            w.propose(&after)
        };
        let diff = serde_json::from_str::<Value>(&request.content).unwrap()["diff"]
            .as_str()
            .unwrap()
            .to_string();
        let changed: Vec<&str> = diff
            .lines()
            .skip(3)
            .filter(|l| l.starts_with(['-', '+']))
            .collect();
        let shown: &[&str] = if demotion {
            &["-status: draft", "+status: deprecated"]
        } else {
            &["-body", "+a better body"]
        };
        assert_eq!(changed, shown, "{diff}");
        w.decide(HUMAN, &request, "approve");
        let run = w.apply(&case_id, false, &[]);
        assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
        let page = w.page();
        let at = page.find("verified:\n").unwrap();
        let end = at + page[at..].find("\n---\n").unwrap() + 1;
        let unstamped = format!("{}{}", &page[..at], &page[end..]);
        let expected = if demotion {
            before.replace("status: draft", "status: deprecated")
        } else {
            after.replace("status: draft", "status: stable")
        };
        assert_eq!(unstamped, expected);
        let verify = w.verify(&[]);
        assert!(
            verify.stdout.contains(&format!("VERIFIED {PAGE}")),
            "{}{}",
            verify.stdout,
            verify.stderr
        );
    }
}

/// Every verb of the contract on both kinds of proposal. `promote` raises the
/// subject to stable and `demote` lowers it to deprecated, so each applies
/// only the proposal that does that; `approve` approves what was proposed.
#[test]
fn each_verb_applies_only_the_change_it_names() {
    for (demotion, action, applied) in [
        (false, "approve", true),
        (false, "promote", true),
        (false, "demote", false),
        (false, "reject", false),
        (false, "amend", false),
        (false, "delegate", false),
        (false, "precedent", false),
        (true, "approve", true),
        (true, "promote", false),
        (true, "demote", true),
        (true, "reject", false),
        (true, "amend", false),
        (true, "delegate", false),
        (true, "precedent", false),
    ] {
        let w = World::new();
        let (case_id, request) = if demotion {
            w.propose_demotion()
        } else {
            w.propose(AFTER)
        };
        let decision = w.decide(HUMAN, &request, action);
        let run = w.apply(&case_id, false, &[]);
        let at = format!("demotion={demotion} {action}: {}{}", run.stdout, run.stderr);
        if applied {
            assert_eq!(run.code, 0, "{at}");
            let status = if demotion {
                "status: deprecated"
            } else {
                "status: stable"
            };
            assert!(w.page().contains(status), "{at}");
            assert_eq!(
                w.forum.lock().unwrap().applied_count(&decision.id),
                1,
                "{at}"
            );
        } else {
            assert_eq!(run.code, 2, "{at}");
            assert!(run.stdout.contains("[NOT_APPROVED]"), "{at}");
            assert_eq!(w.page(), BEFORE, "{at}");
            assert!(w.forum.lock().unwrap().accepted.is_empty(), "{at}");
        }
    }
}

/// Recompute both digests of the page's last stamp over its present text, as
/// anybody who can write the page can: neither uses a key.
fn restamp(page: &str) -> String {
    use vault_core::apply::{decision_stamps, PAGE_DIGEST_PLACEHOLDER};
    let stamp = decision_stamps(page).unwrap().pop().unwrap();
    let content = ontomark_digest(page);
    let page = page
        .replace(stamp.content_digest.as_deref().unwrap(), &content)
        .replace(
            stamp.page_digest.as_deref().unwrap(),
            PAGE_DIGEST_PLACEHOLDER,
        );
    let digest = vault_core::apply::page_digest(Some(&page));
    page.replace(PAGE_DIGEST_PLACEHOLDER, &digest)
}

fn ontomark_digest(page: &str) -> String {
    ontomark_parse::certification::content_digest(
        &ontomark_parse::Document::parse(page),
        "verified",
        None,
    )
    .unwrap()
}

/// Content edited by hand under a genuine decision, with the stamp's digests
/// recomputed, is INVALID when the prior page can be found, and never
/// VERIFIED when it cannot.
#[test]
fn verify_compares_the_page_with_the_change_that_was_signed() {
    // With the history; with one that begins later; and with none.
    for (history, code, label) in [
        ("whole", 0, "VERIFIED"),
        ("begun again", 12, "CONTENT UNPROVEN"),
        ("gone", 20, "HISTORY NOT READ"),
    ] {
        let w = World::new();
        let (case_id, request) = w.propose(AFTER);
        w.decide(HUMAN, &request, "approve");
        assert_eq!(w.apply(&case_id, false, &[]).code, 0);
        if history != "whole" {
            std::fs::remove_dir_all(w.repo.join(".git")).unwrap();
        }
        if history == "begun again" {
            w.commit();
        }
        let honest = w.verify(&[]);
        std::fs::write(
            w.page_path(),
            restamp(
                &w.page()
                    .replace("body\n", "invented claim\n")
                    .replace("0.55", "0.99"),
            ),
        )
        .unwrap();
        let edited = w.verify(&[]);
        if history == "whole" {
            assert!(
                honest.code == 0 && honest.stdout.contains(&format!("VERIFIED {PAGE}")),
                "{}",
                honest.stdout
            );
            assert_eq!(edited.code, 10, "{}{}", edited.stdout, edited.stderr);
            assert!(
                edited.stdout.contains(&format!("INVALID {PAGE}")),
                "{}",
                edited.stdout
            );
        } else {
            for run in [&honest, &edited] {
                assert!(
                    !run.stdout.contains(&format!("VERIFIED {PAGE}")),
                    "{}",
                    run.stdout
                );
                assert!(
                    run.stdout.contains(&format!("{label} {PAGE}")),
                    "{}",
                    run.stdout
                );
                assert_eq!(run.code, code, "{}", run.stdout);
            }
        }
    }
}

/// A second human approval superseding the first after the page was applied
/// leaves the page's decision standing: it is still an approval, and still in
/// a chain of approvals.
#[test]
fn a_later_approval_does_not_make_an_honest_page_invalid() {
    let w = World::new();
    w.commit();
    let (case_id, request) = w.propose(AFTER);
    let first = w.decide(HUMAN, &request, "approve");
    assert_eq!(w.apply(&case_id, false, &[]).code, 0);
    w.supersede(HUMAN, &first, "approve");
    let run = w.verify(&[]);
    assert!(
        run.code == 0 && run.stdout.contains(&format!("VERIFIED {PAGE}")),
        "{}{}",
        run.stdout,
        run.stderr
    );
}

/// Case 1 is written but its receipt is held; case 2 changes the same page;
/// case 1's receipt is still posted by the next run.
#[test]
fn a_second_change_does_not_strand_the_first_cases_receipt() {
    let w = World::new();
    w.commit();
    let (first, request) = w.propose(AFTER);
    let decision = w.decide(HUMAN, &request, "approve");
    let row = w.hold_receipt(&decision);
    assert_eq!(w.apply(&first, false, &[]).code, 5);
    w.commit();
    let (second, request) = w.propose(&w.page().replace("quality: 0.55", "quality: 0.65"));
    w.decide(HUMAN, &request, "approve");
    let run = w.apply(&second, false, &[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    w.forum
        .lock()
        .unwrap()
        .receipts
        .insert(decision.id.clone(), row);
    let run = w.apply(&first, false, &[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert_eq!(w.forum.lock().unwrap().applied_count(&decision.id), 1);
}

/// The page is written, its receipt held, and a human then rejects the case:
/// `applied` is never posted, and every run says a person is needed until the
/// change is taken out of the page.
#[test]
fn a_rejection_after_the_write_is_not_receipted_and_keeps_being_reported() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    let decision = w.decide(HUMAN, &request, "approve");
    let row = w.hold_receipt(&decision);
    assert_eq!(w.apply(&case_id, false, &[]).code, 5);
    w.forum
        .lock()
        .unwrap()
        .receipts
        .insert(decision.id.clone(), row);
    w.supersede(HUMAN, &decision, "reject");
    for n in 0..3 {
        let run = w.apply(&case_id, false, &[]);
        assert_ne!(run.code, 0, "run {n}: {}{}", run.stdout, run.stderr);
        assert!(
            run.stdout.contains("NEEDS A PERSON"),
            "run {n}: {}",
            run.stdout
        );
        assert_eq!(
            w.forum.lock().unwrap().applied_count(&decision.id),
            0,
            "run {n}"
        );
    }
    // Settled: a person put the page back.
    std::fs::write(w.page_path(), BEFORE).unwrap();
    let run = w.apply(&case_id, false, &[]);
    assert!(!run.stdout.contains("NEEDS A PERSON"), "{}", run.stdout);
    assert_eq!(w.forum.lock().unwrap().applied_count(&decision.id), 0);
}

/// `promote` and `demote` name their subject in the signed bytes; one that
/// names another subject, or none, changes nothing.
#[test]
fn a_decision_that_names_another_subject_is_refused() {
    for iri in ["urn:ngm:class:something-else", ""] {
        let w = World::new();
        let (case_id, request) = w.propose(AFTER);
        w.decide_on(HUMAN, &request, "promote", iri);
        let run = w.apply(&case_id, false, &[]);
        assert_eq!(run.code, 2, "{iri:?}: {}{}", run.stdout, run.stderr);
        assert!(run.stdout.contains("subject"), "{iri:?}: {}", run.stdout);
        assert_eq!(w.page(), BEFORE);
    }
}

/// `vault verify` names no private page unless asked: not in a reason, and not
/// when a page cannot be read; and one unreadable page is one INVALID row, not
/// the end of the check.
#[test]
fn verify_names_no_private_page_unless_asked() {
    let w = World::new();
    std::fs::write(
        w.page_path(),
        BEFORE.replace("public: true", "public: false"),
    )
    .unwrap();
    w.commit();
    let (case_id, request) = w.propose(&AFTER.replace("public: true", "public: false"));
    w.decide(HUMAN, &request, "approve");
    assert_eq!(w.apply(&case_id, false, &[]).code, 0);
    let dir = w.repo.join("knowledge");
    std::fs::rename(w.page_path(), dir.join("Moved Elsewhere.md")).unwrap();
    std::fs::write(
        dir.join("Twice Keyed.md"),
        "---\ntype: Class\ntype: Class\n---\nx\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("Not Text.md"),
        b"---\ntype: Class\n---\n\xff\xfe\n",
    )
    .unwrap();
    let names = [PAGE, "Moved Elsewhere", "Twice Keyed", "Not Text"];
    for json in [false, true] {
        let mut cmd = w.command();
        if json {
            cmd.arg("--json");
        }
        cmd.args([
            "verify",
            "--forum-api",
            &w.forum_url,
            "--relay",
            &w.relay_url,
        ]);
        let run = World::run(cmd);
        assert_eq!(run.code, 10, "{}{}", run.stdout, run.stderr);
        for name in names {
            assert!(
                !run.stdout.contains(name) && !run.stderr.contains(name),
                "{name}: {}{}",
                run.stdout,
                run.stderr
            );
        }
    }
    let run = w.verify(&[]);
    assert_eq!(
        run.stdout.matches("INVALID private:").count(),
        3,
        "{}",
        run.stdout
    );
    let asked = w.verify(&["--show-private"]);
    for name in names {
        assert!(asked.stdout.contains(name), "{name}: {}", asked.stdout);
    }
}

/// One run at a time writes a vault, whatever data directory each uses, and
/// also when the vault's directory is replaced meanwhile.
#[test]
fn a_vault_another_run_is_writing_is_left_alone() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    w.decide(HUMAN, &request, "approve");
    let vault = std::fs::File::open(&w.repo).unwrap();
    vault.try_lock().unwrap();
    let old = w.repo.parent().unwrap().join("old");
    std::fs::rename(w.repo.join("knowledge"), old).unwrap();
    std::fs::create_dir(w.repo.join("knowledge")).unwrap();
    std::fs::write(w.page_path(), BEFORE).unwrap();
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 1, "{}{}", run.stdout, run.stderr);
    assert!(run.stderr.contains("another vault apply"), "{}", run.stderr);
    assert_eq!(w.page(), BEFORE);
    // Not by closing it: a child that another test is starting may have a copy.
    vault.unlock().unwrap();
    assert_eq!(w.apply(&case_id, false, &[]).code, 0);
}

/// The page keeps its permissions.
#[test]
fn the_pages_permissions_are_kept() {
    use std::os::unix::fs::PermissionsExt as _;
    let w = World::new();
    std::fs::set_permissions(w.page_path(), std::fs::Permissions::from_mode(0o600)).unwrap();
    let (case_id, request) = w.propose(AFTER);
    w.decide(HUMAN, &request, "approve");
    assert_eq!(w.apply(&case_id, false, &[]).code, 0);
    assert_eq!(
        std::fs::metadata(w.page_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

/// Pages that say `stable` with no review stamp are counted, so a stamp taken
/// away does not pass in silence.
#[test]
fn verify_counts_stable_pages_with_no_stamp() {
    let w = World::new();
    std::fs::write(
        w.page_path(),
        BEFORE.replace("status: draft", "status: stable"),
    )
    .unwrap();
    let run = w.verify(&[]);
    assert_eq!(run.code, 15, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout
            .contains("1 page says `status: stable` with no review stamp"),
        "{}",
        run.stdout
    );
}

/// A page edited by hand after its last reviewed change cannot be changed
/// again: the signed diff would not show the edit. Refused when proposed, and
/// again when applied, whoever made the request.
#[test]
fn a_hand_edit_is_not_covered_by_the_next_signed_change() {
    let w = World::new();
    w.commit();
    w.change(AFTER);
    w.commit();
    let reviewed = w.page();
    let edited = reviewed.replace("body\n", "body\nan unreviewed line\n");
    std::fs::write(w.page_path(), &edited).unwrap();
    let after = edited.replace("quality: 0.55", "quality: 0.65");
    let staged = w.repo.parent().unwrap().join("staged.md");
    std::fs::write(&staged, &after).unwrap();
    let mut cmd = w.command();
    cmd.args([
        "propose",
        "--dry-run",
        "--level",
        "content",
        "--hypothesis",
        "quality again",
        "--diff",
    ])
    .arg(&staged)
    .arg(PAGE)
    .env("VAULT_NOSTR_SECRET", PROPOSER);
    let run = World::run(cmd);
    assert_eq!(run.code, 1, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("EDITED_AFTER_REVIEW"), "{}", run.stdout);

    // A request signed all the same.
    let at = edited.lines().position(|l| l == "quality: 0.55").unwrap() + 1;
    let diff = format!(
        "--- a/{PAGE}\n+++ b/{PAGE}\n@@ -{at},1 +{at},1 @@\n-quality: 0.55\n+quality: 0.65\n"
    );
    let p = vault_core::proposal::PatchProposal::new(
        vault_core::proposal::Level::Content,
        IRI,
        PAGE,
        "h",
        diff,
        vec![],
        "process:vault/1.0",
        "g",
    )
    .with_base(vault_core::apply::page_digest(Some(&edited)));
    let case_id = vault_core::apply::case_id_for(&p);
    let request = sign(
        PROPOSER,
        31402,
        vec![tag(&["d", &case_id])],
        serde_json::to_string(&p).unwrap(),
        now() - 10,
    );
    w.relay.lock().unwrap().events.push(request.clone());
    w.forum.lock().unwrap().raise(&request);
    w.decide(HUMAN, &request, "approve");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[EDITED_AFTER_REVIEW]"),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), edited);

    // Put back as it was reviewed, the page takes the change.
    std::fs::write(w.page_path(), &reviewed).unwrap();
    w.change(&reviewed.replace("quality: 0.55", "quality: 0.65"));
}

/// A second change to a page is not written over a change whose decision has
/// been overturned, nor while the forum has not settled whether it was; one
/// that takes the overturned change out is written.
#[test]
fn a_change_is_not_written_over_an_overturned_one() {
    let w = World::new();
    w.commit();
    let (_, _, first) = w.change(AFTER);
    w.commit();
    let (second, request) = w.propose(&w.page().replace("body\n", "a better body\n"));
    w.decide(HUMAN, &request, "approve");
    let page = w.page();
    // On the relay only: the API is behind it.
    let rejection = World::superseding(HUMAN, &first, "reject");
    w.relay.lock().unwrap().events.push(rejection.clone());
    let run = w.apply(&second, false, &[]);
    assert_eq!(run.code, 3, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[not-yet-consistent]"),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), page);
    w.forum.lock().unwrap().project(&rejection);
    let run = w.apply(&second, false, &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[OVERTURNED_BENEATH]"),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), page);
    w.change(&page.replace("quality: 0.55", "quality: 0.35"));
}

/// Part of an overturned change left in the page is still that change, though
/// its stamp is gone and one of its lines was altered.
#[test]
fn an_overturned_change_partly_left_in_the_page_is_reported() {
    let w = World::new();
    let (case_id, request) =
        w.propose(&BEFORE.replace("body\n", "body\nfirst claim\nsecond claim\nthird claim\n"));
    let decision = w.decide(HUMAN, &request, "approve");
    let row = w.hold_receipt(&decision);
    assert_eq!(w.apply(&case_id, false, &[]).code, 5);
    w.forum
        .lock()
        .unwrap()
        .receipts
        .insert(decision.id.clone(), row);
    w.supersede(HUMAN, &decision, "reject");
    let page = w.page();
    let (at, end) = (
        page.find("verified:\n").unwrap(),
        page.find("---\nbody").unwrap(),
    );
    let left = format!("{}{}", &page[..at], &page[end..]).replace("second claim", "another claim");
    std::fs::write(w.page_path(), left).unwrap();
    for n in 0..2 {
        let run = w.apply(&case_id, false, &[]);
        assert_eq!(run.code, 2, "run {n}: {}{}", run.stdout, run.stderr);
        assert!(
            run.stdout.contains("[WRITTEN_NOT_IN_FORCE]"),
            "run {n}: {}",
            run.stdout
        );
    }
    std::fs::write(w.page_path(), BEFORE).unwrap();
    let run = w.apply(&case_id, false, &[]);
    assert!(run.stdout.contains("[TAKEN_OUT]"), "{}", run.stdout);
}

/// A case already receipted is asked of the forum again when it is run again.
#[test]
fn a_receipted_case_overturned_since_needs_a_person() {
    let w = World::new();
    let (case_id, _, decision) = w.change(AFTER);
    assert_eq!(w.apply(&case_id, false, &[]).code, 0);
    w.supersede(HUMAN, &decision, "reject");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 4, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("NEEDS A PERSON"), "{}", run.stdout);
}

/// A page put back to an earlier applied version says a later change to it
/// stands, until that change is overturned.
#[test]
fn a_page_put_back_to_an_earlier_version_is_superseded() {
    let w = World::new();
    w.commit();
    w.change(AFTER);
    let first = w.page();
    w.commit();
    let (_, _, decision) = w.change(&first.replace("quality: 0.55", "quality: 0.65"));
    w.commit();
    assert_eq!(w.verify(&[]).code, 0);
    std::fs::write(w.page_path(), &first).unwrap();
    let run = w.verify(&[]);
    assert_eq!(run.code, 11, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains(&format!("SUPERSEDED {PAGE}")) && run.stdout.contains(&decision.id),
        "{}",
        run.stdout
    );
    w.supersede(HUMAN, &decision, "reject");
    let run = w.verify(&[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
}

/// What a script can act on: each condition `vault verify` ends in has a code
/// of its own.
#[test]
fn verify_exit_codes_through_the_binary() {
    let w = World::new();
    assert_eq!(w.verify(&[]).code, 16, "nothing to check");
    assert_eq!(w.verify(&["No Such Page"]).code, 2);
    w.commit();
    w.change(AFTER);
    w.commit();
    assert_eq!(w.verify(&[]).code, 0);
    // A shallow clone does not hold the page the change was made to.
    let shallow = w.repo.parent().unwrap().join("shallow");
    let out = Command::new("git")
        .args(["clone", "-q", "--depth", "1"])
        .arg(format!("file://{}", w.repo.display()))
        .arg(&shallow)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut cmd = w.command_in(&shallow);
    cmd.args([
        "verify",
        "--forum-api",
        &w.forum_url,
        "--relay",
        &w.relay_url,
    ]);
    let run = World::run(cmd);
    assert_eq!(run.code, 13, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("shallow clone"), "{}", run.stdout);
    // The forum does not answer: nothing is said of the page.
    w.forum.lock().unwrap().down = true;
    let run = w.verify(&[]);
    assert_eq!(run.code, 3, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains(&format!("NOT CHECKED {PAGE}")),
        "{}",
        run.stdout
    );
}

/// A tab after a key's colon is the author's, and stays.
#[test]
fn a_page_with_a_tab_after_a_colon_is_changed_in_place() {
    let w = World::new();
    let tabbed = |text: &str| {
        text.replace("type: ", "type:\t")
            .replace("status: ", "status:\t")
    };
    std::fs::write(w.page_path(), tabbed(BEFORE)).unwrap();
    w.commit();
    w.change(&tabbed(AFTER));
    let page = w.page();
    assert!(
        page.starts_with("---\ntype:\tClass\n")
            && page.contains("status:\tstable\nquality: 0.55\n"),
        "{page}"
    );
    let run = w.verify(&[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
}

/// The signed bytes state one subject, as one string, and it is the
/// proposal's: for `approve` too when it names one, and for a decision that
/// supersedes another.
#[test]
fn the_signed_subject_is_read_one_way_only() {
    let other = "urn:ngm:class:something-else";
    for content in [
        format!(
            r#"{{"action":"promote","iri":"{other}","iri":"{IRI}","reasoning":"Checked against the source."}}"#
        ),
        format!(
            r#"{{"action":"approve","iri":["{IRI}"],"reasoning":"Checked against the source."}}"#
        ),
        format!(
            r#"{{"action":"approve","iri":"{other}","reasoning":"Checked against the source."}}"#
        ),
        format!(
            r#"{{"action":"promote","iri":" {IRI}","reasoning":"Checked against the source."}}"#
        ),
        format!(
            r#"{{"action":"reject","action":"promote","iri":"{IRI}","reasoning":"Checked against the source."}}"#
        ),
    ] {
        let w = World::new();
        let (case_id, request) = w.propose(AFTER);
        w.decide_with(&request, &content);
        let run = w.apply(&case_id, false, &[]);
        assert_eq!(run.code, 2, "{content}: {}{}", run.stdout, run.stderr);
        assert_eq!(w.page(), BEFORE, "{content}");
    }
    // `approve` naming this subject, then a `promote` superseding it that
    // names none.
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    let first = w.decide_with(
        &request,
        &format!(
            r#"{{"action":"approve","iri":"{IRI}","reasoning":"Checked against the source."}}"#
        ),
    );
    w.supersede(HUMAN, &first, "promote");
    let run = w.apply(&case_id, false, &[]);
    assert_ne!(run.code, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("names no subject"), "{}", run.stdout);
    assert_eq!(w.page(), BEFORE);
}

/// A case written but not receipted is receipted under a later change only
/// when that change was made to the page this applier wrote.
#[test]
fn a_later_change_made_to_another_page_does_not_carry_the_receipt() {
    let w = World::new();
    w.commit();
    let (first, request) = w.propose(AFTER);
    let decision = w.decide(HUMAN, &request, "approve");
    let row = w.hold_receipt(&decision);
    assert_eq!(w.apply(&first, false, &[]).code, 5);
    w.commit();
    let base = vault_core::apply::page_digest(Some(&w.page()));
    w.change(&w.page().replace("quality: 0.55", "quality: 0.65"));
    let honest = w.page();
    assert!(honest.contains(&base), "{honest}");
    let other = vault_core::apply::page_digest(Some("another page"));
    std::fs::write(w.page_path(), restamp(&honest.replace(&base, &other))).unwrap();
    w.forum
        .lock()
        .unwrap()
        .receipts
        .insert(decision.id.clone(), row);
    let run = w.apply(&first, false, &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("[PAGE_CHANGED]"), "{}", run.stdout);
    assert_eq!(w.forum.lock().unwrap().applied_count(&decision.id), 0);
    std::fs::write(w.page_path(), &honest).unwrap();
    assert_eq!(w.apply(&first, false, &[]).code, 0);
}

/// `vault apply <case>` stopped at the fault point `at` (debug builds).
fn stopped_at(w: &World, case_id: &str, at: &str) {
    let mut cmd = w.command();
    cmd.arg("apply")
        .arg(case_id)
        .arg("--data-dir")
        .arg(&w.data)
        .args(["--forum-api", &w.forum_url, "--relay", &w.relay_url])
        .env("VAULT_NOSTR_SECRET", PROPOSER)
        .env("VAULT_APPLY_FAULT", at);
    let run = World::run(cmd);
    assert_eq!(
        run.code, -1,
        "{at}: not stopped: {}{}",
        run.stdout, run.stderr
    );
}

/// A case whose approval is recorded and that the forum then cannot confirm keeps the reason
/// in the data folder: with the origin of the forum, and no more of its address.
#[test]
#[cfg(debug_assertions)]
fn the_data_folder_keeps_only_the_origin_of_the_forum() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    w.decide(HUMAN, &request, "approve");
    // Stopped after the approval is recorded and before the page is written.
    stopped_at(&w, &case_id, "intent-noted");
    let with_password = |url: &str| url.replace("://", "://made-up-user:made-up-pass@");
    let relay = format!(
        "{}/made-up-path?key=made-up-key",
        with_password(&w.relay_url)
    );
    let elsewhere = serve_answer(
        "302 Found",
        "Location: https://made-up-user:made-up-pass@else.example/?key=made-up-key\r\n",
        0,
    );
    let cases = [
        (
            "http://made-up-user:made-up-pass@127.0.0.1:9/made-up-path".to_owned(),
            "GET http://127.0.0.1:9: ",
        ),
        (with_password(&elsewhere), "https://else.example"),
        (
            "http://made-up-user:made-up-pass@forum.example/made-up-path".to_owned(),
            "http://forum.example",
        ),
    ];
    for (forum, expected) in &cases {
        let mut cmd = w.command();
        cmd.args(["apply", &case_id])
            .env("VAULT_RELAY_URL", &relay)
            .env("FORUM_API_URL", forum)
            .env("VAULT_APPLY_DATA_DIR", &w.data)
            .env("VAULT_NOSTR_SECRET", PROPOSER);
        let run = World::run(cmd);
        assert_eq!(run.code, 3, "{}{}", run.stdout, run.stderr);
        let mut kept = String::new();
        for file in std::fs::read_dir(&w.data).unwrap().flatten() {
            if file.file_type().unwrap().is_file() {
                kept += &String::from_utf8_lossy(&std::fs::read(file.path()).unwrap());
            }
        }
        assert!(kept.contains("forum_unconfirmed: ["), "no reason is kept");
        for part in [
            "made-up-user",
            "made-up-pass",
            "made-up-key",
            "made-up-path",
        ] {
            assert!(!kept.contains(part), "{part} is in the data folder");
        }
        assert!(
            kept.contains(expected),
            "{expected} is not in the data folder"
        );
    }
    assert_eq!(w.apply(&case_id, false, &[]).code, 0);
}

/// A relay that closes a read and repeats its path as it does. The page cannot be checked
/// then, so `propose --whole-page` signs nothing, and what it prints names the setting.
#[test]
fn the_relays_words_do_not_get_into_a_signed_proposal() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    w.decide(HUMAN, &request, "approve");
    assert_eq!(w.apply(&case_id, false, &[]).code, 0);
    w.commit();
    let staged = w.repo.parent().unwrap().join("staged.md");
    std::fs::write(&staged, w.page().replace("0.55", "0.56")).unwrap();
    w.relay.lock().unwrap().closes_reads = Some("blocked: not at /made-up-path".to_owned());
    let before = w.relay.lock().unwrap().events.len();
    let mut cmd = w.command();
    cmd.args(["propose", "--whole-page", "--hypothesis", "h", "--diff"])
        .arg(&staged)
        .arg(PAGE)
        .env("VAULT_RELAY_URL", format!("{}/made-up-path", w.relay_url))
        .env("FORUM_API_URL", &w.forum_url)
        .env("VAULT_NOSTR_SECRET", PROPOSER);
    let said = World::run(cmd);
    assert_ne!(said.code, 0, "{}{}", said.stdout, said.stderr);
    assert!(
        said.stderr
            .contains("the relay closed the read: blocked: the words repeat"),
        "{}",
        said.stderr
    );
    for text in [&said.stdout, &said.stderr] {
        assert!(!text.contains("made-up"), "{text}");
    }
    assert_eq!(w.relay.lock().unwrap().events.len(), before);
}

/// A run killed at each step from noting what it will write to its last
/// receipt: the next run finishes it, with one stamp, one receipt of each
/// stage and no file left.
#[test]
#[cfg(debug_assertions)]
fn a_run_killed_at_any_step_is_finished_by_the_next() {
    for (at, written) in [
        ("intent-noted", false),
        ("exchanged", true),
        ("written", true),
        ("recorded", true),
        ("consumer-received", true),
        ("applied", true),
    ] {
        let w = World::new();
        w.commit();
        let (case_id, request) = w.propose(AFTER);
        let decision = w.decide(HUMAN, &request, "approve");
        stopped_at(&w, &case_id, at);
        assert_eq!(w.page() != BEFORE, written, "{at}");
        let run = w.apply(&case_id, false, &[]);
        assert_eq!(run.code, 0, "{at}: {}{}", run.stdout, run.stderr);
        assert_eq!(
            w.page().matches(&decision.id).count(),
            1,
            "{at}: {}",
            w.page()
        );
        assert!(w.others().is_empty(), "{at}: {:?}", w.others());
        let accepted: Vec<String> = w
            .forum
            .lock()
            .unwrap()
            .accepted
            .iter()
            .map(|(_, stage, _)| stage.clone())
            .collect();
        assert_eq!(accepted, ["consumer-received", "applied"], "{at}");
        assert_eq!(w.verify(&[]).code, 0, "{at}");
    }
}

/// An editor's save that the exchange took out of the page, in a run killed
/// before it could put it back, is kept and reported.
#[test]
#[cfg(debug_assertions)]
fn a_save_taken_out_by_a_killed_run_is_kept() {
    let w = World::new();
    let (case_id, request) = w.propose(AFTER);
    w.decide(HUMAN, &request, "approve");
    stopped_at(&w, &case_id, "exchanged");
    let [left] = &w.others()[..] else {
        panic!("{:?}", w.others())
    };
    assert_eq!(std::fs::read_to_string(left).unwrap(), BEFORE);
    // What the file would hold had the save come just before the exchange.
    std::fs::write(left, "an editor's save\n").unwrap();
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 4, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("NEEDS A PERSON"), "{}", run.stdout);
    let [kept] = &w.others()[..] else {
        panic!("{:?}", w.others())
    };
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "an editor's save\n");
    assert!(
        run.stdout.contains(&kept.display().to_string()),
        "{}",
        run.stdout
    );
}

/// `text`, a page of this file, with a body long enough that a diff of its
/// header shows neither its end nor, once it is reviewed, all of its stamps.
fn long(text: &str) -> String {
    let lines: String = (1..=20).map(|n| format!("paragraph {n}\n")).collect();
    text.replace("body\n", &lines)
}

/// The page without its `verified` entries.
fn unstamped(page: &str) -> String {
    let at = page.find("verified:\n").unwrap();
    let end = at + page[at..].find("\n---\n").unwrap() + 1;
    format!("{}{}", &page[..at], &page[end..])
}

/// A hand edit to a reviewed page cannot be carried under the next signed
/// change, whatever was done to the page's stamps meanwhile: the whole check
/// is made before anything is written. A signer shown the whole page may
/// approve it.
#[test]
fn a_hand_edit_is_found_whatever_was_done_to_the_stamps() {
    type Hide = fn(&str) -> String;
    let ways: [(&str, Hide); 4] = [
        ("digests recomputed", |t| restamp(t)),
        ("stamps removed", |t| unstamped(t)),
        ("stamps removed, a draft again", |t| {
            unstamped(t).replace("status: stable", "status: draft")
        }),
        ("the key renamed", |t| {
            t.replace("  decision: ", "  decided: ")
        }),
    ];
    for (way, hide) in ways {
        for committed in [true, false] {
            let at = format!("{way}, committed: {committed}");
            let code = if committed {
                "[PAGE_NOT_VERIFIED]"
            } else {
                "[PAGE_NOT_COMMITTED]"
            };
            let w = World::new();
            std::fs::write(w.page_path(), long(BEFORE)).unwrap();
            w.commit();
            w.change(&long(AFTER));
            w.commit();
            let edited = hide(&w.page().replace("paragraph 20\n", "an invented claim\n"));
            std::fs::write(w.page_path(), &edited).unwrap();
            if committed {
                w.commit();
            }
            let after = edited.replace("quality: 0.55", "quality: 0.65");
            let (_, run) = w.try_change(&after, &[]);
            assert_eq!(run.code, 2, "{at}: {}{}", run.stdout, run.stderr);
            assert!(run.stdout.contains(code), "{at}: {}", run.stdout);
            assert_eq!(w.page(), edited, "{at}");
            assert_ne!(w.verify(&[]).code, 0, "{at}");
        }
    }
}

/// The same, for a reviewed page that was never committed: this applier's own
/// record says that it was reviewed, its receipt posted or not.
#[test]
fn a_reviewed_page_never_committed_is_still_known_to_its_applier() {
    for receipted in [true, false] {
        let w = World::new();
        std::fs::write(w.page_path(), long(BEFORE)).unwrap();
        w.commit();
        let (case_id, request) = w.propose(&long(AFTER));
        let decision = w.decide(HUMAN, &request, "approve");
        if !receipted {
            w.hold_receipt(&decision);
        }
        let code = if receipted { 0 } else { 5 };
        assert_eq!(w.apply(&case_id, false, &[]).code, code);
        std::fs::write(
            w.page_path(),
            unstamped(&w.page()).replace("paragraph 20\n", "an invented claim\n"),
        )
        .unwrap();
        w.commit();
        let (_, run) = w.try_change(&w.page().replace("quality: 0.55", "quality: 0.65"), &[]);
        assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
        assert!(run.stdout.contains("[PAGE_NOT_VERIFIED]"), "{}", run.stdout);
    }
}

/// A page that cannot be verified takes a change whose diff shows the whole of
/// it, and is verified again from there.
#[test]
fn a_page_that_cannot_be_verified_takes_a_change_that_shows_all_of_it() {
    let w = World::new();
    std::fs::write(w.page_path(), long(BEFORE)).unwrap();
    w.commit();
    w.change(&long(AFTER));
    w.commit();
    // The review signed next is dated by the second.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let edited = unstamped(&w.page()).replace("paragraph 20\n", "an invented claim\n");
    std::fs::write(w.page_path(), &edited).unwrap();
    w.commit();
    assert_eq!(w.verify(&[]).code, 11);
    let after = edited.replace("quality: 0.55", "quality: 0.65");
    // Its signer has to be told; the diff shows the edit as any other line.
    let (_, run) = w.try_change(&after, &["--whole-page"]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("[NOT_TOLD]"), "{}", run.stdout);
    let mut silent = w.last_proposal();
    silent.page_check = None;
    let run = w.try_by_hand(silent);
    assert!(run.stdout.contains("[NOT_TOLD]"), "{}", run.stdout);
    assert_eq!(w.page(), edited);
    // Nor may the check be there and leave out, or change, what it found.
    let staged = w.repo.parent().unwrap().join("staged.md");
    let asked = ["--whole-page", "--forum-api", &w.forum_url];
    let files = ["--diff", staged.to_str().unwrap()];
    w.propose_level("content", &[&files[..], &asked].concat());
    let honest = w.last_proposal();
    let lies: [fn(&mut vault_core::proposal::PageCheck); 5] = [
        |c| c.changed_since.clear(),
        |c| c.changed_since.retain(|l| !l.starts_with('+')),
        |c| c.compared_with = "nothing".into(),
        |c| c.verdict = "VERIFIED".into(),
        |c| c.decisions_not_on_the_page.clear(),
    ];
    for (n, lie) in lies.iter().enumerate() {
        let mut p = honest.clone();
        lie(p.page_check.as_mut().unwrap());
        let run = w.try_by_hand(p);
        assert_eq!(run.code, 2, "{n}: {}{}", run.stdout, run.stderr);
        assert!(run.stdout.contains("[NOT_TOLD]"), "{n}: {}", run.stdout);
    }
    assert_eq!(w.page(), edited);
    let (_, run) = w.try_whole(&after);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    let told = w.last_proposal().page_check.unwrap();
    assert_eq!(told.verdict, "SUPERSEDED");
    assert_eq!(told.decisions_not_on_the_page.len(), 1);
    assert!(told
        .compared_with
        .contains(&told.decisions_not_on_the_page[0]));
    for line in ["-paragraph 20", "+an invented claim"] {
        assert!(told.changed_since.iter().any(|l| l == line), "{told:?}");
    }
    w.commit();
    let run = w.verify(&[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    w.change(&w.page().replace("quality: 0.65", "quality: 0.75"));
    assert_eq!(w.verify(&[]).code, 0);
}

/// A page nobody has reviewed may be written over, but its signer may not be
/// told that it is verified.
#[test]
fn a_page_nobody_reviewed_is_not_called_verified_to_its_signer() {
    let w = World::new();
    w.commit();
    let staged = w.repo.parent().unwrap().join("staged.md");
    std::fs::write(&staged, AFTER).unwrap();
    let files = ["--diff", staged.to_str().unwrap()];
    let asked = ["--whole-page", "--forum-api", &w.forum_url];
    w.propose_level("content", &[&files[..], &asked].concat());
    let mut p = w.last_proposal();
    let check = p.page_check.as_mut().unwrap();
    assert_eq!(check.verdict, "NOT REVIEWED");
    check.verdict = "VERIFIED".into();
    let run = w.try_by_hand(p);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("[NOT_TOLD]"), "{}", run.stdout);
    assert_eq!(w.page(), BEFORE);
    assert_eq!(w.try_whole(AFTER).1.code, 0);
}

/// `git log` obeys settings of the reader and of the repository. With
/// `log.follow` a page renamed into place hid the reviews of the page it
/// replaced, and a change was written over them.
#[test]
fn a_git_setting_does_not_hide_a_signed_change() {
    let w = World::new();
    std::fs::write(w.page_path(), long(BEFORE)).unwrap();
    w.commit();
    w.change(&long(AFTER));
    w.commit();
    let other = w.page_path().with_file_name("Another Name.md");
    std::fs::remove_file(w.page_path()).unwrap();
    std::fs::write(&other, long(BEFORE)).unwrap();
    w.commit();
    std::fs::rename(&other, w.page_path()).unwrap();
    w.commit();
    for follow in [false, true] {
        if follow {
            use std::io::Write as _;
            let config = w.repo.join(".git/config");
            let mut config = std::fs::File::options().append(true).open(config).unwrap();
            writeln!(config, "[log]\n\tfollow = true\n\tshowSignature = true").unwrap();
        }
        assert_eq!(w.verify(&[]).code, 11, "{follow}");
        assert_eq!(w.verify(&[PAGE]).code, 11, "{follow}");
        let quality = if follow { "0.75" } else { "0.65" };
        let after = w
            .page()
            .replace("quality: 0.35", &format!("quality: {quality}"));
        assert_ne!(after, w.page());
        let (_, run) = w.try_change(&after, &[]);
        assert_eq!(run.code, 2, "{follow}: {}{}", run.stdout, run.stderr);
        assert!(run.stdout.contains("[PAGE_NOT_VERIFIED]"), "{}", run.stdout);
    }
}

/// Every case that noted what it was about to write counts, whatever its run
/// went on to record: here the run was killed with the page written, and the
/// case was then rejected.
#[test]
#[cfg(debug_assertions)]
fn a_change_a_killed_run_wrote_and_a_person_rejected_is_not_built_on() {
    for at in ["exchanged", "written"] {
        let w = World::new();
        w.commit();
        let (first, request) = w.propose(AFTER);
        let decision = w.decide(HUMAN, &request, "approve");
        stopped_at(&w, &first, at);
        w.supersede(HUMAN, &decision, "reject");
        w.commit();
        let page = w.page();
        let (_, run) = w.try_change(&page.replace("body\n", "a better body\n"), &[]);
        assert_eq!(run.code, 2, "{at}: {}{}", run.stdout, run.stderr);
        assert!(
            run.stdout.contains("[OVERTURNED_BENEATH]"),
            "{at}: {}",
            run.stdout
        );
        assert!(
            run.stdout.contains(&format!("NEEDS A PERSON {first}")),
            "{at}: {}",
            run.stdout
        );
        assert_eq!(w.page(), page, "{at}");
    }
}

/// A page written whose receipt is still outstanding, and whose decision has
/// been overturned since, is not built on.
#[test]
fn a_change_is_not_written_over_an_unreceipted_overturned_one() {
    let w = World::new();
    w.commit();
    let (first, request) = w.propose(AFTER);
    let decision = w.decide(HUMAN, &request, "approve");
    w.hold_receipt(&decision);
    assert_eq!(w.apply(&first, false, &[]).code, 5);
    w.supersede(HUMAN, &decision, "reject");
    w.commit();
    let page = w.page();
    let (_, run) = w.try_change(&page.replace("body\n", "a better body\n"), &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    let why = format!("keeps the change of case {first}, which was overturned");
    assert!(
        run.stdout.contains("[OVERTURNED_BENEATH]") && run.stdout.contains(&why),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), page);
}

/// A reviewed page, and a demoted one, put back to the draft it was before
/// carries no stamp at all; git history still says that it was reviewed.
#[test]
fn a_page_put_back_to_its_draft_is_found_in_history() {
    for demotion in [false, true] {
        let w = World::new();
        w.commit();
        let (case_id, request) = if demotion {
            w.propose_demotion()
        } else {
            w.propose(AFTER)
        };
        let decision = w.decide(HUMAN, &request, "approve");
        assert_eq!(w.apply(&case_id, false, &[]).code, 0);
        w.commit();
        std::fs::write(w.page_path(), BEFORE).unwrap();
        let run = w.verify(&[]);
        assert_eq!(
            run.code, 11,
            "demotion={demotion}: {}{}",
            run.stdout, run.stderr
        );
        assert!(run.stdout.contains(&decision.id), "{}", run.stdout);
        let mut cmd = w.command();
        cmd.arg("verify");
        let offline = World::run(cmd);
        assert_eq!(
            offline.code, 14,
            "demotion={demotion}: {}{}",
            offline.stdout, offline.stderr
        );
        // Overturned, it is a draft nobody has reviewed.
        w.supersede(HUMAN, &decision, "reject");
        assert_eq!(w.verify(&[PAGE]).code, 19, "demotion={demotion}");
    }
}

/// A page put back to an earlier reviewed version takes no further change: the
/// later correction would be lost under the new stamp. Proposing says so.
#[test]
fn a_page_put_back_to_an_earlier_version_takes_no_change() {
    let w = World::new();
    w.commit();
    w.change(AFTER);
    let first = w.page();
    w.commit();
    let (_, _, later) = w.change(&first.replace("quality: 0.55", "quality: 0.65"));
    w.commit();
    std::fs::write(w.page_path(), &first).unwrap();
    w.commit();
    let after = first.replace("quality: 0.55", "quality: 0.75");
    let (_, run) = w.try_change(&after, &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[PAGE_NOT_VERIFIED]") && run.stdout.contains(&later.id),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), first);
    let staged = w.repo.parent().unwrap().join("staged.md");
    let mut cmd = w.command();
    cmd.args(["propose", "--dry-run", "--diff"])
        .arg(&staged)
        .arg(PAGE)
        .env("VAULT_NOSTR_SECRET", PROPOSER);
    let run = World::run(cmd);
    assert!(
        run.stderr.contains("WARNING") && run.stderr.contains(&later.id),
        "{}",
        run.stderr
    );
}

/// What says nothing against the page has a code of its own: a roster that is
/// missing, or does not list who signed (17), signed events that are not held
/// (18), and a page named that nobody has reviewed (19).
#[test]
fn verify_tells_what_is_missing_from_what_is_wrong() {
    let w = World::new();
    w.commit();
    let named = w.verify(&[PAGE]);
    assert_eq!(named.code, 19, "{}{}", named.stdout, named.stderr);
    assert!(
        named.stdout.contains(&format!("NOT REVIEWED {PAGE}")),
        "{}",
        named.stdout
    );
    w.change(AFTER);
    w.commit();
    let empty = w.repo.parent().unwrap().join("no-events");
    std::fs::create_dir(&empty).unwrap();
    let mut cmd = w.command();
    cmd.arg("verify").arg("--events").arg(&empty);
    let run = World::run(cmd);
    assert_eq!(run.code, 18, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains(&format!("EVENTS MISSING {PAGE}")),
        "{}",
        run.stdout
    );
    // The approver has left the forum's list.
    let mut cmd = w.command();
    cmd.env(
        "VISIONCLAW_DECISION_APPROVERS",
        format!("{}:custodial", pk(CUSTODIAN)),
    )
    .args([
        "verify",
        "--forum-api",
        &w.forum_url,
        "--relay",
        &w.relay_url,
    ]);
    let run = World::run(cmd);
    assert_eq!(run.code, 17, "{}{}", run.stdout, run.stderr);
    std::fs::remove_file(w.repo.join("ontology/attribution.yaml")).unwrap();
    let run = w.verify(&[]);
    assert_eq!(run.code, 17, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("roster"), "{}", run.stdout);
    let edited = restamp(&w.page().replace("body\n", "an invented claim\n"));
    std::fs::write(w.page_path(), edited).unwrap();
    assert_eq!(
        w.verify(&[]).code,
        10,
        "an edit is found without the roster"
    );
}

/// `status` is read as the vault reads it, in any letter case.
#[test]
fn verify_counts_stable_in_any_letter_case() {
    let w = World::new();
    std::fs::write(
        w.page_path(),
        BEFORE.replace("status: draft", "status: Stable"),
    )
    .unwrap();
    let run = w.verify(&[]);
    assert_eq!(run.code, 15, "{}{}", run.stdout, run.stderr);
}

/// A diff that writes a review stamp of its own is not proposed, nor applied
/// when it was signed all the same.
#[test]
fn a_diff_that_writes_a_review_is_refused() {
    let w = World::new();
    w.commit();
    let made_up = format!(
        "verified:\n- by: did:nostr:{}\n  at: 2026-01-01T00:00:00Z\n---\nbody\n",
        pk(HUMAN)
    );
    let after = AFTER.replace("---\nbody\n", &made_up);
    let staged = w.repo.parent().unwrap().join("staged.md");
    std::fs::write(&staged, &after).unwrap();
    let mut cmd = w.command();
    cmd.args(["propose", "--dry-run", "--diff"])
        .arg(&staged)
        .arg(PAGE)
        .env("VAULT_NOSTR_SECRET", PROPOSER);
    let run = World::run(cmd);
    assert_eq!(run.code, 1, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("REVIEW_STAMP_CHANGED"),
        "{}",
        run.stdout
    );

    let diff = format!(
        "--- a/{PAGE}\n+++ b/{PAGE}\n@@ -6,1 +6,4 @@\n-quality: 0.35\n+quality: 0.55\n+verified:\n+- by: did:nostr:{}\n+  at: 2026-01-01T00:00:00Z\n",
        pk(HUMAN)
    );
    let p = vault_core::proposal::PatchProposal::new(
        vault_core::proposal::Level::Content,
        IRI,
        PAGE,
        "h",
        diff,
        vec![],
        "process:vault/1.0",
        "g",
    )
    .with_base(vault_core::apply::page_digest(Some(BEFORE)));
    let case_id = vault_core::apply::case_id_for(&p);
    let request = sign(
        PROPOSER,
        31402,
        vec![tag(&["d", &case_id])],
        serde_json::to_string(&p).unwrap(),
        now() - 10,
    );
    w.relay.lock().unwrap().events.push(request.clone());
    w.forum.lock().unwrap().raise(&request);
    w.decide(HUMAN, &request, "approve");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[REVIEW_STAMP_CHANGED]"),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), BEFORE);
}

/// What the check before writing lets through though it does not say
/// `VERIFIED`: a page with an old review that cites no decision, a page
/// whose earlier signer has left the corpus roster, and, on a development
/// vault that names the exception, a page no person signed for.
#[test]
fn a_page_that_is_not_wrong_takes_the_next_change() {
    let start = |text: &str| {
        let w = World::new();
        std::fs::write(w.page_path(), text).unwrap();
        w.commit();
        w
    };
    let hand = format!(
        "status: stable\nverified:\n- by: did:nostr:{}\n  at: 2026-01-01T00:00:00Z\n",
        pk(HUMAN)
    );
    let w = start(&long(BEFORE).replace("status: draft\n", &hand));
    assert_eq!(w.verify(&[]).code, 10, "no decision says who reviewed it");
    let (_, run) = w.try_change(&w.page().replace("paragraph 20\n", "a claim\n"), &[]);
    assert_eq!(run.code, 0, "an old review: {}{}", run.stdout, run.stderr);

    // Another person's key takes over from the first's.
    let successor = "2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b";
    let w = start(&long(BEFORE));
    w.change(&long(AFTER));
    let roster = format!(
        "principals:\n  - did: did:nostr:{}\n    label: successor\n    kind: human\n",
        pk(successor)
    );
    std::fs::write(w.repo.join("ontology/attribution.yaml"), roster).unwrap();
    w.commit();
    let approvers = format!("{},{}", pk(HUMAN), pk(successor));
    let run_with = |args: &[&str]| {
        let mut cmd = w.command();
        cmd.env("VISIONCLAW_DECISION_APPROVERS", &approvers)
            .env("VAULT_NOSTR_SECRET", PROPOSER);
        cmd.args(args)
            .args(["--forum-api", &w.forum_url, "--relay", &w.relay_url]);
        World::run(cmd)
    };
    assert_eq!(run_with(&["verify"]).code, 17);
    let (case_id, request) = w.propose(&w.page().replace("quality: 0.55", "quality: 0.65"));
    w.decide(successor, &request, "approve");
    let data = w.data.to_str().unwrap();
    let run = run_with(&["apply", &case_id, "--data-dir", data]);
    assert_eq!(
        run.code, 0,
        "a signer who left: {}{}",
        run.stdout, run.stderr
    );
    let run = run_with(&["verify"]);
    assert_eq!(run.code, 17, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("does not list its decider"),
        "{}",
        run.stdout
    );

    let w = start(&long(BEFORE));
    for (from, to) in [("0.35", "0.55"), ("0.55", "0.65")] {
        let (case_id, request) = w.propose(&w.page().replace(from, to));
        w.decide(CUSTODIAN, &request, "approve");
        let run = w.apply(&case_id, false, &["--allow-no-human-signer"]);
        assert_eq!(
            run.code, 0,
            "no human signer, {to}: {}{}",
            run.stdout, run.stderr
        );
        w.commit();
    }
}

/// A page put back to an earlier version never keeps the earlier version's
/// verdict: with the later change's version lost to git, a shallow clone, no
/// git, or git pointed elsewhere, nobody is told `VERIFIED` or "never reviewed",
/// and nothing is written over it.
#[test]
fn a_page_put_back_is_not_verified_when_history_cannot_say_so() {
    let mut w = World::new();
    w.change(AFTER);
    let first = w.page();
    w.commit();
    w.change(&first.replace("quality: 0.55", "quality: 0.65"));
    w.commit();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&w.repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let later = git(&["rev-parse", &format!("HEAD:knowledge/{PAGE}.md")]);
    std::fs::write(w.page_path(), &first).unwrap();
    w.commit();
    assert_eq!(w.verify(&[]).code, 11);
    let elsewhere = tempfile::tempdir().unwrap();
    let verify = |repo: &std::path::Path, extra: &[&str], env: (&str, &std::path::Path)| {
        let mut cmd = w.command_in(repo);
        cmd.args([
            "verify",
            "--forum-api",
            &w.forum_url,
            "--relay",
            &w.relay_url,
        ])
        .args(extra)
        .env(env.0, env.1);
        World::run(cmd)
    };
    // As a git hook of another repository would run it.
    let run = verify(&w.repo, &[], ("GIT_DIR", elsewhere.path()));
    assert_eq!(run.code, 11, "{}{}", run.stdout, run.stderr);

    let shallow = elsewhere.path().join("shallow");
    let from = format!("file://{}", w.repo.display());
    git(&[
        "clone",
        "-q",
        "--depth",
        "1",
        &from,
        shallow.to_str().unwrap(),
    ]);
    let lost = w
        .repo
        .join(".git/objects")
        .join(&later[..2])
        .join(&later[2..]);
    std::fs::remove_file(lost).unwrap();
    let nothing = elsewhere.path().join("nothing");
    for (what, repo, env) in [
        ("lost", w.repo.as_path(), ("LC_ALL", "C".as_ref())),
        ("no git", w.repo.as_path(), ("PATH", nothing.as_path())),
    ] {
        for named in [&[][..], &[PAGE]] {
            let run = verify(repo, named, env);
            assert_eq!(run.code, 20, "{what}: {}{}", run.stdout, run.stderr);
        }
    }
    assert_eq!(verify(&shallow, &[], ("LC_ALL", "C".as_ref())).code, 13);

    // The same with every stamp gone: it is not a page nobody has reviewed.
    for repo in [&w.repo, &shallow] {
        std::fs::write(repo.join(format!("knowledge/{PAGE}.md")), BEFORE).unwrap();
        let run = verify(repo, &[PAGE], ("LC_ALL", "C".as_ref()));
        assert_eq!(run.code, 20, "{}{}", run.stdout, run.stderr);
        assert!(run.stdout.contains("HISTORY NOT READ"), "{}", run.stdout);
        let whole = verify(repo, &[], ("LC_ALL", "C".as_ref()));
        assert_ne!(whole.code, 0);
        assert!(
            whole.stderr.contains("could not be read"),
            "{}",
            whole.stderr
        );
    }
    w.commit();
    w.another_applier();
    let (_, run) = w.try_change(AFTER.replace("0.55", "0.45").as_str(), &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[HISTORY_UNREADABLE]"),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), BEFORE);
}

/// A change that shows the whole of a page put back to an earlier version
/// leaves a signed correction out for good: the proposal names it, and one that
/// does not is refused.
#[test]
fn a_whole_page_change_names_the_correction_it_drops() {
    let w = World::new();
    w.change(AFTER);
    let first = w.page();
    w.commit();
    let (_, _, later) = w.change(&first.replace("quality: 0.55", "quality: 0.65"));
    w.commit();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(w.page_path(), &first).unwrap();
    w.commit();
    let after = first.replace("quality: 0.55", "quality: 0.75");
    let (case_id, _) = {
        let staged = w.repo.parent().unwrap().join("staged.md");
        std::fs::write(&staged, &after).unwrap();
        w.propose_level(
            "content",
            &[
                "--diff",
                staged.to_str().unwrap(),
                "--whole-page",
                "--forum-api",
                &w.forum_url,
            ],
        )
    };
    let proposal = w.last_proposal();
    let told = proposal.page_check.clone().unwrap();
    assert_eq!(told.verdict, "SUPERSEDED");
    assert_eq!(told.decisions_not_on_the_page, [later.id.clone()]);
    let mut silent = proposal;
    silent
        .page_check
        .as_mut()
        .unwrap()
        .decisions_not_on_the_page
        .clear();
    let run = w.try_by_hand(silent);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[NOT_TOLD]") && run.stdout.contains(&later.id),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), first);
    let request = w
        .relay
        .lock()
        .unwrap()
        .events
        .iter()
        .find(|e| d_tag(e) == Some(case_id.as_str()))
        .cloned()
        .unwrap();
    w.decide(HUMAN, &request, "approve");
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    w.commit();
    assert_eq!(w.verify(&[]).code, 0);
}

/// Showing the whole page does not carry a rejected change along, whoever runs
/// it; a change that takes it out is applied.
#[test]
fn a_whole_page_change_keeps_no_rejected_change() {
    let mut w = World::new();
    std::fs::write(w.page_path(), long(BEFORE)).unwrap();
    w.commit();
    let (_, _, decision) = w.change(&long(AFTER));
    w.supersede(HUMAN, &decision, "reject");
    w.commit();
    w.another_applier();
    let page = w.page();
    let (_, run) = w.try_whole(&page.replace("paragraph 20\n", "a better one\n"));
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[OVERTURNED_BENEATH]"),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), page);
    let (_, run) = w.try_whole(&page.replace("quality: 0.55", "quality: 0.35"));
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
}

/// A rejected change that was taken out of the page may be put to a person
/// again: the diff shows it.
#[test]
fn a_rejected_change_taken_out_can_be_proposed_again() {
    let mut w = World::new();
    let (_, _, decision) = w.change(AFTER);
    w.commit();
    w.supersede(HUMAN, &decision, "reject");
    std::fs::write(w.page_path(), BEFORE).unwrap();
    w.commit();
    w.another_applier();
    let (_, run) = w.try_change(&AFTER.replace("body\n", "body\nmore\n"), &[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
}

/// A page is written over only when a commit holds it; the same case goes
/// through once one does.
#[test]
fn a_page_no_commit_holds_is_not_written_over() {
    let w = World::new();
    w.change(AFTER);
    let page = w.page();
    let (case_id, run) = w.try_change(&page.replace("quality: 0.55", "quality: 0.65"), &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[PAGE_NOT_COMMITTED]"),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), page);
    w.commit();
    let run = w.apply(&case_id, false, &[]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    w.commit();
    assert_eq!(w.verify(&[]).code, 0);
}

/// A signed diff that only takes a decision's stamp away is refused.
#[test]
fn a_diff_that_takes_a_review_away_is_refused() {
    let w = World::new();
    w.change(AFTER);
    w.commit();
    let page = w.page();
    let bare = unstamped(&page);
    let from = page[..page.find("verified:\n").unwrap()].lines().count() + 1;
    let gone: Vec<&str> = page
        .lines()
        .skip(from - 1)
        .take(page.lines().count() - bare.lines().count())
        .collect();
    let taken: String = gone.iter().map(|l| format!("-{l}\n")).collect();
    let diff = format!(
        "--- a/{PAGE}\n+++ b/{PAGE}\n@@ -{from},{} +{},0 @@\n{taken}",
        gone.len(),
        from - 1
    );
    let p = vault_core::proposal::PatchProposal::new(
        vault_core::proposal::Level::Content,
        IRI,
        PAGE,
        "h",
        diff,
        vec![],
        "process:vault/1.0",
        "g",
    )
    .with_base(vault_core::apply::page_digest(Some(&page)));
    let run = w.try_by_hand(p);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[REVIEW_STAMP_CHANGED]"),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), page);
}

/// What the page was made by must have been signed by somebody this operator
/// knows, and by a person unless the command line says otherwise.
#[test]
fn a_change_is_not_written_over_one_whose_signer_does_not_count() {
    // The earlier approver is no longer on the list.
    let successor = "2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b";
    let w = World::new();
    let people: String = [HUMAN, successor]
        .iter()
        .map(|key| {
            format!(
                "  - did: did:nostr:{}\n    label: x\n    kind: human\n",
                pk(key)
            )
        })
        .collect();
    std::fs::write(
        w.repo.join("ontology/attribution.yaml"),
        format!("principals:\n{people}"),
    )
    .unwrap();
    std::fs::write(w.page_path(), long(BEFORE)).unwrap();
    w.commit();
    w.change(&long(AFTER));
    w.commit();
    let page = w.page();
    let (case_id, request) = w.propose(&page.replace("quality: 0.55", "quality: 0.65"));
    w.decide(successor, &request, "approve");
    let mut cmd = w.command();
    cmd.args([
        "apply",
        &case_id,
        "--forum-api",
        &w.forum_url,
        "--relay",
        &w.relay_url,
    ])
    .arg("--data-dir")
    .arg(&w.data)
    .env("VISIONCLAW_DECISION_APPROVERS", pk(successor))
    .env("VAULT_NOSTR_SECRET", PROPOSER);
    let run = World::run(cmd);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("[PAGE_NOT_VERIFIED]") && run.stdout.contains("SIGNER UNKNOWN"),
        "{}",
        run.stdout
    );
    assert_eq!(w.page(), page);

    // The earlier change was let through on an agent's key.
    let w = World::new();
    std::fs::write(w.page_path(), long(BEFORE)).unwrap();
    w.commit();
    let (case_id, request) = w.propose(&long(AFTER));
    w.decide(CUSTODIAN, &request, "approve");
    let run = w.apply(&case_id, false, &["--allow-no-human-signer"]);
    assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
    w.commit();
    let page = w.page();
    let (_, run) = w.try_change(&page.replace("quality: 0.55", "quality: 0.65"), &[]);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("[PAGE_NOT_VERIFIED]"), "{}", run.stdout);
    assert_eq!(w.page(), page);
}

/// A page whose earlier signer the operator still trusts, and the corpus no
/// longer lists, may be written over; but not when the next signer was told
/// that it is verified.
#[test]
fn an_unlisted_signer_is_not_called_verified_to_the_next_one() {
    let successor = "2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b";
    let listed = |key: &str| {
        format!(
            "principals:\n  - did: did:nostr:{}\n    label: x\n    kind: human\n",
            pk(key)
        )
    };
    let w = World::new();
    let roster = w.repo.join("ontology/attribution.yaml");
    std::fs::write(&roster, listed(HUMAN)).unwrap();
    std::fs::write(w.page_path(), long(BEFORE)).unwrap();
    w.commit();
    w.change(&long(AFTER));
    std::fs::write(&roster, listed(successor)).unwrap();
    w.commit();
    let page = w.page();
    let staged = w.repo.parent().unwrap().join("staged.md");
    std::fs::write(&staged, page.replace("quality: 0.55", "quality: 0.65")).unwrap();
    let files = ["--diff", staged.to_str().unwrap()];
    let asked = ["--whole-page", "--forum-api", &w.forum_url];
    w.propose_level("content", &[&files[..], &asked].concat());
    let honest = w.last_proposal();
    let told = &honest.page_check.as_ref().unwrap().verdict;
    assert_eq!(told, "SIGNER UNKNOWN");
    for verdict in ["VERIFIED", "SIGNER UNKNOWN"] {
        let mut p = honest.clone();
        p.page_check.as_mut().unwrap().verdict = verdict.into();
        p.digest = p.recompute_digest();
        let case_id = vault_core::apply::case_id_for(&p);
        let content = serde_json::to_string(&p).unwrap();
        let request = sign(
            PROPOSER,
            31402,
            vec![tag(&["d", &case_id])],
            content,
            now() - 10,
        );
        w.relay.lock().unwrap().events.push(request.clone());
        w.forum.lock().unwrap().raise(&request);
        w.decide(successor, &request, "approve");
        let mut cmd = w.command();
        cmd.args(["apply", &case_id, "--forum-api", &w.forum_url])
            .args(["--relay", &w.relay_url])
            .arg("--data-dir")
            .arg(&w.data)
            .env(
                "VISIONCLAW_DECISION_APPROVERS",
                format!("{},{}", pk(HUMAN), pk(successor)),
            )
            .env("VAULT_NOSTR_SECRET", PROPOSER);
        let run = World::run(cmd);
        if verdict == "VERIFIED" {
            assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
            assert!(run.stdout.contains("[NOT_TOLD]"), "{}", run.stdout);
            assert_eq!(w.page(), page);
        } else {
            assert_eq!(run.code, 0, "{}{}", run.stdout, run.stderr);
        }
    }
}

/// 3 says that nothing was written. When a killed run wrote the page and the
/// forum is down for the next, the answer is 5.
#[test]
#[cfg(debug_assertions)]
fn a_written_page_is_never_said_to_be_unwritten() {
    for at in ["exchanged", "written"] {
        let w = World::new();
        let (case_id, request) = w.propose(AFTER);
        w.decide(HUMAN, &request, "approve");
        stopped_at(&w, &case_id, at);
        assert_ne!(w.page(), BEFORE, "{at}");
        w.forum.lock().unwrap().down = true;
        for run in 1..=2 {
            let run_ = w.apply(&case_id, false, &[]);
            assert_eq!(
                run_.code, 5,
                "{at}, run {run}: {}{}",
                run_.stdout, run_.stderr
            );
        }
        w.forum.lock().unwrap().down = false;
        assert_eq!(w.apply(&case_id, false, &[]).code, 0, "{at}");
    }
}

/// Characters nobody sees are named to the signer; a proposal that keeps quiet
/// about them is refused.
#[test]
fn characters_nobody_sees_are_named_to_the_signer() {
    let w = World::new();
    let after = AFTER.replace("body\n", "bo\u{200b}dy\n");
    let (case_id, request) = w.propose(&after);
    let p = w.last_proposal();
    assert_eq!(p.hidden_characters.len(), 1, "{p:?}");
    assert!(p.hidden_characters[0].starts_with("U+200B in the diff: 1"));
    let mut silent = p;
    silent.hidden_characters.clear();
    let run = w.try_by_hand(silent);
    assert_eq!(run.code, 2, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("[HIDDEN_CHARACTERS]"), "{}", run.stdout);
    assert_eq!(w.page(), BEFORE);
    w.decide(HUMAN, &request, "approve");
    assert_eq!(w.apply(&case_id, false, &[]).code, 0);
}
