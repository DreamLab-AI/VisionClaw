//! ADR-2119 acceptance: production ingress is declared, `lan` or `tunnel`.
//!
//! `scripts/launch.sh up prod` used to demand `CLOUDFLARE_TUNNEL_TOKEN` and
//! always start `cloudflared`, so a LAN-only Trust host (owner decision
//! 2026-10-02, R2) could not run the prod profile without a placeholder token
//! and a crash-looping tunnel container (TODO-unified CY-C-D1).
//!
//! These tests run the real launcher against a scratch project root with a
//! stand-in `docker` that records every invocation, so each clause of the ingress
//! contract is an executable assertion and nothing is ever launched. The launcher
//! gets a `PATH` of the stand-ins and named system tools only, and does not start
//! at all unless the stand-ins run (see [`armed_path`]):
//!
//! | `.env.prod` declares        | tunnel token | outcome                                  |
//! |-----------------------------|--------------|------------------------------------------|
//! | `VISIONCLAW_INGRESS=lan`    | absent       | starts `prod` profile, never `cloudflared` |
//! | `VISIONCLAW_INGRESS=tunnel` | absent       | refuses before touching docker           |
//! | nothing (legacy file)       | absent       | refuses: undeclared means tunnel         |
//! | `VISIONCLAW_INGRESS=tunnel` | present      | starts `prod` and `tunnel` profiles      |
//!
//! LAN mode keeps every other prod guard: the four dev flags stay forbidden and
//! the three secrets stay required, plus an explicit `CORS_ALLOWED_ORIGINS`,
//! because the compose default names the owner's public domain.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/<crate> has a repository root")
        .to_path_buf()
}

const SECRETS: &str = "MANAGEMENT_API_KEY=test-management-key\n\
VISIONCLAW_AGENT_KEY=test-agent-key\n\
SOLID_PROXY_SECRET_KEY=test-solid-key\n\
VISIONCLAW_SECURITY_PROFILE=single-tenant\n";

const LAN_CORS: &str = "CORS_ALLOWED_ORIGINS=http://trust-box.lan:3001\n";

const DEV_FLAGS: [&str; 4] = [
    "SETTINGS_AUTH_BYPASS",
    "ALLOW_INSECURE_DEFAULTS",
    "VISIONCLAW_DEV_MODE",
    "DEV_AUTH_LOOPBACK",
];

/// What the launcher may use from the system. Never add a program that reaches a
/// daemon, another machine or another user.
const SYSTEM_TOOLS: &[&str] = &[
    "awk",
    "basename",
    "bash",
    "cat",
    "cp",
    "cut",
    "date",
    "dirname",
    "env",
    "find",
    "git",
    "grep",
    "head",
    "hostname",
    "id",
    "jq",
    "ls",
    "mkdir",
    "mktemp",
    "mv",
    "nproc",
    "printf",
    "readlink",
    "realpath",
    "rm",
    "sed",
    "sh",
    "sha256sum",
    "sort",
    "stat",
    "tail",
    "tee",
    "touch",
    "tr",
    "uname",
    "uniq",
    "wc",
    "xargs",
];

/// Programs that must be stand-ins or absent.
const GUARDED: &[&str] = &["docker", "ssh", "sudo", "systemctl", "cloudflared"];

/// The first executable called `name` on `path`.
fn resolve(name: &str, path: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// What `program --stand-in` prints. A file just written can be busy for a moment
/// while another test thread starts a process.
fn stand_in_answer(program: &Path) -> std::io::Result<String> {
    for _ in 0..50 {
        match Command::new(program).arg("--stand-in").output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            other => return other.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()),
        }
    }
    Command::new(program)
        .arg("--stand-in")
        .output()
        .map(|_| String::new())
}

/// The `PATH` for the launcher: the stand-ins in `root/bin`, then links to
/// [`SYSTEM_TOOLS`] as found on `callers_path`, and nothing else.
///
/// Being first on `PATH` does not protect: where a stand-in cannot run (a `noexec`
/// temporary directory), the shell goes on to the real `docker`, and `down prod`
/// would stop production. So every stand-in is run first, by its absolute path.
fn armed_path(root: &Path, callers_path: &str) -> Result<String, String> {
    let (bin, tools) = (root.join("bin"), root.join("tools"));
    for name in ["docker", "sleep"] {
        let program = bin.join(name);
        let said = match stand_in_answer(&program) {
            Ok(said) => said,
            Err(e) => e.to_string(),
        };
        if said != format!("stand-in {name}") {
            return Err(format!(
                "the stand-in {} does not run ({said}). Nothing was started. If the temporary \
                 directory is on a noexec mount, set TMPDIR to one that allows programs.",
                program.display()
            ));
        }
    }
    std::fs::create_dir_all(&tools).map_err(|e| e.to_string())?;
    for name in SYSTEM_TOOLS {
        let link = tools.join(name);
        if let (Some(real), false) = (resolve(name, callers_path), link.exists()) {
            std::os::unix::fs::symlink(real, link).map_err(|e| e.to_string())?;
        }
    }
    let path = format!("{}:{}", bin.display(), tools.display());
    for name in GUARDED {
        let found = resolve(name, &path);
        let allowed = (*name == "docker").then(|| bin.join(name));
        if found != allowed {
            return Err(format!(
                "{name} resolves to {found:?}, not {allowed:?}. Nothing was started."
            ));
        }
    }
    Ok(path)
}

/// Fake `docker`: records argv plus the profile environment, answers the
/// version probes, and reports no containers or images. Asked for `--stand-in`, it
/// says who it is and records nothing.
const FAKE_DOCKER: &str = r#"#!/bin/bash
[ "${1-}" = --stand-in ] && { echo "stand-in docker"; exit 0; }
printf '%s | COMPOSE_PROFILES=%s\n' "$*" "${COMPOSE_PROFILES-}" >> "$DOCKER_CALLS"
case "$1" in
  --version) echo "Docker version 0.0.0-fake" ;;
  compose) [[ "$2" == version ]] && echo "Docker Compose version v0.0.0-fake" ;;
  inspect) exit 1 ;;
esac
exit 0
"#;

const FAKE_SLEEP: &str = r#"#!/bin/sh
[ "${1-}" = --stand-in ] && echo "stand-in sleep"
exit 0
"#;

struct Scratch(PathBuf);

impl Scratch {
    /// A project root holding the real launcher and compose file, a fake
    /// `docker`, and the given `.env.prod`.
    fn new(tag: &str, env_prod: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("adr2119-{tag}-{nanos}"));
        let root = repo_root();
        for sub in ["scripts", "bin"] {
            std::fs::create_dir_all(dir.join(sub)).expect("create scratch dir");
        }
        std::fs::copy(
            root.join("scripts/launch.sh"),
            dir.join("scripts/launch.sh"),
        )
        .expect("copy launcher");
        std::fs::copy(
            root.join("docker-compose.unified.yml"),
            dir.join("docker-compose.unified.yml"),
        )
        .expect("copy compose file");
        std::fs::write(dir.join(".env.prod"), env_prod).expect("write .env.prod");
        for (name, body) in [("docker", FAKE_DOCKER), ("sleep", FAKE_SLEEP)] {
            let path = dir.join("bin").join(name);
            std::fs::write(&path, body).expect("write fake tool");
            let chmod = Command::new("chmod")
                .arg("755")
                .arg(&path)
                .status()
                .expect("run chmod");
            assert!(chmod.success(), "chmod {name}");
        }
        Scratch(dir)
    }

    /// Run `launch.sh <args>` with a clean environment, so no ingress, token or
    /// profile variable leaks in from the caller.
    fn launch(&self, args: &[&str]) -> Output {
        self.launch_among(args, &std::env::var("PATH").unwrap_or_default())
            .unwrap_or_else(|why| panic!("{why}"))
    }

    /// The same for a caller whose `PATH` is `callers_path`; an error if the
    /// stand-ins do not run, and then the launcher has not been started.
    fn launch_among(&self, args: &[&str], callers_path: &str) -> Result<Output, String> {
        let path = armed_path(&self.0, callers_path)?;
        Ok(self.launch_with_path(args, &path))
    }

    fn launch_with_path(&self, args: &[&str], path: &str) -> Output {
        Command::new(self.0.join("tools/bash"))
            .arg(self.0.join("scripts/launch.sh"))
            .args(args)
            .env_clear()
            .env("PATH", path)
            .env("HOME", &self.0)
            .env("DOCKER_CALLS", self.0.join("docker.calls"))
            .output()
            .expect("run launch.sh")
    }

    fn docker_calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.0.join("docker.calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The single `compose … up -d --remove-orphans` call against the unified
    /// compose file: the one that starts the prod stack.
    fn stack_up_call(&self) -> String {
        let compose = format!("-f {}", self.0.join("docker-compose.unified.yml").display());
        let ups: Vec<String> = self
            .docker_calls()
            .into_iter()
            .filter(|c| c.contains(&compose) && c.contains(" up -d --remove-orphans"))
            .collect();
        assert_eq!(ups.len(), 1, "expected one stack `up`, got {ups:#?}");
        ups.into_iter().next().expect("one up call")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn transcript(out: &Output) -> String {
    format!(
        "status {:?}\n--- stdout\n{}\n--- stderr\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn lan_prod_without_tunnel_token_plans_a_start_without_cloudflared() {
    let s = Scratch::new(
        "lan-up",
        &format!("VISIONCLAW_INGRESS=lan\n{SECRETS}{LAN_CORS}"),
    );
    let out = s.launch(&["up", "prod"]);
    assert!(out.status.success(), "{}", transcript(&out));

    let up = s.stack_up_call();
    assert!(
        up.contains("--profile prod"),
        "prod profile not active: {up}"
    );
    assert!(
        !up.contains("tunnel"),
        "LAN up activated the tunnel profile: {up}"
    );
    for call in s.docker_calls() {
        if call.contains("cloudflared") {
            assert!(
                call.contains(" rm --stop --force cloudflared"),
                "LAN mode touched cloudflared other than to remove a stale one: {call}"
            );
        }
    }
}

#[test]
fn tunnel_prod_without_token_refuses_before_touching_docker() {
    let s = Scratch::new(
        "tunnel-no-token",
        &format!("VISIONCLAW_INGRESS=tunnel\n{SECRETS}"),
    );
    let out = s.launch(&["up", "prod"]);
    assert!(!out.status.success(), "{}", transcript(&out));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("CLOUDFLARE_TUNNEL_TOKEN"),
        "{}",
        transcript(&out)
    );
    assert!(s.docker_calls().is_empty(), "{:#?}", s.docker_calls());
}

#[test]
fn undeclared_ingress_keeps_the_tunnel_contract() {
    // A pre-ADR-2119 `.env.prod`: an empty or forgotten token must still fail
    // loudly, never silently mean "no tunnel".
    let s = Scratch::new("legacy-no-token", SECRETS);
    let out = s.launch(&["up", "prod"]);
    assert!(!out.status.success(), "{}", transcript(&out));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("CLOUDFLARE_TUNNEL_TOKEN"),
        "{}",
        transcript(&out)
    );
    assert!(s.docker_calls().is_empty(), "{:#?}", s.docker_calls());
}

#[test]
fn tunnel_prod_with_token_starts_the_tunnel_profile() {
    let s = Scratch::new(
        "tunnel-up",
        &format!("VISIONCLAW_INGRESS=tunnel\nCLOUDFLARE_TUNNEL_TOKEN=test-token\n{SECRETS}"),
    );
    let out = s.launch(&["up", "prod"]);
    assert!(out.status.success(), "{}", transcript(&out));
    let up = s.stack_up_call();
    assert!(up.contains("--profile prod"), "{up}");
    assert!(
        up.contains("--profile tunnel"),
        "tunnel profile not active: {up}"
    );
}

#[test]
fn lan_prod_still_refuses_every_dev_flag() {
    for flag in DEV_FLAGS {
        let s = Scratch::new(
            "lan-dev-flag",
            &format!("VISIONCLAW_INGRESS=lan\n{SECRETS}{LAN_CORS}{flag}=0\n"),
        );
        let out = s.launch(&["up", "prod"]);
        assert!(
            !out.status.success(),
            "{flag} accepted:\n{}",
            transcript(&out)
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(flag),
            "{}",
            transcript(&out)
        );
        assert!(
            s.docker_calls().is_empty(),
            "{flag}: {:#?}",
            s.docker_calls()
        );
    }
}

#[test]
fn lan_prod_still_demands_the_secrets_and_explicit_cors() {
    let full = format!("VISIONCLAW_INGRESS=lan\n{SECRETS}{LAN_CORS}");
    for required in [
        "MANAGEMENT_API_KEY",
        "VISIONCLAW_AGENT_KEY",
        "SOLID_PROXY_SECRET_KEY",
        "CORS_ALLOWED_ORIGINS",
    ] {
        let env_prod: String = full
            .lines()
            .filter(|l| !l.starts_with(&format!("{required}=")))
            .map(|l| format!("{l}\n"))
            .collect();
        let s = Scratch::new("lan-missing", &env_prod);
        let out = s.launch(&["up", "prod"]);
        assert!(
            !out.status.success(),
            "missing {required} accepted:\n{}",
            transcript(&out)
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(required),
            "{}",
            transcript(&out)
        );
        assert!(
            s.docker_calls().is_empty(),
            "{required}: {:#?}",
            s.docker_calls()
        );
    }
}

#[test]
fn prod_without_a_known_security_profile_is_refused() {
    let full = format!("VISIONCLAW_INGRESS=lan\n{SECRETS}{LAN_CORS}");
    for profile in ["", "VISIONCLAW_SECURITY_PROFILE=open\n"] {
        let env_prod = full.replace("VISIONCLAW_SECURITY_PROFILE=single-tenant\n", profile);
        let s = Scratch::new("no-profile", &env_prod);
        let out = s.launch(&["up", "prod"]);
        assert!(!out.status.success(), "{profile:?}:\n{}", transcript(&out));
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("VISIONCLAW_SECURITY_PROFILE"),
            "{}",
            transcript(&out)
        );
        assert!(s.docker_calls().is_empty(), "{:#?}", s.docker_calls());
    }
}

#[test]
fn unknown_ingress_value_is_refused() {
    let s = Scratch::new(
        "bad-ingress",
        &format!("VISIONCLAW_INGRESS=public\nCLOUDFLARE_TUNNEL_TOKEN=t\n{SECRETS}{LAN_CORS}"),
    );
    let out = s.launch(&["up", "prod"]);
    assert!(!out.status.success(), "{}", transcript(&out));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("VISIONCLAW_INGRESS"),
        "{}",
        transcript(&out)
    );
    assert!(s.docker_calls().is_empty(), "{:#?}", s.docker_calls());
}

#[test]
fn prod_down_reaches_a_leftover_tunnel() {
    // Switching a host from tunnel to LAN must not strand a running tunnel.
    let s = Scratch::new(
        "lan-down",
        &format!("VISIONCLAW_INGRESS=lan\n{SECRETS}{LAN_CORS}"),
    );
    let out = s.launch(&["down", "prod"]);
    assert!(out.status.success(), "{}", transcript(&out));
    let downs: Vec<String> = s
        .docker_calls()
        .into_iter()
        .filter(|c| c.contains(" down --remove-orphans"))
        .collect();
    assert_eq!(downs.len(), 1, "{downs:#?}");
    assert!(downs[0].contains("--profile tunnel"), "{}", downs[0]);
}

/// The `profiles:` list of one top-level service in the compose file.
fn service_profiles(compose: &str, service: &str) -> Vec<String> {
    let header = format!("  {service}:");
    let mut lines = compose
        .lines()
        .skip_while(|l| l.trim_end() != header)
        .skip(1);
    let mut profiles = Vec::new();
    let mut in_profiles = false;
    for line in lines.by_ref() {
        let indent = line.len() - line.trim_start().len();
        if !line.trim().is_empty() && indent <= 2 && !line.trim_start().starts_with('#') {
            break; // next service or top-level key
        }
        let trimmed = line.trim();
        if indent == 4 {
            in_profiles = trimmed == "profiles:";
            continue;
        }
        if in_profiles {
            if let Some(p) = trimmed.strip_prefix("- ") {
                profiles.push(p.trim().to_owned());
            }
        }
    }
    profiles
}

#[test]
fn cloudflared_runs_only_under_the_tunnel_profile() {
    let compose = std::fs::read_to_string(repo_root().join("docker-compose.unified.yml"))
        .expect("read compose file");
    assert_eq!(service_profiles(&compose, "cloudflared"), vec!["tunnel"]);
    let prod = service_profiles(&compose, "visionclaw-production");
    assert!(prod.contains(&"prod".to_owned()), "{prod:?}");
    assert!(!prod.contains(&"tunnel".to_owned()), "{prod:?}");
}

/// Programs called `docker` and `ssh` that stand where the real ones would, and
/// record any call. They are outside the temporary directory, so they run even
/// where that is `noexec`.
struct Recorders(PathBuf);

impl Recorders {
    fn new(tag: &str) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("recorders-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create recorders");
        for name in ["docker", "ssh"] {
            let file = dir.join(name);
            let calls = dir.join("calls");
            std::fs::write(
                &file,
                format!(
                    "#!/bin/sh\necho \"{name} $*\" >> '{}'\nexit 98\n",
                    calls.display()
                ),
            )
            .expect("write recorder");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))
                .expect("make recorder executable");
        }
        Recorders(dir)
    }

    /// A caller's `PATH` with these before everything else.
    fn path(&self) -> String {
        format!(
            "{}:{}",
            self.0.display(),
            std::env::var("PATH").unwrap_or_default()
        )
    }

    /// Nothing was called so far, although a call would have been recorded.
    fn assert_none_called(&self) {
        let calls = self.0.join("calls");
        assert_eq!(std::fs::read_to_string(&calls).unwrap_or_default(), "");
        for name in ["docker", "ssh"] {
            let _ = stand_in_answer(&self.0.join(name)).expect("the recorder runs");
        }
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap_or_default(),
            "docker --stand-in\nssh --stand-in\n"
        );
    }
}

impl Drop for Recorders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_stand_in_that_cannot_run_stops_the_test_before_the_launcher() {
    use std::os::unix::fs::PermissionsExt as _;
    let real = Recorders::new("broken");
    for args in [["down", "prod"], ["up", "prod"]] {
        let s = Scratch::new(
            "broken",
            &format!("VISIONCLAW_INGRESS=lan\n{SECRETS}{LAN_CORS}"),
        );
        let docker = s.0.join("bin/docker");
        std::fs::set_permissions(docker, std::fs::Permissions::from_mode(0o644)).unwrap();
        let why = s.launch_among(&args, &real.path()).unwrap_err();
        assert!(why.contains("does not run"), "{why}");
        assert!(why.contains("Nothing was started"), "{why}");
        assert!(s.docker_calls().is_empty(), "{:#?}", s.docker_calls());
    }
    real.assert_none_called();
}

#[test]
fn the_launcher_cannot_find_the_real_docker_even_without_its_stand_in() {
    let real = Recorders::new("missing");
    let s = Scratch::new(
        "missing",
        &format!("VISIONCLAW_INGRESS=lan\n{SECRETS}{LAN_CORS}"),
    );
    // The stand-in passes the check and is then taken away.
    let path = match armed_path(&s.0, &real.path()) {
        Ok(path) => path,
        Err(why) => panic!("{why}"),
    };
    std::fs::remove_file(s.0.join("bin/docker")).unwrap();
    for args in [["down", "prod"], ["up", "prod"]] {
        let out = s.launch_with_path(&args, &path);
        assert!(!out.status.success(), "{}", transcript(&out));
    }
    real.assert_none_called();
}

/// The relay socket is withdrawn (ADR-2238). The proxy says so itself: left to `location /`, a
/// request for it would be answered by the web application.
#[test]
fn both_proxies_answer_410_for_the_withdrawn_relay_socket() {
    for name in ["nginx.dev.conf", "nginx.production.conf"] {
        let conf = std::fs::read_to_string(repo_root().join(name)).unwrap();
        let block = conf
            .split_once("location = /ws/mcp-relay {")
            .unwrap_or_else(|| panic!("{name}: no exact location for the relay socket"))
            .1;
        let block = block.split_once('}').expect("the location is closed").0;
        assert!(block.contains("return 410;"), "{name}: {block}");
        assert!(!block.contains("proxy_pass"), "{name}: {block}");
    }
}

/// Final review of co-analysis, J1 (ADR-2280, point 9). What the proxy logs outlives an erasure, so
/// neither configuration that passes the API on may log a request to the candidate routes.
#[test]
fn no_proxy_logs_a_request_to_the_candidate_routes() {
    let conf = |name: &str| {
        let conf = std::fs::read_to_string(repo_root().join(name)).unwrap();
        let lines = conf
            .lines()
            .map(|line| line.split('#').next().unwrap().trim());
        lines.collect::<Vec<_>>().join("\n")
    };
    let logs = |conf: &str| -> Vec<String> {
        let logs = conf.lines().filter(|line| line.starts_with("access_log"));
        logs.map(str::to_string).collect()
    };
    let production = logs(&conf("nginx.production.conf"));
    assert!(!production.is_empty());
    assert!(production.iter().all(|log| log == "access_log off;"));

    let dev = conf("nginx.dev.conf");
    let kept: Vec<_> = logs(&dev)
        .into_iter()
        .filter(|log| log != "access_log off;")
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(kept[0].ends_with(" if=$may_be_logged;"), "{kept:?}");
    // Whether the pattern finds every way of writing the path is tested where the server's own
    // log uses the same one (`utils::log_path`).
    let map = dev
        .split_once("map $uri $may_be_logged {")
        .expect("its map")
        .1;
    let map = map.split_once('}').expect("its end").0;
    let entries: Vec<Vec<&str>> = map
        .split(';')
        .map(|entry| entry.split_whitespace().collect())
        .filter(|entry: &Vec<&str>| !entry.is_empty())
        .collect();
    let candidates = "\"~*^/+api/+candidates(/|%|$)\"";
    assert_eq!(entries, [["default", "1"], [candidates, "0"]]);
}
