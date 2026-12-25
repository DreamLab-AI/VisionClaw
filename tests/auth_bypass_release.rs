//! What keeps the development sign-in shortcuts out of a release build (ADR-06 §D1, D2, D11,
//! resolution T2 §V1-V4, ADR-2037).
//!
//! The shortcuts and their release stubs are chosen when compiling, so a test in a development
//! build cannot call the stubs. These tests read the source instead: each shortcut must have a
//! release version that refuses. That finds a shortcut or stub that was moved, renamed or changed.
//! It says nothing about what a build does with them: another `cfg` at the call, a changed release
//! profile or a new default feature needs a real release build to show.
//!
//! GitHub's jobs do not run this file; whoever tests the server's `tests/` folder does.

const DEV: &str = "#[cfg(any(debug_assertions, feature = \"dev-auth\"))]\n";
const RELEASE: &str = "#[cfg(not(any(debug_assertions, feature = \"dev-auth\")))]\n";

/// Assert that `signature` is there twice, for development and for release, and that the release
/// version has `body` and nothing else.
fn assert_stubbed(source: &str, signature: &str, body: &str) {
    let versions = |cfg: &str| {
        let inlined = format!("{cfg}#[inline(always)]\n{signature}");
        source.matches(&format!("{cfg}{signature}")).count() + source.matches(&inlined).count()
    };
    assert_eq!(versions(DEV), 1, "development only: {signature}");
    assert_eq!(versions(RELEASE), 1, "for release: {signature}");
    assert_eq!(
        source.matches(signature).count(),
        2,
        "no third: {signature}"
    );
    let last = source.rfind(signature).unwrap() + signature.len();
    let stub = format!(" {{\n    {body}\n}}\n");
    assert!(source[last..].starts_with(&stub), "the stub of {signature}");
}

#[test]
fn each_sign_in_shortcut_is_refused_in_a_release_build() {
    let extractor = include_str!("../src/settings/auth_extractor.rs");
    assert!(!extractor.contains("SETTINGS_AUTH_BYPASS"));
    let socket = include_str!("../src/handlers/socket_flow_handler/http_handler.rs");
    assert_stubbed(
        socket,
        "pub(crate) fn is_insecure_defaults_allowed() -> bool",
        "false",
    );
    let auth = include_str!("../src/utils/auth.rs");
    assert_stubbed(auth, "pub fn dev_full_bypass_active() -> bool", "false");
    // The stub names its argument differently.
    assert!(extractor.contains(&format!("{DEV}fn try_dev_bypass(req")));
    let stub =
        "fn try_dev_bypass(_req: &HttpRequest) -> Option<AuthenticatedUser> {\n    None\n}\n";
    let there = [RELEASE.to_string(), format!("{RELEASE}#[inline(always)]\n")];
    let there = there.map(|cfg| extractor.matches(&format!("{cfg}{stub}")).count());
    assert_eq!(there.iter().sum::<usize>(), 1);
    assert_eq!(extractor.matches("fn try_dev_bypass(").count(), 2);
}

#[test]
fn a_release_build_refuses_to_start_with_a_development_setting() {
    let source = include_str!("../src/main.rs");
    let from = source
        .find(&format!("{RELEASE}fn enforce_release_env_hygiene() {{\n"))
        .expect("the release version");
    let check = &source[from..];
    let check = &check[..check.find("\n}\n").unwrap()];
    for part in [
        "--allow-skip-auth is not available in release builds",
        "std::process::exit(1)",
        "for var in FORBIDDEN_DEV_VARS {",
        "std::process::exit(2)",
    ] {
        assert!(check.contains(part), "{part}");
    }
    assert!(
        source.contains("\n    enforce_release_env_hygiene();\n"),
        "main calls it"
    );
    let refused = visionclaw_server::config::security_profile::FORBIDDEN_DEV_VARS;
    for variable in [
        "SETTINGS_AUTH_BYPASS",
        "ALLOW_INSECURE_DEFAULTS",
        "VISIONCLAW_DEV_MODE",
        "DEV_AUTH_LOOPBACK",
    ] {
        assert!(refused.contains(&variable), "{variable}");
    }
}

// =====================================================================
// Sanity: ensure the Cargo feature itself is declared.
// =====================================================================

#[test]
fn cargo_toml_declares_dev_auth_feature() {
    let cargo = include_str!("../Cargo.toml");
    assert!(
        cargo.contains("dev-auth = []"),
        "Cargo.toml must declare the dev-auth feature"
    );
    assert!(
        cargo.contains("ADR-06"),
        "Cargo.toml must reference ADR-06 in the dev-auth feature comment"
    );
}

// =====================================================================
// Bonus V4 from resolution T2: no `std::env::var` reads of bypass vars
// outside `#[cfg(...)]` blocks. Source-grep contract.
// =====================================================================

#[test]
fn v4_no_runtime_env_reads_of_bypass_vars() {
    // Walk the AUTH-SURFACE subset of src/ and assert that any line containing
    // both `std::env::var(` and one of the suspect names is inside a
    // `#[cfg(any(debug_assertions, feature = "dev-auth"))]` block OR a comment.
    //
    // Scope: src/main.rs, src/middleware/, src/settings/, src/utils/auth.rs, src/handlers/socket_flow_handler/.
    //
    // OUT OF SCOPE (Phase 2.5): src/adapters/neo4j_*.rs and src/bin/sync_*.rs
    // also read ALLOW_INSECURE_DEFAULTS as a Neo4j password-default-credentials
    // fallback. That is sibling bypass surface but not the auth surface this
    // ADR targets. It belongs to a future phase (Section 11 / persistence).
    use std::path::PathBuf;

    fn walk(dir: &PathBuf, hits: &mut Vec<String>, in_scope: &dyn Fn(&PathBuf) -> bool) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, hits, in_scope);
                } else if path.extension().and_then(|s| s.to_str()) == Some("rs") && in_scope(&path)
                {
                    let content = match std::fs::read_to_string(&path) {
                        Ok(c) => c,
                        Err(_) => continue,
                    };
                    // Track cfg-gating state line by line.
                    let mut in_dev_cfg_block = false;
                    let mut brace_depth_at_cfg = 0usize;
                    let mut brace_depth = 0usize;
                    for (lineno, line) in content.lines().enumerate() {
                        let trimmed = line.trim_start();
                        if trimmed.starts_with("//") {
                            continue;
                        }
                        // Naive cfg-block tracking — a line starting with
                        // `#[cfg(any(debug_assertions, feature = "dev-auth"))]`
                        // opens a dev-only block until the matching brace closes.
                        if trimmed
                            .starts_with("#[cfg(any(debug_assertions, feature = \"dev-auth\"))]")
                        {
                            in_dev_cfg_block = true;
                            brace_depth_at_cfg = brace_depth;
                            continue;
                        }
                        // Track braces.
                        for c in line.chars() {
                            if c == '{' {
                                brace_depth += 1;
                            } else if c == '}' {
                                brace_depth = brace_depth.saturating_sub(1);
                                if in_dev_cfg_block && brace_depth == brace_depth_at_cfg {
                                    in_dev_cfg_block = false;
                                }
                            }
                        }
                        // Now check for forbidden reads.
                        if (line.contains("env::var(") || line.contains("env::var_os("))
                            && (line.contains("SETTINGS_AUTH_BYPASS")
                                || line.contains("ALLOW_INSECURE_DEFAULTS")
                                || line.contains("VISIONCLAW_DEV_MODE"))
                            && !in_dev_cfg_block
                        {
                            // Permitted: inside the D11 enforce_release_env_hygiene
                            // function which is itself `#[cfg(not(...))]`.
                            // Detect this via the `enforce_release_env_hygiene`
                            // marker appearing earlier in the file.
                            // Simpler heuristic: also permit if path is main.rs
                            // AND line is part of the FORBIDDEN_DEV_VARS scan loop.
                            let path_str = path.to_string_lossy().to_string();
                            if path_str.ends_with("src/main.rs") {
                                // The D11 scan loop reads via `std::env::var(var)`
                                // where `var` is a `&str` from `FORBIDDEN_DEV_VARS`, NOT
                                // a literal. So a literal hit here is a regression.
                                hits.push(format!("{}:{}: {}", path_str, lineno + 1, line.trim()));
                            } else {
                                hits.push(format!("{}:{}: {}", path_str, lineno + 1, line.trim()));
                            }
                        }
                    }
                }
            }
        }
    }

    let in_scope = |path: &PathBuf| -> bool {
        let s = path.to_string_lossy().replace('\\', "/");
        // Match both absolute and relative (cargo test invokes from crate root).
        s.ends_with("src/main.rs")
            || s.contains("src/middleware/")
            || s.contains("src/settings/")
            || s.ends_with("src/utils/auth.rs")
            || s.contains("src/handlers/socket_flow_handler/")
    };

    let mut hits = Vec::new();
    walk(&PathBuf::from("src"), &mut hits, &in_scope);
    assert!(
        hits.is_empty(),
        "Runtime reads of bypass env vars outside #[cfg] blocks (forbidden by resolution T2 §V4):\n{}",
        hits.join("\n")
    );
}
