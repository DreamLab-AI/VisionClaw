//! Records digests of the source the census is built from, so that a report
//! names the code that produced it even before that code is committed.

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
}
