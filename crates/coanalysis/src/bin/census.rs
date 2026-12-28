//! `census`: write the public counts and the private lists for one snapshot.
//!
//! ```text
//! census --snapshot <dir> --corpus-commit <sha> --vault-commit <sha> \
//!        --public-out <dir> --private-out <dir> [--seed <n>]
//! ```
//!
//! The snapshot is only read. The private directory must be outside every git
//! work tree and outside the snapshot.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

use coanalysis::census::{output_digest, Census, Parameters};
use coanalysis::corpus::Snapshot;
use coanalysis::{inferred, report};

const DEFAULT_SEED: u64 = 2276;

fn arguments() -> Result<BTreeMap<String, String>, String> {
    let mut args = std::env::args().skip(1);
    let mut out = BTreeMap::new();
    while let Some(flag) = args.next() {
        let name = flag
            .strip_prefix("--")
            .filter(|f| {
                [
                    "snapshot",
                    "corpus-commit",
                    "vault-commit",
                    "public-out",
                    "private-out",
                    "seed",
                ]
                .contains(f)
            })
            .ok_or_else(|| format!("unknown argument {flag}"))?;
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        out.insert(name.to_owned(), value);
    }
    Ok(out)
}

/// Create `dir` and return its canonical path.
fn prepare(dir: &str) -> Result<PathBuf, Box<dyn Error>> {
    std::fs::create_dir_all(dir)?;
    Ok(Path::new(dir).canonicalize()?)
}

fn write(dir: &Path, name: &str, text: &str) -> Result<(), Box<dyn Error>> {
    std::fs::write(dir.join(name), text)?;
    println!("{}  {name}", output_digest(name, text.as_bytes()));
    Ok(())
}

fn run() -> Result<(), Box<dyn Error>> {
    let args = arguments()?;
    let required = |name: &str| {
        args.get(name)
            .ok_or_else(|| format!("--{name} is required"))
    };
    let root = Path::new(required("snapshot")?).canonicalize()?;
    let public_out = prepare(required("public-out")?)?;
    let private_out = prepare(required("private-out")?)?;
    if private_out.starts_with(&root) || public_out.starts_with(&root) {
        return Err("output must not be inside the snapshot".into());
    }
    if private_out.ancestors().any(|d| d.join(".git").exists()) {
        return Err("the private output must not be inside a git work tree".into());
    }
    let parameters = Parameters {
        corpus_commit: required("corpus-commit")?.clone(),
        community_seed: args.get("seed").map_or(Ok(DEFAULT_SEED), |s| s.parse())?,
    };
    let snapshot = Snapshot::load(&root)?;
    let mut census = Census::take(&snapshot, &parameters)?;
    let vocabulary = vault_core::Vocabulary::load(root.join("ontology/vocabulary.yaml"))?;
    census.public["inferred"] = serde_json::to_value(inferred::count(
        &snapshot.vault,
        &vocabulary,
        required("vault-commit")?,
    ))?;
    let json = serde_json::to_string_pretty(&census.public)? + "\n";
    write(&public_out, "census.json", &json)?;
    write(&public_out, "census.md", &report::markdown(&census.public))?;
    let lists = serde_json::to_string_pretty(&census.private)? + "\n";
    write(&private_out, "census-lists.json", &lists)?;
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("census: {e}");
        std::process::exit(1);
    }
}
