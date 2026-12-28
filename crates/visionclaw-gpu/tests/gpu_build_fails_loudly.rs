//! A GPU build that cannot compile its CUDA code stops, and a server without its kernels says so.
//!
//! Both tests compile the real source (`build.rs`, `ptx_loader.rs`) with `rustc` and run it with a
//! fake `nvcc` first on `PATH`. They need no CUDA toolkit and no GPU.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use visionclaw_gpu::ptx_policy::REQUIRED_UNIFIED_SYMBOLS;

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

/// Writes down each call, fails for the source file named in `FAKE_NVCC_FAILS_ON` when asked for a
/// native object (in `FAKE_NVCC_FAILS_PTX` when asked for PTX), and otherwise writes the output file
/// it was asked for.
const FAKE_NVCC: &str = r#"#!/bin/sh
echo "$*" >> "$FAKE_NVCC_CALLS"
mode= out= src= prev=
for a in "$@"; do
  [ "$prev" = -o ] && out=$a
  case $a in -ptx|-c|-dlink) mode=$a;; *.cu) src=${a##*/};; esac
  prev=$a
done
if { [ "$mode" = -c ] && [ "$src" = "$FAKE_NVCC_FAILS_ON" ]; } ||
   { [ "$mode" = -ptx ] && [ "$src" = "$FAKE_NVCC_FAILS_PTX" ]; }; then
  echo "host_config.h: error: unsupported GNU version" >&2
  echo "1 error generated" >&2
  exit 2
fi
if [ "$mode" = -ptx ]; then cp "$FAKE_PTX" "$out"; else : > "$out"; fi
"#;

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bin")).unwrap();
        let nvcc = dir.join("bin/nvcc");
        fs::write(&nvcc, FAKE_NVCC).unwrap();
        fs::set_permissions(&nvcc, fs::Permissions::from_mode(0o755)).unwrap();
        let kernels: String = REQUIRED_UNIFIED_SYMBOLS
            .iter()
            .map(|k| format!(".visible .entry {k}()\n"))
            .collect();
        fs::write(
            dir.join("fake.ptx"),
            format!(".version 9.0\n.target sm_75\n{kernels}"),
        )
        .unwrap();
        Sandbox(dir)
    }

    fn rustc(&self, source: &Path, output: &str, extra: &[&str]) -> PathBuf {
        let output = self.0.join(output);
        let built = Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into()))
            .args(["--edition", "2021", "--cap-lints", "allow", "-o"])
            .arg(&output)
            .arg(source)
            .args(extra)
            .current_dir(&self.0)
            .env("CARGO_MANIFEST_DIR", &self.0)
            .env_remove("PAGERANK_PTX_PATH")
            .env_remove("PAGERANK_PTX_TAG")
            .output()
            .expect("rustc runs");
        assert!(built.status.success(), "{}", text(&built.stderr));
        output
    }

    /// A command that finds the fake `nvcc` before any real one.
    fn command(&self, program: &Path) -> Command {
        let path = std::env::var("PATH").unwrap_or_default();
        let mut command = Command::new(program);
        command
            .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
            .env("FAKE_NVCC_CALLS", self.0.join("calls"))
            .env("FAKE_PTX", self.0.join("fake.ptx"))
            .env_remove("FAKE_NVCC_FAILS_PTX");
        command
    }

    /// Runs the crate's build script as cargo would.
    fn build(&self, script: &Path, gpu: bool, fails_on: &str) -> Output {
        let mut command = self.build_command(script, gpu, fails_on);
        command.output().expect("the build script starts")
    }

    fn build_command(&self, script: &Path, gpu: bool, fails_on: &str) -> Command {
        let mut command = self.command(script);
        command
            .current_dir(CRATE)
            .env("OUT_DIR", &self.0)
            .env("CUDA_PATH", &self.0)
            .env("CUDA_ARCH", "75")
            .env("FAKE_NVCC_FAILS_ON", fails_on)
            .env_remove("CARGO_FEATURE_GPU");
        if gpu {
            command.env("CARGO_FEATURE_GPU", "1");
        }
        command
    }

    fn nvcc_was_called(&self) -> bool {
        self.0.join("calls").exists()
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn a_gpu_build_stops_when_nvcc_cannot_compile_a_linked_file() {
    let sandbox = Sandbox::new("native-objects");
    let script = sandbox.rustc(&Path::new(CRATE).join("build.rs"), "build-script", &[]);

    // The fake is good enough for a whole build, so a failure below has one cause.
    let good = sandbox.build(&script, true, "");
    assert!(good.status.success(), "{}", text(&good.stderr));
    assert!(text(&good.stdout).contains("rustc-link-lib=static=thrust_wrapper"));

    for source in [
        "thrust_sort.cu",
        "pagerank.cu",
        "gpu_connected_components.cu",
    ] {
        let build = sandbox.build(&script, true, source);
        let (out, err) = (text(&build.stdout), text(&build.stderr));
        assert!(
            !build.status.success(),
            "nvcc failed on {source} and the build carried on:\n{out}"
        );
        assert!(!out.contains("rustc-link-lib=static=thrust_wrapper"));
        // What failed, what nvcc said, and what to change.
        for part in [source, "exit 2", "unsupported GNU version", "NVCC_CCBIN"] {
            assert!(err.contains(part), "{part:?} is not in:\n{err}");
        }
    }
}

#[test]
fn a_ptx_module_that_does_not_compile_stops_the_build_whatever_lies_about() {
    let sandbox = Sandbox::new("failing-ptx");
    let script = sandbox.rustc(&Path::new(CRATE).join("build.rs"), "build-script", &[]);
    // A usable PTX file left where builds used to look for one.
    let left = sandbox.0.join("src/ptx");
    fs::create_dir_all(&left).unwrap();
    fs::copy(sandbox.0.join("fake.ptx"), left.join("semantic_forces.ptx")).unwrap();

    let mut command = sandbox.build_command(&script, true, "");
    command
        .current_dir(&sandbox.0)
        .env("FAKE_NVCC_FAILS_PTX", "semantic_forces.cu");
    let build = command.output().expect("the build script starts");

    let (out, err) = (text(&build.stdout), text(&build.stderr));
    assert!(!build.status.success(), "a stale PTX stood in:\n{out}");
    for part in ["semantic_forces.cu", "exit 2", "unsupported GNU version"] {
        assert!(err.contains(part), "{part:?} is not in:\n{err}");
    }
}

#[test]
fn a_gpu_build_without_nvcc_stops_at_the_first_kernel_whatever_lies_about() {
    let sandbox = Sandbox::new("no-nvcc");
    let script = sandbox.rustc(&Path::new(CRATE).join("build.rs"), "build-script", &[]);
    // Usable PTX for every module, where builds used to look for a stand-in.
    let left = sandbox.0.join("src/ptx");
    fs::create_dir_all(&left).unwrap();
    for module in [
        "visionclaw_unified",
        "gpu_clustering_kernels",
        "semantic_forces",
        "pagerank",
    ] {
        fs::copy(
            sandbox.0.join("fake.ptx"),
            left.join(format!("{module}.ptx")),
        )
        .unwrap();
    }

    let mut command = sandbox.build_command(&script, true, "");
    command
        .current_dir(&sandbox.0)
        .env("PATH", sandbox.0.join("empty"));
    let build = command.output().expect("the build script starts");

    let (out, err) = (text(&build.stdout), text(&build.stderr));
    assert!(!build.status.success(), "a stale PTX stood in:\n{out}");
    for part in [
        "visionclaw_unified.cu",
        "nvcc could not be launched",
        "CUDA toolkit",
    ] {
        assert!(err.contains(part), "{part:?} is not in:\n{err}");
    }
}

#[test]
fn a_build_without_the_gpu_feature_never_calls_nvcc() {
    let sandbox = Sandbox::new("no-gpu-feature");
    let script = sandbox.rustc(&Path::new(CRATE).join("build.rs"), "build-script", &[]);
    let build = sandbox.build(&script, false, "thrust_sort.cu");
    assert!(build.status.success(), "{}", text(&build.stderr));
    assert!(!text(&build.stdout).contains("rustc-link-lib"));
    assert!(!sandbox.nvcc_was_called());
}

#[test]
fn a_server_without_its_kernels_names_every_place_it_looked() {
    // The loader as a deployed server has it when the build's own PTX files are gone.
    let sandbox = Sandbox::new("no-ptx");
    let dir = &sandbox.0;
    fs::write(
        dir.join("log.rs"),
        "#[macro_export] macro_rules! info { ($($t:tt)*) => { eprintln!($($t)*) } }\n\
         #[macro_export] macro_rules! warn { ($($t:tt)*) => { eprintln!($($t)*) } }\n",
    )
    .unwrap();
    sandbox.rustc(
        &dir.join("log.rs"),
        "liblog.rlib",
        &["--crate-type", "rlib", "--crate-name", "log"],
    );
    fs::write(
        dir.join("main.rs"),
        format!(
            "#[path = \"{CRATE}/src/ptx_policy.rs\"] pub mod ptx_policy;\n\
             #[path = \"{CRATE}/src/ptx_loader.rs\"] pub mod ptx_loader;\n\
             fn main() {{\n\
                 if let Err(e) = ptx_loader::load_ptx_module_sync(ptx_loader::PTXModule::Pagerank) {{\n\
                     println!(\"{{e}}\");\n\
                     std::process::exit(1);\n\
                 }}\n\
             }}\n"
        ),
    )
    .unwrap();
    let loader = sandbox.rustc(
        &dir.join("main.rs"),
        "loader",
        &["--extern", "log=liblog.rlib"],
    );

    for docker in [false, true] {
        let mut command = sandbox.command(&loader);
        command.current_dir(dir).env_remove("PAGERANK_PTX_PATH");
        command.env_remove("DOCKER_ENV");
        if docker {
            command.env("DOCKER_ENV", "1");
        }
        let run = command.output().unwrap();
        let error = text(&run.stdout);
        assert_eq!(run.status.code(), Some(1), "{error}{}", text(&run.stderr));
        for part in [
            "Pagerank",
            "/app/src/utils/ptx/pagerank.ptx",
            "Rebuild the server",
        ] {
            assert!(error.contains(part), "{part:?} is not in: {error}");
        }
        assert!(
            !sandbox.nvcc_was_called(),
            "the server ran nvcc: kernels are compiled by the build only"
        );
    }
}
