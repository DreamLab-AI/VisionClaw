//! Parity of `names` with the corpus repository's `collision_lint.py`, over
//! every title and alias of a snapshot. It needs the private snapshot, so it is
//! ignored by default:
//!
//! ```text
//! COANALYSIS_SNAPSHOT=<dir> cargo test --test parity -- --ignored --nocapture
//! ```
//!
//! Only counts are printed.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use coanalysis::corpus::Snapshot;
use coanalysis::names::{lint_verdict, load_allow, norm};

/// Reads names as JSON on stdin; writes the lint's keys and allow-list.
const PYTHON: &str = r"
import sys, json
root = sys.argv[1]
sys.path.append(root + '/scripts/ontology-hygiene')
import os, collision_lint as lint
os.chdir(root)
names = json.load(sys.stdin)
json.dump({'norm': [lint.norm(n) for n in names],
           'allow': sorted(sorted(p) for p in lint.load_allow())}, sys.stdout)
";

#[test]
#[ignore = "needs the private corpus snapshot in COANALYSIS_SNAPSHOT"]
fn folding_and_allow_list_match_the_python() {
    let root = PathBuf::from(
        std::env::var("COANALYSIS_SNAPSHOT").expect("set COANALYSIS_SNAPSHOT to the snapshot"),
    );
    let snapshot = Snapshot::load(&root).expect("load snapshot");
    let mut names = BTreeSet::new();
    let pages: Vec<_> = snapshot
        .vault
        .pages
        .iter()
        .map(|p| (p.id.clone(), p.title(), p.frontmatter.strings("aliases")))
        .collect();
    for (stem, title, aliases) in &pages {
        names.insert(stem.clone());
        names.insert(title.clone());
        names.extend(aliases.iter().cloned());
    }
    let names: Vec<String> = names.into_iter().collect();

    let mut child = Command::new("python3")
        .args(["-I", "-B", "-c", PYTHON])
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("run python3");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(&serde_json::to_vec(&names).expect("serialise names"))
        .expect("send names");
    let output = child.wait_with_output().expect("python finishes");
    assert!(output.status.success(), "python failed");
    let python: serde_json::Value = serde_json::from_slice(&output.stdout).expect("python JSON");

    let keys = python["norm"].as_array().expect("norm list");
    assert_eq!(keys.len(), names.len());
    let differences = names
        .iter()
        .zip(keys)
        .filter(|(name, key)| Some(norm(name).as_str()) != key.as_str())
        .count();
    println!(
        "names compared: {}; differences: {differences}",
        names.len()
    );
    assert_eq!(differences, 0);

    let allow = load_allow(&snapshot.allow_list);
    let theirs: Vec<Vec<String>> =
        serde_json::from_value(python["allow"].clone()).expect("allow list");
    let ours: Vec<Vec<String>> = allow
        .iter()
        .map(|(a, b)| {
            let mut pair = vec![a.clone(), b.clone()];
            pair.dedup();
            pair
        })
        .collect();
    println!("allow-list pairs: {}", ours.len());
    assert_eq!(ours, theirs);

    let verdict = lint_verdict(
        pages.iter().map(|(s, _, a)| (s.as_str(), a.as_slice())),
        &allow,
    );
    println!(
        "lint replica: {} title variants, {} alias collisions",
        verdict.title_variants.len(),
        verdict.alias_collisions.len()
    );
}
