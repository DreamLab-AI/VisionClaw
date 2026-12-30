//! `vault` prints neither the address of the relay nor the forum's: not in its help, in
//! an error or on success. Both can carry a user name, a password and a key. The relays
//! here are stand-ins on this machine, and the tool sees no variable but the ones a test
//! sets.

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::thread::JoinHandle;

use serde_json::{json, Value};
use tungstenite::Message;

/// What each made-up part of an address contains.
const MARK: &str = "made-up";
const SECRET: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const RELAY: &str = "the relay (--relay or VAULT_RELAY_URL)";
const STANDS_FOR_IT: &str = "<--relay or VAULT_RELAY_URL>";
const FORUM: &str = "https://made-up-user:made-up-pass@forum.made-up.example/?key=made-up-key";

/// The address of a relay at `port`, with a user, a password and a key.
fn relay_at(port: u16) -> String {
    format!("ws://made-up-user:made-up-pass@127.0.0.1:{port}/made-up-path?key=made-up-key")
}

struct Said {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Said {
    /// Fails if a part of an address is there. Does not repeat the text.
    #[track_caller]
    fn without_address(self, port: u16) -> Self {
        for text in [&self.out, &self.err] {
            assert!(!text.contains(MARK), "a part of an address is printed");
            assert!(!text.contains("127.0.0.1"), "the host is printed");
            assert!(
                port == 0 || !text.contains(&port.to_string()),
                "the port is printed"
            );
        }
        self
    }
}

fn vault(relay: &str, args: &[&str]) -> Said {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vault"));
    command
        .env_clear()
        .env("VAULT_RELAY_URL", relay)
        .env("FORUM_API_URL", FORUM)
        .env("VAULT_NOSTR_SECRET", SECRET)
        .args(args);
    // Where the build finds its shared libraries.
    if let Some(libraries) = std::env::var_os("LD_LIBRARY_PATH") {
        command.env("LD_LIBRARY_PATH", libraries);
    }
    let run = command.output().expect("the vault binary runs");
    Said {
        code: run.status.code(),
        out: String::from_utf8(run.stdout).unwrap(),
        err: String::from_utf8(run.stderr).unwrap(),
    }
}

/// What a stand-in answers to one frame, or to the connection.
enum Answer {
    /// `OK` for the event that came, accepted or not, with this message.
    Ok(bool, &'static str),
    /// `OK`, not accepted, with a message that repeats the address as the `AUTH` gave it.
    Repeat(&'static str),
    Challenge,
    Notices(usize),
}

/// A relay for one connection: the answers to each event in turn. Returns the events.
fn relay(answers: Vec<Vec<Answer>>) -> (u16, JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut socket = tungstenite::accept(stream).unwrap();
        let mut events: Vec<Value> = Vec::new();
        for answers in answers {
            let Message::Text(text) = socket.read().unwrap() else {
                panic!("not a text frame");
            };
            let frame: Value = serde_json::from_str(&text).unwrap();
            events.push(frame[1].clone());
            let mut frames = VecDeque::new();
            for answer in answers {
                let ok = |accepted: bool, message: &str| {
                    json!(["OK", frame[1]["id"], accepted, message])
                };
                match answer {
                    Answer::Ok(accepted, message) => frames.push_back(ok(accepted, message)),
                    Answer::Repeat(message) => {
                        let whole = relay_at(port);
                        let message = format!(
                            "{message}: {whole} (127.0.0.1:{port}, made-up-user, made-up-key), \
                             see https://made-up.example/help"
                        );
                        frames.push_back(ok(false, &message));
                    }
                    Answer::Challenge => frames.push_back(json!(["AUTH", "challenge"])),
                    Answer::Notices(n) => {
                        frames.extend((0..n).map(|_| json!(["NOTICE", "wait"])));
                    }
                }
            }
            for frame in frames {
                socket.send(Message::Text(frame.to_string())).unwrap();
            }
        }
        // Until the tool closes.
        while socket.read().is_ok() {}
        events
    });
    (port, server)
}

const PUBLISH: [&str; 2] = ["panel", "publish"];

#[test]
fn the_help_of_no_subcommand_prints_an_address() {
    fn look(path: &[&str]) -> usize {
        let help = vault(&relay_at(7777), &[path, &["--help"]].concat());
        assert_eq!(help.code, Some(0), "{path:?}");
        assert!(!help.out.contains(MARK), "{path:?} prints an address");
        // Not only the commands known today.
        let commands = help
            .out
            .split_once("\nCommands:\n")
            .map_or("", |(_, rest)| rest);
        let commands = commands.split("\n\n").next().unwrap_or("");
        let names = commands
            .lines()
            .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
            .filter_map(|line| line.split_whitespace().next())
            .filter(|name| *name != "help");
        1 + names
            .map(|name| look(&[path, &[name]].concat()))
            .sum::<usize>()
    }
    assert!(look(&[]) > 12);
    let shown = vault(&relay_at(7777), &["apply", "--help"]).out;
    for name in ["[env: VAULT_RELAY_URL]", "[env: FORUM_API_URL]"] {
        assert!(shown.contains(name), "{name}");
    }
}

#[test]
fn a_relay_that_does_not_answer_is_named_by_its_setting() {
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .unwrap()
        .port();
    let said = vault(&relay_at(port), &PUBLISH).without_address(port);
    assert_eq!(said.code, Some(1));
    assert_eq!(
        said.err,
        format!("vault: connecting to {RELAY}: no connection could be made\n")
    );
}

#[test]
fn a_user_name_or_password_does_not_change_the_name_of_the_setting() {
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .unwrap()
        .port();
    for (user, host) in [
        ("relay:made-up-pass", "127.0.0.1"),
        ("relay:relay", "127.1"),
        ("made-up-user:VAULT_RELAY_URL", "127.1"),
    ] {
        let address = format!("ws://{user}@{host}:{port}/?key=made-up-key");
        let said = vault(&address, &PUBLISH).without_address(port);
        assert_eq!(said.code, Some(1));
        assert_eq!(
            said.err,
            format!("vault: connecting to {RELAY}: no connection could be made\n")
        );
    }
}

#[test]
fn a_relay_that_answers_with_a_status_is_told_by_it() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut caller, _) = listener.accept().unwrap();
        let (mut request, mut part) = (Vec::new(), [0; 1024]);
        while !request.ends_with(b"\r\n\r\n") {
            let read = caller.read(&mut part).unwrap();
            assert_ne!(read, 0, "the request ended early");
            request.extend_from_slice(&part[..read]);
        }
        caller
            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
    });
    let said = vault(&relay_at(port), &PUBLISH).without_address(port);
    server.join().unwrap();
    assert_eq!(said.code, Some(1));
    let start = format!("vault: connecting to {RELAY}: ");
    assert!(said.err.starts_with(&start) && said.err.contains("403"));
}

#[test]
fn the_words_of_a_relay_that_rejects_stay_without_the_address() {
    let told = format!(
        "{STANDS_FOR_IT} ({STANDS_FOR_IT}, {STANDS_FOR_IT}, {STANDS_FOR_IT}), see <another address>\n"
    );
    let (port, server) = relay(vec![vec![Answer::Repeat("blocked")]]);
    let said = vault(&relay_at(port), &PUBLISH).without_address(port);
    server.join().unwrap();
    assert_eq!(said.code, Some(1));
    assert_eq!(
        said.err,
        format!("vault: relay rejected the event: blocked: {told}")
    );

    let (port, server) = relay(vec![
        vec![
            Answer::Challenge,
            Answer::Ok(false, "auth-required: sign in"),
        ],
        vec![Answer::Repeat("invalid")],
    ]);
    let said = vault(&relay_at(port), &PUBLISH).without_address(port);
    let events = server.join().unwrap();
    assert_eq!(
        said.err,
        format!("vault: relay rejected NIP-42 AUTH: invalid: {told}")
    );
    // What is signed for the relay still holds the whole address, as NIP-42 asks.
    let tags = events[1]["tags"].as_array().unwrap();
    assert!(tags.contains(&json!(["relay", relay_at(port)])));
}

#[test]
fn a_relay_that_never_acknowledges_is_named_by_its_setting() {
    let (port, server) = relay(vec![vec![Answer::Notices(32)]]);
    let said = vault(&relay_at(port), &PUBLISH).without_address(port);
    server.join().unwrap();
    assert_eq!(said.code, Some(1));
    assert_eq!(
        said.err,
        format!("vault: {RELAY} never acknowledged the event\n")
    );
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn success_names_the_setting_and_not_the_address() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    write(
        &repo.join("ontology/vocabulary.yaml"),
        "version: 3\nnamespace: \"urn:ngm:class:\"\ntypes:\n  Class: { owl: \"owl:Class\", required: \
         [resource, status] }\nrelations:\n  is-a: { owl: \"rdfs:subClassOf\" }\n",
    );
    let page = |text: &str| {
        format!("---\ntype: Class\nresource: urn:ngm:class:alpha\npublic: true\nstatus: stable\n---\n{text}\n")
    };
    write(&repo.join("knowledge/Alpha.md"), &page("A page."));
    let after = dir.path().join("Alpha.md");
    write(&after, &page("A page, said better."));
    let propose = [
        "--repo",
        repo.to_str().unwrap(),
        "propose",
        "--diff",
        after.to_str().unwrap(),
        "--hypothesis",
        "h",
        "Alpha",
    ];
    for (args, kind) in [(&PUBLISH[..], "31400"), (&propose[..], "31402")] {
        for json in [false, true] {
            let (port, server) = relay(vec![vec![Answer::Ok(true, "")]]);
            let args = if json {
                [&["--json"], args].concat()
            } else {
                args.to_vec()
            };
            let said = vault(&relay_at(port), &args).without_address(port);
            let id = server.join().unwrap()[0]["id"].as_str().unwrap().to_owned();
            assert_eq!(said.code, Some(0), "{kind}: {}", said.err);
            if json {
                let told: Value = serde_json::from_str(&said.out).unwrap();
                assert_eq!(told["event_id"], id);
                assert!(told.get("relay").is_none());
            } else {
                let line = said.out.lines().next().unwrap();
                assert!(line.starts_with(&format!("posted {kind} {id}")), "{line}");
                assert!(line.ends_with(&format!("to {RELAY}")), "{line}");
            }
        }
    }
}
