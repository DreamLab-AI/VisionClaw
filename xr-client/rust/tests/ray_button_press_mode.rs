//! ADR-2033: every ray-driven panel button fires on the press edge.
//!
//! Pulling the trigger jolts the wand's ray, so a button that fires on release
//! (Godot's default) loses the click whenever the release lands off it. The
//! scripts and scenes are read at test time, so a new button in either place
//! that keeps the default fails here.

use std::path::{Path, PathBuf};

const BUTTON_TYPES: &[&str] = &[
    "Button",
    "StateButton", // scripts/hud_state_button.gd
    "CheckButton",
    "CheckBox",
    "LinkButton",
    "OptionButton",
    "MenuButton",
    "TextureButton",
    "ColorPickerButton",
];

fn files(dir: &str, extension: &str) -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(dir);
    let mut out = Vec::new();
    let entries =
        std::fs::read_dir(&root).unwrap_or_else(|e| panic!("read {}: {e}", root.display()));
    for entry in entries {
        let path = entry.expect("directory entry").path();
        if path.extension().is_some_and(|e| e == extension) {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            out.push((path, text));
        }
    }
    assert!(!out.is_empty(), "no .{extension} file under {dir}");
    out
}

/// Whether `line` constructs a button (`Button.new()`, not `InputEventMouseButton.new()`).
fn constructs_button(line: &str) -> bool {
    BUTTON_TYPES.iter().any(|ty| {
        line.match_indices(&format!("{ty}.new(")).any(|(at, _)| {
            !line[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
    })
}

#[test]
fn every_button_built_in_a_script_fires_on_press() {
    let mut built = 0;
    let mut release_mode = Vec::new();
    for (path, text) in files("scripts", "gd") {
        for (index, line) in text.lines().enumerate() {
            if line.trim_start().starts_with('#') || !constructs_button(line) {
                continue;
            }
            built += 1;
            if !line.contains("press_fire(") {
                release_mode.push(format!("{}:{}", path.display(), index + 1));
            }
        }
    }
    // Most are made in one place, scripts/hud_widgets.gd.
    assert!(built > 5, "the scan found only {built} buttons");
    assert!(
        release_mode.is_empty(),
        "buttons that fire on release: {release_mode:#?}"
    );
}

#[test]
fn every_button_declared_in_a_scene_fires_on_press() {
    let mut declared = 0;
    let mut release_mode = Vec::new();
    for (path, text) in files("scenes", "tscn") {
        for section in text.split("\n[").filter(|s| s.starts_with("node ")) {
            let header = section.lines().next().unwrap_or_default();
            if !BUTTON_TYPES
                .iter()
                .any(|ty| header.contains(&format!("type=\"{ty}\"")))
            {
                continue;
            }
            declared += 1;
            if !section.lines().any(|line| line.trim() == "action_mode = 0") {
                release_mode.push(format!("{}: {header}", path.display()));
            }
        }
    }
    assert!(declared > 0, "the scan found no scene button");
    assert!(
        release_mode.is_empty(),
        "buttons that fire on release: {release_mode:#?}"
    );
}
