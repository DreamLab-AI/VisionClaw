//! Every place this workspace starts another process, with what starts it and who can.
//!
//! `/api/health/mcp/*` once ran `docker exec` for a caller who had not signed in, and nobody had
//! a list to notice it on. This scan fails when a file gains or loses a process spawn, so a new
//! one is a decision written down here, not a line in a diff.
//!
//! It reads source text only: no build, no network.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// `(file, number of spawns, what runs, when, and who can cause it)`. None is reachable from an
/// HTTP request that has not been authorised, and none takes an argument from one.
const SPAWNS: &[(&str, usize, &str)] = &[
    // The server.
    (
        "crates/visionclaw-gpu/src/ptx_loader.rs",
        2,
        "nvidia-smi when the GPU actors start and load their kernels; fixed arguments",
    ),
    (
        "src/services/corpus_source/history.rs",
        1,
        "git log over the operator's own vault in a corpus sync, run at start-up or by an \
         administrator (/api/admin/sync); its paths come from the environment",
    ),
    // Command-line tools, run by the person at the terminal.
    (
        "crates/vault/src/build/generation.rs",
        3,
        "git revision of the vault being built (two), and a test fixture (one)",
    ),
    (
        "crates/vault-core/src/history.rs",
        4,
        "git over the vault that `vault verify`, `vault apply` and `vault propose --whole-page` \
         check, for one page by its literal file name, without git's own environment variables \
         (one), and test fixtures (three). The server links it and never runs it",
    ),
    (
        "crates/visionclaw-splat/src/bin/splat_admit.rs",
        1,
        "the converter the operator names with --tool",
    ),
    (
        "crates/coanalysis/src/run/ledger.rs",
        1,
        "git over the checkout that `coanalysis run`, `crashed`, `publish` and `screen` log to, \
         run by the person making the registered run; fixed subcommands, and the file names are \
         the runner's own. The server does not link this crate",
    ),
    (
        "crates/coanalysis/src/run/ledger/source.rs",
        2,
        "git over a folder that `coanalysis fusion` is given, to see whether it is a clone of the \
         corpus (one), run by the person making the test; fixed subcommands. And a test fixture \
         (one). The server does not link this crate",
    ),
    (
        "crates/coanalysis/src/screen/runner.rs",
        1,
        "the `claude` program, once for each question of the screen by language models, by \
         `model-caller`, run by the person making the screen; fixed flags that leave it no tool, \
         server, hook or memory, a cleared environment, and the frozen prompt as an argument. The \
         server does not link this crate",
    ),
    // Builds.
    ("build.rs", 1, "git revision stamped into the binary"),
    (
        "crates/visionclaw-gpu/build.rs",
        4,
        "nvidia-smi, nvcc and ar to compile the kernels",
    ),
    (
        "crates/coanalysis/build.rs",
        1,
        "rustc -vV, the compiler cargo names in RUSTC, for the toolchain line of the freeze",
    ),
    // Test code inside a source file.
    (
        "crates/visionclaw-backup/src/regular.rs",
        1,
        "mkfifo, to put a pipe in the unit test's own temporary folder; the backup tool and the \
         server start nothing from this file",
    ),
    (
        "crates/visionclaw-gpu/src/test_device.rs",
        1,
        "the test binary itself without a visible card, to see a GPU test fail when one is asked for",
    ),
    (
        "src/config/security_profile.rs",
        1,
        "the test binary itself, with a value that is not UTF-8 in its environment",
    ),
    (
        "src/handlers/socket_flow_handler/layout_engine_tests.rs",
        1,
        "the test binary itself, with a data folder of its own",
    ),
    (
        "src/services/github_pr_service.rs",
        2,
        "git hash-object, to check our blob hash in a unit test",
    ),
    (
        "src/services/proposal_spine.rs",
        1,
        "the test binary itself, to read the signature setting where no other test sees it",
    ),
    (
        "src/services/role_store.rs",
        1,
        "the test binary itself, as the second process in the role-change race tests",
    ),
    (
        "src/services/speech_service.rs",
        2,
        "the test binary itself: to read the log of a spoken task in the test that it stays out, \
         and behind a proxy that must not get the words",
    ),
    (
        "src/services/vault_apply.rs",
        1,
        "git, to keep the throwaway vault of the unit tests under version control",
    ),
    (
        "src/utils/unified_gpu_compute/lifecycle_gpu_tests.rs",
        1,
        "the test binary itself, because the fault it tests for (dropping the last GPU engine) \
         would kill the whole test run",
    ),
];

const SPAWN_CALLS: &[&str] = &["Command::new(", "libc::fork(", "libc::exec", ".exec()"];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the crate sits two levels below the root")
        .to_path_buf()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            // `tests/` never ships; `vendor/` is third-party source.
            if !matches!(name.as_str(), "tests" | "target" | "vendor" | "fuzz") {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_process_spawn_is_listed_with_its_reason() {
    let root = repo_root();
    let mut files = vec![root.join("build.rs")];
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("crates"), &mut files);
    assert!(files.len() > 300, "only {} files scanned", files.len());

    let mut found = BTreeMap::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        let count: usize = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .map(|line| SPAWN_CALLS.iter().filter(|c| line.contains(*c)).count())
            .sum();
        if count > 0 {
            let name = file.strip_prefix(&root).unwrap().to_str().unwrap();
            found.insert(name.to_owned(), count);
        }
    }
    let listed: BTreeMap<String, usize> = SPAWNS
        .iter()
        .map(|(file, count, _)| (file.to_string(), *count))
        .collect();
    assert_eq!(
        found, listed,
        "a process spawn was added or removed: say here what it runs and who can cause it"
    );
}

/// What the list calls test code in a source file is that: the file's test module, which ends with
/// the file, holds every spawn, so none is compiled into the server.
#[test]
fn a_spawn_listed_as_test_code_stays_in_the_test_module() {
    for name in [
        "crates/visionclaw-backup/src/regular.rs",
        "src/config/security_profile.rs",
        "src/services/github_pr_service.rs",
        "src/services/proposal_spine.rs",
        "src/services/vault_apply.rs",
        "src/services/role_store.rs",
        "src/services/speech_service.rs",
    ] {
        let text = fs::read_to_string(repo_root().join(name)).unwrap();
        let (shipped, tests) = text
            .split_once("\n#[cfg(test)]\nmod tests {\n")
            .or_else(|| text.split_once("\n#[cfg(test)]\npub(crate) mod tests {\n"))
            .unwrap_or_else(|| panic!("{name}: no test module"));
        let spawns = |code: &str| {
            code.lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .any(|line| SPAWN_CALLS.iter().any(|call| line.contains(call)))
        };
        assert!(!spawns(shipped), "{name}: a spawn outside the test module");
        assert!(spawns(tests), "{name}: listed, but its tests start nothing");
        let end = tests.find("\n}\n").map(|at| at + 3);
        assert_eq!(end, Some(tests.len()), "{name}: code after the test module");
    }
}
