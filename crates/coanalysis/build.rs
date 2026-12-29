//! Records digests of the source the census is built from, so that a report
//! names the code that produced it even before that code is committed.

#[path = "src/freeze_files.rs"]
mod freeze_files;

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

fn files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).expect("read source directory") {
            files(&entry.expect("read directory entry").path(), out);
        }
    } else {
        out.push(path.to_path_buf());
    }
}

fn digest(roots: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for root in roots {
        println!("cargo:rerun-if-changed={root}");
        let mut found = Vec::new();
        files(Path::new(root), &mut found);
        found.sort();
        for file in found {
            let bytes = fs::read(&file).expect("read source file");
            hasher.update(file.to_string_lossy().as_bytes());
            hasher.update([0]);
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(&bytes);
        }
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn main() {
    let own = digest(&[
        "Cargo.toml",
        "Cargo.lock",
        "build.rs",
        "src",
        "../vault-core/Cargo.toml",
        "../vault-core/src",
    ]);
    let closure = digest(&["../vault/src/closure.rs", "../vault/src/model.rs"]);
    println!("cargo:rustc-env=COANALYSIS_SOURCE_DIGEST={own}");
    println!("cargo:rustc-env=COANALYSIS_CLOSURE_DIGEST={closure}");

    // What `coanalysis freeze` and `coanalysis run` compare (PROTOCOL.md section
    // 12): the code this program is built from, and the toolchain.
    for root in freeze_files::FROZEN {
        println!("cargo:rerun-if-changed=../{root}");
    }
    let code = freeze_files::code_digest(Path::new("..")).expect("read the frozen files");
    println!("cargo:rustc-env=COANALYSIS_CODE_DIGEST={code}");
    let rustc = std::env::var("RUSTC").expect("cargo sets RUSTC");
    let version = std::process::Command::new(rustc)
        .arg("-vV")
        .output()
        .expect("run rustc");
    let version = String::from_utf8(version.stdout).expect("rustc prints text");
    let line = version.lines().collect::<Vec<_>>().join("; ");
    println!("cargo:rustc-env=COANALYSIS_TOOLCHAIN={line}");

    // How it is compiled, as far as cargo says.
    let set = |name: &str| std::env::var(name).unwrap_or_default();
    let flags = set("CARGO_ENCODED_RUSTFLAGS").replace('\x1f', " ");
    let build = format!(
        "{} for {}; optimisation {}; target features {}; flags {}",
        set("PROFILE"),
        set("TARGET"),
        set("OPT_LEVEL"),
        set("CARGO_CFG_TARGET_FEATURE"),
        if flags.is_empty() { "none" } else { &flags },
    );
    println!("cargo:rustc-env=COANALYSIS_BUILD={build}");
}
