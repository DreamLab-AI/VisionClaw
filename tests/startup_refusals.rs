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
//! A release build also refuses to start with a development sign-in setting. See
//! `release_build` below, which only a release build has.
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
        .env_remove("ALLOW_INSECURE_DEFAULTS")
        .env_remove("SETTINGS_AUTH_BYPASS")
        .env_remove("DEV_AUTH_LOOPBACK")
        .env_remove("DOCKER_ENV")
        // No case needs a card: one that gets far enough to start the engine finds none.
        .env("CUDA_VISIBLE_DEVICES", "")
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

/// A release build has it off: see `release_build`.
#[cfg(any(debug_assertions, feature = "dev-auth"))]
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

/// What the server prints up to the point where it finds its data directory taken, with `set` and
/// this `.env` in the folder above the working directory.
#[cfg(unix)]
fn first_words(env_file: &[u8], set: &[(&str, &[u8])]) -> String {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".env"), env_file).unwrap();
    let data = dir.path().join("data");
    let _other = visionclaw_server::utils::sole_process::claim(&data).unwrap();
    let below = dir.path().join("below");
    std::fs::create_dir(&below).unwrap();
    let mut cmd = server(&dir);
    cmd.current_dir(below);
    cmd.env("DATA_DIR", &data).env_remove(SIGNED);
    for (name, value) in set {
        cmd.env(name, std::ffi::OsStr::from_bytes(value));
    }
    let (code, out) = run_to_exit(cmd);
    assert_eq!(code, Some(1), "{out}");
    let taken = "another VisionClaw server already uses";
    assert!(out.contains(taken), "{out}");
    out
}

#[cfg(unix)]
const SIGNED: &str = "ONTOLOGY_REQUIRE_SIGNED_ENVELOPE";

#[cfg(unix)]
#[test]
fn the_server_says_whether_signatures_are_required() {
    for (set, word, warned) in [
        (&[][..], "required", false),
        (&[(SIGNED, &b""[..])], "required", false),
        (&[(SIGNED, &b"off"[..])], "optional", false),
        (&[(SIGNED, b"on")], "required", false),
        (&[(SIGNED, b"ture")], "required", true),
        (&[(SIGNED, b"\xff")], "required", true),
    ] {
        let out = first_words(b"", set);
        let said = format!("Signatures on recorded decisions are {word}");
        assert!(out.contains(&said), "{set:?}: {out}");
        let warning = "neither yes (1, true, yes, on, empty) nor no (0, false, no, off)";
        assert_eq!(out.contains(warning), warned, "{set:?}: {out}");
    }
}

/// The line may hold a secret, so only its number is told.
#[cfg(unix)]
#[test]
fn a_line_in_the_env_file_that_cannot_be_read_is_told_by_its_number() {
    let file = format!("LOG_DIR=logs\nMY KEY=hunter2\n{SIGNED}=off\n");
    let out = first_words(file.as_bytes(), &[]);
    assert!(
        out.contains("WARN: .env: line 2 cannot be understood"),
        "{out}"
    );
    assert!(!out.contains("hunter2"), "{out}");
    assert!(out.contains("decisions are required"), "not read: {out}");

    let out = first_words(b"JWT_SECRET=hunter2\0tail\n", &[]);
    assert!(out.contains("WARN: .env: line 1 cannot be"), "NUL: {out}");
    assert!(!out.contains("hunter2"), "{out}");

    let out = first_words(format!("{SIGNED}=off\n").as_bytes(), &[]);
    assert!(!out.contains(".env"), "{out}");
    assert!(out.contains("decisions are optional"), "read: {out}");
}

/// Also when the real variable cannot be read, which then means what an unknown spelling does.
#[cfg(unix)]
#[test]
fn a_real_variable_goes_before_the_env_file() {
    let file = format!("{SIGNED}=off\n");
    for real in [&b"on"[..], b"\xff"] {
        let out = first_words(file.as_bytes(), &[(SIGNED, real)]);
        assert!(out.contains("decisions are required"), "{real:?}: {out}");
    }
}

#[cfg(unix)]
#[test]
fn an_argument_that_cannot_be_read_is_not_repeated() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = server(&dir);
    cmd.arg(std::ffi::OsStr::from_bytes(b"--key=hunter2\xff"));
    let (code, out) = run_to_exit(cmd);
    assert_eq!(code, Some(2), "{out}");
    assert!(out.contains("argument 1 is not UTF-8"), "{out}");
    assert!(!out.contains("hunter2"), "{out}");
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

/// `release_build` is compiled out of a build that has the shortcuts, and a run without it passes.
/// So a test that every build has says so.
#[test]
fn a_release_build_has_no_development_sign_in() {
    let exe = std::env::current_exe().unwrap();
    let profile = exe.parent().and_then(|deps| deps.parent());
    if profile.is_some_and(|dir| dir.ends_with("release")) {
        assert!(
            !cfg!(any(debug_assertions, feature = "dev-auth")),
            "this release build has the development sign-in shortcuts"
        );
    }
}

/// ADR-2038: the profile is judged from the environment alone, before anything is opened. A
/// release build ends there; a development build says what it found and goes on, and is stopped.
#[test]
fn the_security_profile_is_judged_before_anything_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let mut cmd = server(&dir);
    cmd.env("DATA_DIR", &data)
        .env_remove("VISIONCLAW_SECURITY_PROFILE");
    let mut child = cmd.spawn().expect("start the server binary");
    let rx = lines(&mut child);
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut seen = Vec::new();
    let said = loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(line) if line.contains("security profile") => break line,
            Ok(line) => seen.push(line),
            Err(_) => {
                child.kill().ok();
                child.wait().ok();
                panic!("no word on the security profile:\n{}", seen.join("\n"));
            }
        }
    };
    child.kill().ok();
    child.wait().ok();
    assert!(said.contains("VISIONCLAW_SECURITY_PROFILE"), "{said}");
    assert!(
        !seen.iter().any(|l| l.contains("AppState::new")),
        "application state started first:\n{}",
        seen.join("\n")
    );
}

/// The sign-in shortcuts of development are chosen when compiling (`debug_assertions` or the
/// feature `dev-auth`), so only a release build shows that it goes without them. Its start-up check
/// and the refusing version of each shortcut have the same `cfg`.
///
/// Run it before a release build is used, and when `Cargo.toml`, `Dockerfile.production` or one of
/// the files that `git grep -l 'feature = "dev-auth"' src` lists has changed. The settings spare
/// the slow optimisation and do not touch the `cfg`:
///
/// ```text
/// CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=256 \
///   CARGO_PROFILE_RELEASE_OPT_LEVEL=1 cargo test --release --test startup_refusals
/// ```
///
/// Everything else is as in `Dockerfile.production`: the default features and the release profile.
/// If one of the two lets the shortcuts in, `release_build` is not there and
/// `a_release_build_has_no_development_sign_in` fails.
#[cfg(not(any(debug_assertions, feature = "dev-auth")))]
mod release_build {
    use super::*;

    /// Start with `set` and `args` in a data directory that is taken, so that a server that gets
    /// past the check ends there, before it opens a store or a port.
    fn start(set: &[(&str, &str)], args: &[&str]) -> (Option<i32>, String) {
        start_beside("", set, args)
    }

    /// The same with this `.env` file in the working directory.
    fn start_beside(env_file: &str, set: &[(&str, &str)], args: &[&str]) -> (Option<i32>, String) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".env"), env_file).unwrap();
        let data = dir.path().join("data");
        let _other = visionclaw_server::utils::sole_process::claim(&data).unwrap();
        let mut cmd = server(&dir);
        cmd.env("DATA_DIR", &data)
            .envs(set.iter().copied())
            .args(args);
        let ended = run_to_exit(cmd);
        assert!(!dir.path().join("solid").exists(), "no store was opened");
        ended
    }

    const PAST_THE_CHECK: &str = "another VisionClaw server already uses";

    #[test]
    fn a_development_setting_refuses_start_up() {
        // The first is the one that lets everybody in (`dev_full_bypass_active`).
        for (set, named) in [
            (&[("VISIONCLAW_DEV_MODE", "1")][..], "VISIONCLAW_DEV_MODE"),
            (
                &[("ALLOW_INSECURE_DEFAULTS", "true")],
                "ALLOW_INSECURE_DEFAULTS",
            ),
            (&[("SETTINGS_AUTH_BYPASS", "true")], "SETTINGS_AUTH_BYPASS"),
            (&[("DEV_AUTH_LOOPBACK", "1")], "DEV_AUTH_LOOPBACK"),
            // Not meant, but there: a development configuration all the same.
            (&[("VISIONCLAW_DEV_MODE", "0")], "VISIONCLAW_DEV_MODE"),
            (
                &[("NODE_ENV", "development"), ("DOCKER_ENV", "1")],
                "NODE_ENV=development+DOCKER_ENV",
            ),
        ] {
            let (code, out) = start(set, &[]);
            assert_eq!(code, Some(2), "{set:?}: {out}");
            let said = format!("FATAL: dev env var '{named}' set in release build.");
            assert!(out.contains(&said), "{set:?}: {out}");
            assert!(!out.contains(PAST_THE_CHECK), "{set:?}: {out}");
        }
    }

    #[test]
    fn a_development_setting_in_the_env_file_refuses_start_up() {
        let (code, out) = start_beside("ALLOW_INSECURE_DEFAULTS=true\n", &[], &[]);
        assert_eq!(code, Some(2), "{out}");
        let said = "FATAL: dev env var 'ALLOW_INSECURE_DEFAULTS' set in release build.";
        assert!(out.contains(said), "{out}");
        assert!(!out.contains(PAST_THE_CHECK), "{out}");
    }

    #[cfg(unix)]
    #[test]
    fn a_development_setting_that_is_not_utf8_refuses_start_up() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let mut cmd = server(&dir);
        cmd.env("SETTINGS_AUTH_BYPASS", std::ffi::OsStr::from_bytes(b"\xff"));
        let (code, out) = run_to_exit(cmd);
        assert_eq!(code, Some(2), "{out}");
        assert!(
            out.contains("FATAL: dev env var 'SETTINGS_AUTH_BYPASS'"),
            "{out}"
        );
    }

    #[test]
    fn the_switch_that_skips_sign_in_refuses_start_up() {
        let (code, out) = start(&[], &["--allow-skip-auth"]);
        assert_eq!(code, Some(1), "{out}");
        let said = "FATAL: --allow-skip-auth is not available in release builds.";
        assert!(out.contains(said), "{out}");
        assert!(!out.contains(PAST_THE_CHECK), "{out}");
    }

    /// Without them the server gets past the check, so the refusals above are the check's own.
    #[test]
    fn without_a_development_setting_start_up_goes_on() {
        let (code, out) = start(&[], &[]);
        assert_eq!(code, Some(1), "{out}");
        assert!(out.contains(PAST_THE_CHECK), "{out}");
        assert!(!out.contains("FATAL"), "{out}");
        let said = "agent-only sign-off OFF (profile default)";
        assert!(out.contains(said), "{out}");
    }

    /// ADR-2038: a profile refusal ends a release build with status 2, before any store is opened.
    /// The data directory is free, so it is the profile that stops the start.
    #[test]
    fn a_profile_refusal_exits_2_before_any_store_is_opened() {
        let without_app_env = [
            ("VISIONCLAW_SECURITY_PROFILE", "single-tenant"),
            ("RBAC_PUBLIC_READS", "0"),
            ("RBAC_ALLOW_OWNERLESS", "1"),
            ("RBAC_OWNER_PUBKEY", KEY),
            ("RBAC_DEFAULT_ROLE", "editor"),
            ("PUBKEY_VISIBILITY_FILTER", "1"),
        ];
        for (set, named) in [
            (&[][..], "VISIONCLAW_SECURITY_PROFILE must name"),
            (&without_app_env[..], "requires APP_ENV=production"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let data = dir.path().join("data");
            let mut cmd = server(&dir);
            cmd.env("DATA_DIR", &data)
                .env_remove("VISIONCLAW_SECURITY_PROFILE")
                .envs(set.iter().copied());
            let (code, out) = run_to_exit(cmd);
            assert_eq!(code, Some(2), "{out}");
            assert!(out.contains("FATAL: security profile violation"), "{out}");
            assert!(out.contains(named), "{out}");
            let held: Vec<_> = std::fs::read_dir(&data)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            assert_eq!(held, ["visionclaw-server.lock"], "no store was opened");
        }
    }
}
