// The files a freeze covers (`PROTOCOL.md` section 12). Compiled into the crate
// and into its build script, so that a program and the sources beside it can be
// compared. Paths are relative to `crates/`.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Files and directories covered, relative to `crates/`.
pub const FROZEN: [&str; 11] = [
    "coanalysis/Cargo.lock",
    "coanalysis/Cargo.toml",
    "coanalysis/PROTOCOL-debian.md",
    "coanalysis/PROTOCOL.md",
    "coanalysis/build.rs",
    "coanalysis/src",
    "coanalysis/tests",
    "vault-core/Cargo.toml",
    "vault-core/src",
    "vault/Cargo.toml",
    "vault/src",
];

fn collect(path: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if path.is_dir() {
        for entry in std::fs::read_dir(path)? {
            collect(&entry?.path(), out)?;
        }
    } else {
        out.push(path.to_path_buf());
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 over the lines `<SHA-256 of the file>  <path>\n` of every file
/// covered, sorted by path. `crates` is the directory `crates/`.
///
/// # Errors
/// If a file cannot be read.
pub fn code_digest(crates: &Path) -> std::io::Result<String> {
    let mut found = Vec::new();
    for root in FROZEN {
        collect(&crates.join(root), &mut found)?;
    }
    let mut lines = Vec::with_capacity(found.len());
    for file in found {
        let path = file.strip_prefix(crates).unwrap_or(&file);
        let path = path.to_string_lossy().replace('\\', "/");
        lines.push((path, hex(&Sha256::digest(std::fs::read(&file)?))));
    }
    lines.sort();
    let mut hasher = Sha256::new();
    for (path, digest) in lines {
        hasher.update(format!("{digest}  {path}\n"));
    }
    Ok(hex(&hasher.finalize()))
}
