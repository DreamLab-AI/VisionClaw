//! What `coanalysis bundle` tells the person who will load its file (ADR-2280, point 6).

mod bundle_support;

use std::process::Command;

use bundle_support::{page, vault};

/// The server answers a load with 204 and no word, so the name that decides what the load replaces
/// is said here.
#[test]
fn the_command_names_its_method_and_warns_of_what_other_names_have_stored() {
    let dir = vault();
    page(dir.path(), "Hub.md", "", "An invented hub.");
    for name in ["Kettle.md", "Teapot.md"] {
        page(dir.path(), name, "uses: ['[[Hub]]']\n", "Invented words.");
    }
    let made = |kinds: &str| {
        let out = dir.path().join("bundle.json");
        let done = Command::new(env!("CARGO_BIN_EXE_coanalysis"))
            .args(["bundle", "--synthetic", "--method", "SN"])
            .args(["--k", "4", "--seed", "1", "--kind", kinds])
            .arg("--snapshot")
            .arg(dir.path())
            .arg("--out")
            .arg(&out)
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&done.stderr).into_owned();
        assert!(done.status.success(), "{errors}");
        let written = std::fs::read_to_string(out).unwrap();
        let written: serde_json::Value = serde_json::from_str(&written).unwrap();
        let name = written["content"]["run"]["method"]["name"].clone();
        (
            String::from_utf8(done.stdout).unwrap(),
            name.as_str().unwrap().to_string(),
        )
    };
    let (first, one) = made("missing-link");
    let (second, other) = made("missing-link,conflicting-evidence");
    assert_ne!(one, other, "other kinds, another name");
    for (said, name) in [(first, one), (second, other)] {
        let lines: Vec<&str> = said.lines().collect();
        assert!(lines.contains(&&*format!("method name: {name}")), "{said}");
        let warns =
            |line: &&&str| line.starts_with("warning: ") && line.contains("another method name");
        assert_eq!(lines.iter().filter(warns).count(), 1, "{said}");
    }
}
