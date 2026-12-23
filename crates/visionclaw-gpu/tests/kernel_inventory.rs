//! Every GPU kernel has one definition and a caller, so a second copy or an orphan fails here.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Kernels defined and not launched, each with the record that says why it stays.
const KEPT: [(&str, &str); 1] = [("build_compute_mask_kernel", "ADR-2191")];

fn files(dir: &Path, extension: &str, into: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, extension, into);
        } else if path.extension().is_some_and(|e| e == extension) {
            into.push(path);
        }
    }
}

fn code_only(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

fn names(source: &str) -> impl Iterator<Item = &str> {
    source.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
}

#[test]
fn every_kernel_has_one_definition_and_a_caller() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut kernels: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut code = String::new();
    let mut sources = Vec::new();
    files(&root.join("src/cuda_sources"), "cu", &mut sources);
    for path in sources {
        let text = code_only(&fs::read_to_string(&path).unwrap());
        for part in text.split("__global__").skip(1) {
            let head = part.split('(').next().unwrap();
            let name = head.split_whitespace().last().unwrap().to_owned();
            let file = path.file_name().unwrap().to_string_lossy().into_owned();
            kernels.entry(name).or_default().push(file);
        }
        code.push_str(&text);
    }
    assert!(kernels.len() > 40, "found only {} kernels", kernels.len());

    let mut rust = Vec::new();
    files(&root.join("src"), "rs", &mut rust);
    files(&root.join("tests"), "rs", &mut rust);
    files(&root.join("../../src"), "rs", &mut rust);
    for path in rust.iter().filter(|p| !p.ends_with("kernel_inventory.rs")) {
        code.push_str(&code_only(&fs::read_to_string(path).unwrap()));
    }
    let mut uses: BTreeMap<&str, usize> = BTreeMap::new();
    for name in names(&code) {
        *uses.entry(name).or_default() += 1;
    }

    for (name, defined_in) in &kernels {
        assert_eq!(defined_in.len(), 1, "{name} is defined in {defined_in:?}");
        let kept = KEPT.iter().any(|(k, _)| k == name);
        // One use is the definition itself.
        assert!(
            uses[name.as_str()] > 1 || kept,
            "{name} ({}) has no caller",
            defined_in[0]
        );
    }
}
