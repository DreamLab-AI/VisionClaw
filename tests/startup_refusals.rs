//! Start-up smoke test: run the real `visionclaw-server` binary far enough to
//! see the start-up refusals introduced on 20 December, with no GPU.
//!
//! The decision-settings check (`signed_decision::startup_check_or_exit`) runs
//! in `main` straight after the environment is validated and logging starts,
//! before any store, actor or GPU device is touched. So on any machine:
//!
//! * an unknown roster label in `VISIONCLAW_DECISION_APPROVERS` exits with
//!   status 2 and a `FATAL:` line, in either profile;
//! * agent-only sign-off switched on in a production profile without
//!   `VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION` exits with
//!   status 2;
//! * in development the binary states, in one log line, that agent-only
//!   sign-off is enabled by default, and goes on starting (the test stops it
//!   there, before it reaches the device);
//! * a data directory another server is using refuses start-up, since what
//!   makes a signature single-use is in one process's memory;
//! * a first word that is no command starts no server.
//!
//! The route table is not built here: it is constructed inside
//! `HttpServer::new` from the application state, which needs the GPU actors,
//! so it cannot be reached without a device.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_visionclaw-server");
const APPROVERS: &str = "VISIONCLAW_DECISION_APPROVERS";
const ALLOW: &str = "VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF";
const ACK: &str = "VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION";
const KEY: &str = "1111111111111111111111111111111111111111111111111111111111111111";

/// A command for the server in an empty working directory (no `.env` is
/// found), with the decision settings and the profile cleared, so each case
/// sets only what it tests.
fn server(dir: &tempfile::TempDir) -> Command {
    let mut cmd = Command::new(BIN);
    cmd.current_dir(dir.path())
        .env("RUST_LOG", "info")
        .env("NO_COLOR", "1")
        .env("SYSTEM_NETWORK_PORT", "0")
        .env("BIND_ADDRESS", "127.0.0.1")
        .env("SOLID_DATA_ROOT", dir.path().join("solid"))
        .env("LOG_DIR", dir.path().join("logs"))
        .env("TELEMETRY_LOG_DIR", dir.path().join("telemetry"))
        .env_remove(APPROVERS)
        .env_remove(ALLOW)
        .env_remove(ACK)
        .env_remove("APP_ENV")
        .env_remove("NODE_ENV")
        .env_remove("VISIONCLAW_DEV_MODE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

/// Every line the child writes on either stream, as it arrives.
fn lines(child: &mut Child) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    for stream in [
        Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>,
        Box::new(child.stderr.take().unwrap()),
    ] {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    rx
}

/// Run to exit (at most two minutes); the exit code and everything printed.
fn run_to_exit(mut cmd: Command) -> (Option<i32>, String) {
    let mut child = cmd.spawn().expect("start the server binary");
    let rx = lines(&mut child);
    let deadline = Instant::now() + Duration::from_secs(120);
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll the server") {
            break status;
        }
        if Instant::now() > deadline {
            child.kill().ok();
            child.wait().ok();
            let out: Vec<String> = rx.try_iter().collect();
            panic!(
                "the server did not exit within two minutes:\n{}",
                out.join("\n")
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // The readers finish when the pipes close.
    let mut out = Vec::new();
    while let Ok(line) = rx.recv_timeout(Duration::from_secs(5)) {
        out.push(line);
    }
    (status.code(), out.join("\n"))
}

#[test]
fn an_unknown_roster_label_refuses_start_up_in_development() {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = server(&dir);
    cmd.env(APPROVERS, format!("{KEY}:deputy"));
    let (code, out) = run_to_exit(cmd);
    assert_eq!(code, Some(2), "{out}");
    assert!(
        out.contains("FATAL:") && out.contains("unknown label 'deputy'"),
        "{out}"
    );
}

#[test]
fn an_unknown_roster_label_refuses_start_up_in_production() {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = server(&dir);
    cmd.env("APP_ENV", "production")
        .env(APPROVERS, format!("{KEY}:backup"));
    let (code, out) = run_to_exit(cmd);
    assert_eq!(code, Some(2), "{out}");
    assert!(out.contains("unknown label 'backup'"), "{out}");
}

#[test]
fn agent_only_sign_off_in_production_needs_the_acknowledgement() {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = server(&dir);
    cmd.env("APP_ENV", "production").env(ALLOW, "1");
    let (code, out) = run_to_exit(cmd);
    assert_eq!(code, Some(2), "{out}");
    assert!(
        out.contains("FATAL:") && out.contains("Refusing to start") && out.contains(ACK),
        "{out}"
    );
}

#[test]
fn development_states_that_agent_only_sign_off_is_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = server(&dir).spawn().expect("start the server binary");
    let rx = lines(&mut child);
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut seen = Vec::new();
    let notice = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) => {
                if line.contains("agent-only sign-off is ENABLED") {
                    break line;
                }
                seen.push(line);
            }
            Err(_) => {
                child.kill().ok();
                child.wait().ok();
                panic!(
                    "no agent-only notice within two minutes (exit: {:?}):\n{}",
                    child.try_wait().ok().flatten(),
                    seen.join("\n")
                );
            }
        }
    };
    child.kill().ok();
    child.wait().ok();
    assert!(
        notice.contains("(development profile default)") && notice.contains("WARN"),
        "{notice}"
    );
    assert!(
        notice.contains(&format!("{ALLOW}=0")),
        "the notice must say how to turn it off: {notice}"
    );
    // It was stated before anything touched a store or the device.
    assert!(
        !seen.iter().any(|l| l.contains("AppState::new")),
        "the notice came after application state started:\n{}",
        seen.join("\n")
    );
}

#[test]
fn a_data_directory_in_use_refuses_start_up() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let _other = visionclaw_server::utils::sole_process::claim(&data).unwrap();
    let mut cmd = server(&dir);
    cmd.env("DATA_DIR", &data);
    let (code, out) = run_to_exit(cmd);
    assert_eq!(code, Some(1), "{out}");
    assert!(
        out.contains("another VisionClaw server already uses"),
        "{out}"
    );
    let stores: Vec<_> = std::fs::read_dir(&data)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(stores, ["visionclaw-server.lock"], "no store was opened");
}

/// A command the program does not know is a mistake, not a request to serve.
/// The directory is claimed, so that nothing would be served here either way.
#[test]
fn an_unknown_command_starts_no_server() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let _other = visionclaw_server::utils::sole_process::claim(&data).unwrap();
    for word in ["root-acces-rule", "serve", "help"] {
        let mut cmd = server(&dir);
        cmd.env("DATA_DIR", &data).args([word, "--apply"]);
        let (code, out) = run_to_exit(cmd);
        assert_eq!(code, Some(2), "{word}: {out}");
        assert!(out.contains("unknown command"), "{word}: {out}");
        assert!(out.contains("root-access-rule"), "{word}: {out}");
    }
    assert!(!dir.path().join("solid").exists(), "no store was opened");
}
