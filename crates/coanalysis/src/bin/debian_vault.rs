//! Writes the vault of `PROTOCOL-debian.md` section 2 from Debian's two lists.

use std::path::Path;
use std::process::{Command, ExitCode};

use coanalysis::debian;
use sha2::{Digest, Sha256};

/// The registered files: name and SHA-256.
const FILES: [(&str, &str); 2] = [
    (
        "Packages.xz",
        "9e0b5aabb2465b3d2e7a7fe27f9913846277833f7a2826e7767acccff5b588c5",
    ),
    (
        "Translation-en.xz",
        "a3d4a0bfd8e9242810b0885eda7c1a6e05dac15b333ddbaab03ba56f2dfa4bf0",
    ),
];

fn unpacked(folder: &Path, (name, digest): (&str, &str)) -> Result<String, String> {
    let path = folder.join(name);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let found: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if found != digest {
        return Err(format!("{name} is not the registered file"));
    }
    let out = Command::new("xz").arg("-dc").arg(&path).output();
    let out = out.map_err(|e| format!("xz: {e}"))?;
    if !out.status.success() {
        return Err(format!("xz could not read {name}"));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

fn run() -> Result<(), String> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [lists, out] = &arguments[..] else {
        return Err("usage: debian_vault <folder of the two lists> <empty folder>".into());
    };
    let [packages, texts] = FILES.map(|file| unpacked(Path::new(lists), file));
    let sources = debian::read(&packages?, &texts?);
    debian::write(&sources, Path::new(out)).map_err(|e| e.to_string())?;
    println!("{} pages", sources.len());
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("debian_vault: {error}");
            ExitCode::FAILURE
        }
    }
}
