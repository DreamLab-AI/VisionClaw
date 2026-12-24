//! Every kernel name the server looks up is an entry in the PTX module it is looked up in.
//!
//! A wrong name is otherwise found only when that launch is first reached on a GPU. This
//! reads the server's lookup sites and the PTX this build produced, so it needs no device.
#![cfg(feature = "gpu")]

use std::fs;
use std::path::Path;

const HOST: &str = "../../src/utils/unified_gpu_compute";

const UNIFIED: (&str, &str) = ("unified", env!("VISIONCLAW_UNIFIED_PTX_PATH"));
const CLUSTERING: (&str, &str) = ("clustering", env!("GPU_CLUSTERING_KERNELS_PTX_PATH"));
const SEMANTIC: (&str, &str) = ("semantic", env!("SEMANTIC_FORCES_PTX_PATH"));

/// The module a lookup's receiver holds. A new receiver name must be added here.
fn module_of(file: &str, receiver: &str) -> (&'static str, &'static str) {
    match (file, receiver) {
        ("semantic.rs", "module" | "m") => SEMANTIC,
        (_, "_module" | "unified_mod") => UNIFIED,
        (_, "module" | "analytics_module" | "clust_mod" | "clustering_mod") => CLUSTERING,
        _ => panic!("{file}: unknown module receiver `{receiver}`; add it to module_of"),
    }
}

fn quoted(text: &str) -> impl Iterator<Item = &str> {
    text.split('"').skip(1).step_by(2)
}

/// Trailing identifier, looking through a trailing `()?`.
fn last_identifier(text: &str) -> &str {
    let text = text.trim_end().trim_end_matches("()?");
    let start = text
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map_or(0, |i| i + 1);
    &text[start..]
}

/// The names an argument of `get_function` can take.
fn kernel_names(argument: &str, source: &str, construction: &str) -> Vec<String> {
    if argument.starts_with('"') {
        return quoted(argument).take(1).map(str::to_owned).collect();
    }
    if let Some(field) = argument.strip_prefix("self.") {
        let marker = format!("{field}: \"");
        let at = construction.find(&marker).expect("kernel name field") + marker.len();
        return vec![construction[at..].split('"').next().unwrap().to_owned()];
    }
    // A local chosen between literals and name fields.
    let marker = format!("let {argument} = ");
    let at = source
        .find(&marker)
        .unwrap_or_else(|| panic!("cannot resolve kernel name `{argument}`"));
    let choice = source[at + marker.len()..].split(';').next().unwrap();
    let mut names: Vec<String> = quoted(choice).map(str::to_owned).collect();
    for field in choice.split("self.").skip(1) {
        let field = format!(
            "self.{}",
            last_identifier(field.split_whitespace().next().unwrap())
        );
        names.extend(kernel_names(&field, source, construction));
    }
    assert!(!names.is_empty(), "no kernel name found for `{argument}`");
    names
}

#[test]
fn every_looked_up_kernel_is_in_the_ptx_it_is_looked_up_in() {
    let host = Path::new(env!("CARGO_MANIFEST_DIR")).join(HOST);
    let construction = fs::read_to_string(host.join("construction.rs")).unwrap();
    let mut checked = 0;
    let mut missing = Vec::new();

    for entry in fs::read_dir(&host).unwrap() {
        let path = entry.unwrap().path();
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let source: String = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .map(|line| format!("{line}\n"))
            .collect();
        let parts: Vec<&str> = source.split(".get_function(").collect();
        for (before, after) in parts.iter().zip(parts.iter().skip(1)) {
            let (module, ptx_path) = module_of(&file, last_identifier(before));
            let ptx = fs::read_to_string(ptx_path).unwrap();
            let argument = after.split(')').next().unwrap().trim();
            for name in kernel_names(argument, &source, &construction) {
                checked += 1;
                if !ptx.contains(&format!(".entry {name}(")) {
                    missing.push(format!("{file}: `{name}` is not in the {module} PTX"));
                }
            }
        }
    }

    assert!(checked > 40, "found only {checked} lookups");
    assert!(missing.is_empty(), "{missing:#?}");
}
