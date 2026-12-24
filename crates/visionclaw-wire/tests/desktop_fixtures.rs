//! The frames the desktop's wire test reads are the frames this crate builds.

#[path = "../examples/desktop_fixtures.rs"]
mod desktop;

#[test]
fn the_desktops_golden_files_are_what_this_crate_writes() {
    let rewrite = "cargo run -p visionclaw-wire --example desktop_fixtures";
    let frames = desktop::frames();
    for (name, bytes) in &frames {
        let path = desktop::directory().join(name);
        let committed = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{}: {e}; run `{rewrite}`", path.display()));
        assert!(
            committed == *bytes,
            "{name} is not the frame this crate builds. The wire is frozen: if the change is meant, run `{rewrite}`"
        );
    }
    let mut on_disk: Vec<String> = std::fs::read_dir(desktop::directory())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    on_disk.sort();
    let mut written: Vec<&str> = frames.iter().map(|(name, _)| *name).collect();
    written.sort_unstable();
    assert_eq!(on_disk, written, "no file is left behind");
}
