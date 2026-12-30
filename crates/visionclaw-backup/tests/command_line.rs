//! The tool as an operator runs it: what it reads from options and from
//! variables, what it refuses, and which old runs it removes (ADR-2103). Every
//! folder is temporary and every store is made here.

use oxigraph::model::{GraphName, NamedNode, Quad};
use oxigraph::store::Store;
use rusqlite::Connection;
use serde_json::Value;
use std::fs::{self, Permissions};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use visionclaw_backup::{checkpoint, MANIFEST_FILE, REQUIRED_SQLITE};

const DEST: &str = "VISIONCLAW_BACKUP_DEST";
const CHECKPOINTS: &str = "VISIONCLAW_BACKUP_CHECKPOINT_DIR";
const OXIGRAPH: &str = "VISIONCLAW_BACKUP_OXIGRAPH_DIR";
/// How long a call of the tool may take. One that waits for something fails its test.
const TIME_LIMIT: Duration = Duration::from_secs(60);
const UNIT: &str = include_str!("../../../scripts/systemd/visionclaw-backup.service.example");

struct Site {
    root: tempfile::TempDir,
    /// The server's connections: they keep the `-wal` and `-shm` files there.
    _server: Vec<Connection>,
}

/// What a call printed, on both streams, and whether it succeeded.
struct Said {
    ok: bool,
    code: Option<i32>,
    text: String,
}

impl Said {
    #[track_caller]
    fn passed(self, parts: &[&str]) -> Self {
        assert!(self.ok, "{}", self.text);
        self.says(parts)
    }

    #[track_caller]
    fn refused(self, parts: &[&str]) -> Self {
        assert!(!self.ok, "{}", self.text);
        self.says(parts)
    }

    #[track_caller]
    fn says(self, parts: &[&str]) -> Self {
        for part in parts {
            assert!(self.text.contains(part), "no {part:?} in:\n{}", self.text);
        }
        self
    }
}

fn fill(store: &Store, statements: usize) {
    for n in 0..statements {
        store
            .insert(&Quad::new(
                NamedNode::new(format!("urn:s:{n}")).expect("IRI"),
                NamedNode::new("urn:p").expect("IRI"),
                NamedNode::new("urn:o").expect("IRI"),
                GraphName::DefaultGraph,
            ))
            .expect("insert");
    }
}

/// The number of statements that a manifest gives for its Oxigraph dump.
fn quads(manifest: &mut Value) -> &mut Value {
    manifest["artefacts"]
        .as_array_mut()
        .expect("a list")
        .iter_mut()
        .find_map(|artefact| artefact.get_mut("quads"))
        .expect("an Oxigraph dump")
}

impl Site {
    /// A data folder whose store holds `statements`, and a checkpoint of another
    /// store with `in_checkpoint`.
    fn new(statements: usize, in_checkpoint: usize) -> Self {
        let root = tempfile::tempdir().expect("tempdir");
        let data = root.path().join("data");
        fs::create_dir(&data).expect("mkdir");
        fill(
            &Store::open(data.join("oxigraph")).expect("store"),
            statements,
        );
        let server = REQUIRED_SQLITE
            .iter()
            .map(|name| {
                let db = Connection::open(data.join(name)).expect("sqlite");
                db.pragma_update(None, "journal_mode", "WAL").expect("wal");
                db.execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1), (2);")
                    .expect("rows");
                db
            })
            .collect();
        let live = Store::open(root.path().join("live")).expect("live store");
        fill(&live, in_checkpoint);
        checkpoint::write(&live, &root.path().join("checkpoints")).expect("checkpoint");
        Self {
            root,
            _server: server,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// Runs the tool with these variables and no others that it knows.
    fn run(&self, vars: &[(&str, &Path)], args: &[&str]) -> Said {
        let mut tool = Command::new(env!("CARGO_BIN_EXE_visionclaw-backup"))
            .current_dir(self.root.path())
            .env_clear()
            .envs(vars.iter().copied())
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run the tool");
        let started = Instant::now();
        while tool.try_wait().expect("look at the tool").is_none() {
            if started.elapsed() > TIME_LIMIT {
                tool.kill().expect("stop the tool");
                tool.wait().expect("the end of the tool");
                panic!("{args:?} did not end within {TIME_LIMIT:?}");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let out = tool.wait_with_output().expect("what the tool printed");
        Said {
            ok: out.status.success(),
            code: out.status.code(),
            text: [out.stdout, out.stderr]
                .map(|s| String::from_utf8_lossy(&s).into_owned())
                .concat(),
        }
    }

    /// The names of all that is in the destination.
    fn runs(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.path("nas"))
            .map(|dir| {
                dir.map(|e| e.expect("entry").file_name().into_string().expect("name"))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    fn manifest(&self, run: &str) -> Value {
        let text = fs::read(self.path("nas").join(run).join(MANIFEST_FILE)).expect("manifest");
        serde_json::from_slice(&text).expect("JSON")
    }

    /// Moves the only run to an older `stamp`. With `statements`, its manifest is
    /// changed to say so and loses the fields that older tools did not write.
    fn age_run(&self, stamp: &str, statements: Option<u64>) {
        let run = self
            .runs()
            .into_iter()
            .find(|r| !r.starts_with("2020"))
            .expect("a run");
        let to = self.path("nas").join(stamp);
        fs::rename(self.path("nas").join(&run), &to).expect("rename");
        if let Some(statements) = statements {
            let mut manifest = self.manifest(stamp);
            *quads(&mut manifest) = statements.into();
            let fields = manifest.as_object_mut().expect("object");
            fields.remove("sources");
            fields.remove("allow_empty");
            fs::write(to.join(MANIFEST_FILE), manifest.to_string()).expect("write");
        }
    }
}

const TYPED: [&str; 5] = ["backup", "--data-dir", "data", "--dest", "nas"];

#[test]
fn two_empty_runs_do_not_remove_the_good_one() {
    let good = Site::new(5, 5);
    good.run(&[], &TYPED).passed(&[]);
    good.age_run("20200101T000000Z", None);
    // The store is lost, and the server starts with a new, empty one.
    fs::rename(good.path("data/oxigraph"), good.path("lost")).expect("lose the store");
    drop(Store::open(good.path("data/oxigraph")).expect("empty store"));
    for stamp in ["20200102T000000Z", "20200103T000000Z"] {
        let said = good.run(&[], &[&TYPED[..], &["--keep", "2"]].concat());
        if said.ok {
            good.age_run(stamp, None);
        }
    }
    assert!(
        good.path("nas/20200101T000000Z").exists(),
        "{:?}",
        good.runs()
    );
}

#[test]
fn an_empty_store_is_refused_and_nothing_is_published_or_removed() {
    let site = Site::new(0, 0);
    let by_checkpoint = [
        "backup",
        "--data-dir",
        "data",
        "--checkpoint-dir",
        "checkpoints",
        "--dest",
        "nas",
    ];
    for (args, source) in [
        (&TYPED[..], "data/oxigraph"),
        (&by_checkpoint[..], "checkpoints"),
    ] {
        site.run(&[], args)
            .refused(&["holds no statements", source, "--allow-empty"]);
        assert!(site.runs().is_empty(), "{:?}", site.runs());
    }
}

#[test]
fn allow_empty_is_marked_warned_about_and_removes_nothing() {
    let site = Site::new(0, 0);
    let args = [&TYPED[..], &["--allow-empty", "--keep", "1"]].concat();
    site.run(&[], &args).passed(&[
        "oxigraph holds 0 statements",
        "holds NO statements",
        "no old run removed",
    ]);
    site.age_run("20200101T000000Z", None);
    site.run(&[], &args).passed(&[]);
    assert_eq!(site.runs().len(), 2, "{:?}", site.runs());
    assert_eq!(site.manifest("20200101T000000Z")["allow_empty"], true);

    let run = "nas/20200101T000000Z";
    site.run(&[], &["verify", "--run", run])
        .passed(&["holds NO statements"]);
    site.run(&[], &["restore", "--run", run, "--target", "restored"])
        .passed(&["holds NO statements"]);

    // The option takes a store that has statements too, and still removes nothing.
    fill(&Store::open(site.path("data/oxigraph")).expect("store"), 3);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    site.run(&[], &args)
        .passed(&["oxigraph holds 3 statements"]);
    assert_eq!(site.runs().len(), 3, "{:?}", site.runs());
}

#[test]
fn old_empty_runs_do_not_count_and_unreadable_ones_are_never_removed() {
    let site = Site::new(5, 5);
    for (day, statements) in [(1, 0), (2, 5), (3, 5), (4, 0), (5, 0)] {
        site.run(&[], &TYPED).passed(&[]);
        site.age_run(&format!("2020010{day}T000000Z"), Some(statements));
    }
    let torn = site.path("nas/20190101T000000Z");
    let later = site.path("nas/20190102T000000Z");
    for (dir, text) in [
        (&torn, "{\"format\":"),
        (&later, r#"{"format":2,"created_utc":"","artefacts":[]}"#),
    ] {
        fs::create_dir(dir).expect("mkdir");
        fs::write(dir.join(MANIFEST_FILE), text).expect("write");
    }
    site.run(&[], &[&TYPED[..], &["--keep", "2"]].concat())
        .passed(&["pruned"]);
    let mut left = site.runs();
    let newest = left.pop().expect("the new run");
    assert_eq!(*quads(&mut site.manifest(&newest)), 5);
    assert_eq!(
        left,
        [
            "20190101T000000Z",
            "20190102T000000Z",
            "20200103T000000Z",
            "20200104T000000Z",
            "20200105T000000Z"
        ]
    );
}

#[test]
fn a_typed_data_dir_is_not_mixed_with_a_source_from_a_variable() {
    let site = Site::new(5, 3);
    for (variable, option, value) in [
        (CHECKPOINTS, "--checkpoint-dir", "checkpoints"),
        (OXIGRAPH, "--oxigraph-dir", "data/oxigraph"),
    ] {
        let vars = [(variable, Path::new(value))];
        site.run(&vars, &TYPED).refused(&[
            "--data-dir",
            &format!("unset {variable}"),
            option,
            "it alone",
        ]);
        assert!(!site.path("nas").exists(), "nothing is made");
    }
    // The first way out: the variable is not there.
    site.run(&[], &TYPED).passed(&[
        "oxigraph holds 5 statements",
        "(set by default, in the data directory)",
        "(set by --data-dir)",
    ]);
    site.age_run("20200101T000000Z", None);
    // The second: the option is typed as well, and wins over the variable.
    let vars = [(CHECKPOINTS, Path::new("elsewhere"))];
    let args = [&TYPED[..], &["--checkpoint-dir", "checkpoints"]].concat();
    site.run(&vars, &args)
        .passed(&["oxigraph holds 3 statements", "(set by --checkpoint-dir)"]);
    let newest = site.runs().pop().expect("a run");
    let sources = &site.manifest(&newest)["sources"];
    assert_eq!(sources["oxigraph"]["set_by"], "--checkpoint-dir");
    assert_eq!(sources["sqlite"]["set_by"], "--data-dir");
    let real = |name| site.path(name).canonicalize().expect("path");
    assert_eq!(
        sources["oxigraph"]["path"],
        real("checkpoints").display().to_string()
    );
    assert_eq!(
        sources["sqlite"]["path"],
        real("data").display().to_string()
    );
}

/// The example unit: its own `Environment=` lines and command, with the paths of
/// this test in place of the host's.
#[test]
fn the_example_unit_works_as_it_is_written() {
    let site = Site::new(5, 3);
    let (dest, data, checkpoints) = (
        site.path("nas"),
        site.path("data"),
        site.path("checkpoints"),
    );
    let vars: Vec<(&str, &Path)> = UNIT
        .lines()
        .filter_map(|line| line.strip_prefix("Environment=")?.split_once('='))
        .map(|(name, value)| match name {
            DEST => (name, dest.as_path()),
            "DATA_DIR" => (name, data.as_path()),
            CHECKPOINTS => (name, checkpoints.as_path()),
            _ => (name, Path::new(value)),
        })
        .collect();
    assert_eq!(vars.len(), 4, "{vars:?}");
    let command = UNIT
        .lines()
        .find_map(|line| line.strip_prefix("ExecStart=/usr/local/bin/visionclaw-backup "))
        .expect("the command");
    let args: Vec<&str> = command.split_whitespace().collect();
    site.run(&vars, &args).passed(&[
        "oxigraph holds 3 statements",
        "(set by VISIONCLAW_BACKUP_CHECKPOINT_DIR)",
        "(set by DATA_DIR)",
    ]);
    assert_eq!(site.runs().len(), 1);
}

/// The deployed one-shot: sources by variable, data and checkpoints not writable,
/// the server's databases open.
#[test]
fn sources_by_variable_work_on_read_only_folders() {
    let site = Site::new(5, 3);
    let (data, checkpoints) = (site.path("data"), site.path("checkpoints"));
    let mut entries = vec![data.clone(), checkpoints.clone()];
    let mut next = 0;
    while let Some(path) = entries.get(next).cloned() {
        if path.is_dir() {
            entries.extend(
                fs::read_dir(&path)
                    .expect("dir")
                    .map(|e| e.expect("entry").path()),
            );
        }
        next += 1;
    }
    let set = |write: bool| {
        for path in &entries {
            let mode = match (path.is_dir(), write) {
                (true, true) => 0o700,
                (true, false) => 0o500,
                (false, true) => 0o600,
                (false, false) => 0o400,
            };
            fs::set_permissions(path, Permissions::from_mode(mode)).expect("chmod");
        }
    };
    set(false);
    let dest = site.path("nas");
    let vars = [
        (DEST, dest.as_path()),
        ("DATA_DIR", data.as_path()),
        (CHECKPOINTS, checkpoints.as_path()),
    ];
    let said = site.run(&vars, &["backup"]);
    set(true); // so that the temporary folder can be removed
    said.passed(&["oxigraph holds 3 statements"]);
    site.run(&vars[..1], &["verify", "--run", "nas"])
        .passed(&[]);

    // `OXIGRAPH` by variable, beside `DATA_DIR` by variable or by default.
    let store = data.join("oxigraph");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let vars = [vars[0], vars[1], (OXIGRAPH, store.as_path())];
    site.run(&vars, &["backup"])
        .passed(&["oxigraph holds 5 statements"]);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    site.run(&[vars[0], vars[2]], &["backup"])
        .passed(&["(set by default)"]);
}

#[test]
fn a_refused_destination_is_not_made() {
    let site = Site::new(5, 5);
    for dest in ["data/backups/new", "data/oxigraph/new"] {
        site.run(&[], &["backup", "--data-dir", "data", "--dest", dest])
            .refused(&["failure domain"]);
        assert!(!site.path(dest).exists(), "{dest} was made");
    }
    assert!(!site.path("data/backups").exists());
}

#[test]
fn a_newer_run_without_a_manifest_is_named() {
    let site = Site::new(5, 5);
    site.run(&[], &TYPED).passed(&[]);
    for name in ["20200101T000000Z", "29990101T000000Z"] {
        fs::create_dir(site.path("nas").join(name)).expect("mkdir");
    }
    for args in [
        &["verify", "--run", "nas"][..],
        &["restore", "--run", "nas", "--target", "restored"],
    ] {
        let said = site.run(&[], args).passed(&["29990101T000000Z", "WARNING"]);
        assert!(!said.text.contains("20200101T000000Z"), "{}", said.text);
    }
}

/// A clock that was wrong for a while leaves runs dated in the future. However the
/// destination is written, they are told from the older ones.
#[test]
fn runs_dated_later_do_not_push_out_the_new_one() {
    for dest in ["nas", "nas/", "./data/../nas", "link"] {
        let site = Site::new(5, 5);
        std::os::unix::fs::symlink("nas", site.path("link")).expect("link");
        for stamp in ["20980101T000000Z", "20990101T000000Z", "20200101T000000Z"] {
            site.run(&[], &TYPED).passed(&[]);
            let made = site.runs().into_iter().find(|r| r.starts_with("202"));
            let made = site.path("nas").join(made.expect("a run"));
            fs::rename(made, site.path("nas").join(stamp)).expect("rename");
        }
        site.run(
            &[],
            &[
                "backup",
                "--data-dir",
                "data",
                "--dest",
                dest,
                "--keep",
                "2",
            ],
        )
        .passed(&[]);
        let runs = site.runs();
        assert_eq!(runs.len(), 4, "{dest}: {runs:?}");
    }
}

#[test]
fn runs_without_all_their_files_do_not_count_and_are_not_removed() {
    let site = Site::new(5, 5);
    for day in 1..=5 {
        site.run(&[], &TYPED).passed(&[]);
        site.age_run(&format!("2020010{day}T000000Z"), Some(5));
    }
    let file = |day: u32, name: &str| site.path(&format!("nas/2020010{day}T000000Z/{name}"));
    fs::remove_file(file(3, "kpi.sqlite3")).expect("lose a database");
    fs::remove_file(file(4, "oxigraph.nq")).expect("lose the dump");
    fs::write(file(5, "oxigraph.nq"), "cut off").expect("cut the dump off");
    site.run(&[], &[&TYPED[..], &["--keep", "2"]].concat())
        .passed(&["pruned"]);
    let left = site.runs();
    // The new run and that of day 2 are the two kept; day 1 is the only one removed.
    assert_eq!(left.len(), 5, "{left:?}");
    assert_eq!(left[0], "20200102T000000Z");
}

#[test]
fn a_failure_to_remove_old_runs_says_that_the_new_one_is_complete() {
    let site = Site::new(5, 5);
    site.run(&[], &TYPED).passed(&[]);
    site.age_run("20200101T000000Z", None);
    let old = site.path("nas/20200101T000000Z");
    fs::set_permissions(&old, Permissions::from_mode(0o500)).expect("chmod");
    // Permissions do not stop root, and then there is no failure to see.
    let root = fs::write(old.join("probe"), "").is_ok();
    let said = site.run(&[], &[&TYPED[..], &["--keep", "1"]].concat());
    if !root {
        fs::set_permissions(&old, Permissions::from_mode(0o700)).expect("chmod");
        let newest = site.runs().pop().expect("the new run");
        said.refused(&[
            "the new backup is complete",
            &newest,
            "removing old runs failed",
        ]);
        let run = format!("nas/{newest}");
        site.run(&[], &["verify", "--run", &run]).passed(&[]);
    }
}

#[test]
fn runs_that_are_passed_over_are_named_with_the_reason() {
    let site = Site::new(5, 5);
    for (day, statements) in [(1, 5), (2, 0), (3, 5), (4, 5), (5, 5)] {
        site.run(&[], &TYPED).passed(&[]);
        site.age_run(&format!("2020010{day}T000000Z"), Some(statements));
    }
    let nas = site.path("nas");
    fs::write(nas.join("20200103T000000Z/manifest.json"), "{").expect("tear");
    fs::remove_file(nas.join("20200104T000000Z/kpi.sqlite3")).expect("lose");
    fs::write(nas.join("20200105T000000Z/oxigraph.nq"), "cut off").expect("cut off");
    // No manifest, a later date, and what another process may be writing just now.
    for name in [
        "20200106T000000Z",
        "20990101T000000Z",
        ".20200107T000000Z.partial",
    ] {
        fs::create_dir(nas.join(name)).expect("mkdir");
    }
    let reasons = [
        "20200103T000000Z was not counted and not removed: manifest unreadable",
        "20200104T000000Z was not counted and not removed: \"kpi.sqlite3\" is missing",
        "20200105T000000Z was not counted and not removed: \"oxigraph.nq\" is not of the size",
        "20200106T000000Z was not counted and not removed: no manifest.json",
        ".20200107T000000Z.partial was not counted and not removed: unfinished: left by a run that was stopped, or still being written",
        "20990101T000000Z was not counted and not removed: dated later than the new run (another backup at the same time, or a wrong clock)",
    ];
    let before = site.runs().len();
    let said = site.run(&[], &TYPED).passed(&reasons);
    // Not the good run, the empty one or the new one.
    assert_eq!(said.text.matches("WARNING").count(), 6, "{}", said.text);
    assert_eq!(site.runs().len(), before + 1);

    // With `--allow-empty` nothing is removed, and the same folders are named.
    std::thread::sleep(Duration::from_millis(1100));
    let said = site
        .run(
            &[],
            &[&TYPED[..], &["--allow-empty", "--keep", "1"]].concat(),
        )
        .passed(&reasons);
    assert_eq!(said.text.matches("WARNING").count(), 6, "{}", said.text);
    assert_eq!(site.runs().len(), before + 2);
}

#[test]
fn of_many_runs_passed_over_ten_are_named_and_the_rest_counted() {
    let site = Site::new(5, 5);
    for day in 10..22 {
        fs::create_dir_all(site.path(&format!("nas/202001{day}T000000Z"))).expect("mkdir");
    }
    let said = site
        .run(&[], &TYPED)
        .passed(&["20200119T000000Z", "WARNING: 2 more runs"]);
    assert_eq!(
        said.text.matches("no manifest").count(),
        10,
        "{}",
        said.text
    );
}

/// The lines that name an unfinished folder.
fn unfinished(said: &Said) -> Vec<&str> {
    let lines = said.text.lines();
    lines.filter(|line| line.contains("unfinished")).collect()
}

#[test]
fn a_leftover_folder_is_named_and_stays_and_the_present_run_is_not_named() {
    let site = Site::new(5, 5);
    let left = site.path("nas/.20200101T000000Z.partial");
    fs::create_dir_all(&left).expect("mkdir");
    fs::write(left.join("oxigraph.nq"), "cut off").expect("write");
    let said = site
        .run(&[], &[&TYPED[..], &["--keep", "1"]].concat())
        .passed(&[]);
    assert_eq!(said.code, Some(0));
    let left_real = left.canonicalize().expect("path");
    assert_eq!(
        unfinished(&said),
        [format!(
            "WARNING: {} was not counted and not removed: unfinished: left by a run that was \
             stopped, or still being written",
            left_real.display()
        )]
    );
    assert_eq!(
        fs::read(left.join("oxigraph.nq")).expect("still there"),
        b"cut off"
    );

    // Without it, a run has nothing to say.
    fs::remove_dir_all(&left).expect("remove");
    std::thread::sleep(Duration::from_millis(1100));
    let said = site.run(&[], &TYPED).passed(&[]);
    assert!(!said.text.contains("WARNING"), "{}", said.text);
}

#[test]
fn unfinished_folders_share_the_list_and_its_limit_oldest_first() {
    let site = Site::new(5, 5);
    for day in 10..22 {
        let name = match day % 2 {
            0 => format!("nas/.202001{day}T000000Z.partial"),
            _ => format!("nas/202001{day}T000000Z"),
        };
        fs::create_dir_all(site.path(&name)).expect("mkdir");
    }
    let said = site.run(&[], &TYPED).passed(&["WARNING: 2 more runs"]);
    assert_eq!(unfinished(&said).len(), 5, "{}", said.text);
    let named: Vec<_> = said
        .text
        .lines()
        .filter_map(|line| line.split_once("/nas/")?.1.split_once(" was not counted"))
        .map(|(name, _)| name.trim_start_matches('.')[..8].to_owned())
        .collect();
    let days: Vec<_> = (10..20).map(|day| format!("202001{day}")).collect();
    assert_eq!(named, days, "{}", said.text);
    assert_eq!(site.runs().len(), 13);
}

#[test]
fn only_folders_with_the_name_of_an_unfinished_run_are_named_as_one() {
    let site = Site::new(5, 5);
    let nas = site.path("nas");
    let elsewhere = site.path("elsewhere");
    for dir in [
        &nas.join(".20200101T000000Z.partial"),
        &nas.join(".20200199T000000Z.partial"),
        &nas.join("20200103T000000Z.partial"),
        &nas.join(".20200104T000000Z.partial.old"),
        &nas.join(".checkpoint-20200105T000000000Z.partial"),
        &nas.join(".partial"),
        &elsewhere,
    ] {
        fs::create_dir_all(dir).expect("mkdir");
    }
    fs::write(nas.join(".20200106T000000Z.partial"), "a file").expect("write");
    symlink(&elsewhere, nas.join(".20200107T000000Z.partial")).expect("link");
    symlink("nowhere", nas.join(".20200108T000000Z.partial")).expect("link");
    make_pipe(&nas.join(".20200109T000000Z.partial"));
    let said = site.run(&[], &TYPED).passed(&[]);
    let named = unfinished(&said);
    assert_eq!(named.len(), 1, "{}", said.text);
    assert!(
        named[0].contains("/.20200101T000000Z.partial "),
        "{named:?}"
    );
    assert_eq!(said.text.matches("WARNING").count(), 1, "{}", said.text);
}

#[test]
fn the_name_of_an_unfinished_folder_cannot_add_a_line_to_the_output() {
    let site = Site::new(5, 5);
    // The date parser takes white space before a number.
    fs::create_dir_all(site.path("nas/.2020\n101T000000Z.partial")).expect("mkdir");
    let said = site
        .run(&[], &TYPED)
        .passed(&[".2020\\n101T000000Z.partial was not counted"]);
    assert_eq!(unfinished(&said).len(), 1, "{}", said.text);
    assert!(
        !said.text.lines().any(|line| line.starts_with("101T")),
        "{}",
        said.text
    );
}

#[test]
fn a_run_that_names_a_file_outside_itself_does_not_count() {
    let site = Site::new(5, 5);
    for day in 1..=3 {
        site.run(&[], &TYPED).passed(&[]);
        site.age_run(&format!("2020010{day}T000000Z"), Some(5));
    }
    // Both name the dump of the first run, which is there and has the right size.
    let outside = site.path("nas/20200101T000000Z/oxigraph.nq");
    for (stamp, name) in [
        ("20200102T000000Z", "../20200101T000000Z/oxigraph.nq"),
        ("20200103T000000Z", outside.to_str().expect("UTF-8")),
    ] {
        let mut manifest = site.manifest(stamp);
        for artefact in manifest["artefacts"].as_array_mut().expect("a list") {
            if artefact["name"] == "oxigraph.nq" {
                artefact["name"] = name.into();
            }
        }
        let file = site.path("nas").join(stamp).join(MANIFEST_FILE);
        fs::write(file, manifest.to_string()).expect("write");
    }
    let said = site.run(&[], &[&TYPED[..], &["--keep", "2"]].concat());
    assert_eq!(site.runs().len(), 4, "{:?}", site.runs());
    said.passed(&["not a plain file name"]);
}

#[test]
fn a_folder_name_or_manifest_cannot_add_a_line_to_the_output() {
    let site = Site::new(5, 5);
    site.run(&[], &TYPED).passed(&[]);
    site.age_run("20200101T000000Z", Some(5));
    let mut manifest = site.manifest("20200101T000000Z");
    manifest["artefacts"][0]["kind"] = "x\nWARNING: forged \u{1b}[31m".into();
    let nas = site.path("nas");
    let file = nas.join("20200101T000000Z").join(MANIFEST_FILE);
    fs::write(file, manifest.to_string()).expect("write");
    // The date parser takes white space before a number.
    fs::create_dir(nas.join("2020\n101T000000Z")).expect("mkdir");
    let said = site
        .run(&[], &TYPED)
        .passed(&["x\\nWARNING: forged \\u{1b}[31m", "2020\\n101T000000Z"]);
    let lines = said.text.lines().filter(|l| l.starts_with("WARNING"));
    assert_eq!(lines.count(), 2, "{}", said.text);
    assert!(!said.text.contains('\u{1b}'), "{}", said.text);
}

/// The last line on the error stream comes last in [`Said::text`].
#[test]
fn a_damaged_optional_database_has_an_exit_status_of_its_own() {
    let site = Site::new(5, 5);
    site.run(&[], &TYPED).passed(&[]);
    site.age_run("20200101T000000Z", None);
    let damaged = site.path("data/liveness.sqlite3");
    fs::write(&damaged, "no database at all, ".repeat(400)).expect("damage");
    let (dest, data) = (site.path("nas"), site.path("data"));
    let vars = [(DEST, dest.as_path()), ("DATA_DIR", data.as_path())];
    let said = site.run(&vars, &["backup", "--keep", "1"]);
    // Published, and old runs are removed as after any other run.
    let runs = site.runs();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_ne!(runs[0], "20200101T000000Z");
    assert_eq!(said.code, Some(10), "{}", said.text);
    let last = said.text.lines().last().expect("a line");
    assert!(
        last.contains("complete except for liveness.sqlite3") && last.contains(&runs[0]),
        "{last}"
    );
    // What was published can be used, and says what is missing.
    site.run(&[], &["verify", "--run", "nas"])
        .passed(&["liveness.sqlite3 is not in this backup"]);

    // One that is not there is no fault, and a wrong command line has another status.
    fs::remove_file(&damaged).expect("remove");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    site.run(&vars, &["backup"]).passed(&["absent (optional)"]);
    let wrong = site.run(&vars, &["backup", "--no-such-option"]);
    assert_eq!(wrong.code, Some(2), "{}", wrong.text);
    site.run(&[], &["backup", "--help"])
        .passed(&["Exit status", "10"]);
}

#[test]
fn a_sharp_drop_in_statements_is_told_with_both_numbers() {
    const DROP: &str = "fewer than half";
    let site = Site::new(1000, 5);
    let first = site.run(&[], &TYPED).passed(&[]);
    assert!(!first.text.contains(DROP), "{}", first.text);
    // Exactly half is not fewer than half. The older run is the one that is removed.
    site.age_run("20200101T000000Z", Some(2000));
    let half = site.run(&[], &TYPED).passed(&[]);
    assert!(!half.text.contains(DROP), "{}", half.text);
    site.age_run("20200102T000000Z", Some(2001));
    site.run(&[], &[&TYPED[..], &["--keep", "1"]].concat())
        .passed(&[
            "holds 1000 statements, fewer than half of the 2001",
            "nas/20200102T000000Z\n",
            "pruned",
        ]);
}

#[test]
fn a_drop_is_not_told_of_small_stores_and_not_lost_behind_a_damaged_run() {
    const DROP: &str = "fewer than half";
    let site = Site::new(5, 5);
    site.run(&[], &TYPED).passed(&[]);
    site.age_run("20200101T000000Z", Some(999));
    let small = site.run(&[], &TYPED).passed(&[]);
    assert!(!small.text.contains(DROP), "{}", small.text);
    site.age_run("20200102T000000Z", Some(5000));
    // Neither an unreadable count nor an empty run is one to compare with.
    let torn = site.path("nas/20200104T000000Z");
    fs::create_dir(&torn).expect("mkdir");
    fs::write(torn.join(MANIFEST_FILE), "{").expect("write");
    site.run(&[], &TYPED)
        .passed(&["of the 5000 in", "20200102T000000Z\n"]);
    site.age_run("20200103T000000Z", Some(0));

    // If old runs cannot be removed, the next run would compare with this small
    // one: it must be told now.
    let old = site.path("nas/20200101T000000Z");
    fs::set_permissions(&old, Permissions::from_mode(0o500)).expect("chmod");
    // Permissions do not stop root, and then there is no failure to see.
    let root = fs::write(old.join("probe"), "").is_ok();
    let said = site.run(&[], &[&TYPED[..], &["--keep", "1"]].concat());
    fs::set_permissions(&old, Permissions::from_mode(0o700))
        .or_else(|e| if root { Ok(()) } else { Err(e) })
        .expect("chmod");
    let said = said.says(&["of the 5000 in"]);
    assert_eq!(said.code, Some(if root { 0 } else { 1 }), "{}", said.text);
}

#[test]
fn a_folder_name_cannot_add_a_line_to_the_drop_warning() {
    let site = Site::new(5, 5);
    site.run(&[], &TYPED).passed(&[]);
    // The date parser takes white space before a number.
    site.age_run("2020\n101T000000Z", Some(5000));
    let said = site
        .run(&[], &[&TYPED[..], &["--keep", "1"]].concat())
        .passed(&["of the 5000 in", "nas/2020\\n101T000000Z\n", "pruned"]);
    assert!(!said.text.contains("2020\n"), "{}", said.text);
}

fn make_pipe(path: &Path) {
    let made = Command::new("mkfifo").arg(path).status().expect("mkfifo");
    assert!(made.success(), "{}", path.display());
}

/// Puts a pipe in the place of the file `path`.
fn swap_for_pipe(path: &Path) {
    fs::remove_file(path).expect("remove");
    make_pipe(path);
}

#[test]
fn a_manifest_that_is_not_a_file_or_far_too_large_is_named_and_does_not_hold_up_the_backup() {
    let site = Site::new(5, 5);
    for day in 1..=7 {
        site.run(&[], &TYPED).passed(&[]);
        site.age_run(&format!("2020010{day}T000000Z"), Some(5));
    }
    let manifest = |day: u8| site.path(&format!("nas/2020010{day}T000000Z/{MANIFEST_FILE}"));
    swap_for_pipe(&manifest(1));
    make_pipe(&site.path("pipe"));
    fs::remove_file(manifest(2)).expect("remove");
    symlink(site.path("pipe"), manifest(2)).expect("link");
    fs::remove_file(manifest(3)).expect("remove");
    symlink("/dev/null", manifest(3)).expect("link");
    fs::remove_file(manifest(4)).expect("remove");
    fs::create_dir(manifest(4)).expect("mkdir");
    fs::File::create(manifest(5))
        .and_then(|file| file.set_len((16 << 20) + 1))
        .expect("a manifest of more than 16 MiB");
    // A link to a regular file is as good as the file: run 7 counts, and run 6 goes.
    fs::rename(manifest(7), site.path("elsewhere.json")).expect("move");
    symlink(site.path("elsewhere.json"), manifest(7)).expect("link");

    let said = site.run(&[], &[&TYPED[..], &["--keep", "2"]].concat());
    let said = said.passed(&["20200106T000000Z"]);
    let warnings: Vec<&str> = said
        .text
        .lines()
        .filter(|line| line.contains("WARNING"))
        .collect();
    assert_eq!(warnings.len(), 5, "{}", said.text);
    for (day, reason) in [
        (1, "not a regular file"),
        (2, "not a regular file"),
        (3, "not a regular file"),
        (4, "not a regular file"),
        (5, "larger than 16 MiB"),
    ] {
        let run = format!("2020010{day}T000000Z was not counted and not removed");
        assert!(
            warnings
                .iter()
                .any(|line| line.contains(&run) && line.contains(reason)),
            "{run}: {reason}\n{}",
            said.text
        );
    }
    let runs = site.runs();
    assert_eq!(runs.len(), 7, "{runs:?}");
    assert!(!runs.contains(&"20200106T000000Z".to_owned()), "{runs:?}");
}

#[test]
fn a_run_whose_manifest_is_a_pipe_is_refused_with_that_reason() {
    let site = Site::new(5, 5);
    for stamp in ["20200101T000000Z", "20200102T000000Z"] {
        site.run(&[], &TYPED).passed(&[]);
        site.age_run(stamp, None);
    }
    swap_for_pipe(&site.path("nas/20200102T000000Z/manifest.json"));
    for (run, wanted) in [("nas/20200102T000000Z", false), ("nas", true)] {
        for args in [
            &["verify", "--run", run][..],
            &["restore", "--run", run, "--target", "restored"],
        ] {
            let said = site.run(&[], args);
            assert_eq!(said.ok, wanted, "{}", said.text);
            said.says(&["20200102T000000Z", "not a regular file"]);
        }
    }
}

#[test]
fn a_pipe_among_the_files_of_a_run_is_refused_and_a_link_to_a_file_is_not() {
    let site = Site::new(5, 5);
    site.run(&[], &TYPED).passed(&[]);
    let run = "20200101T000000Z";
    site.age_run(run, None);
    let run = format!("nas/{run}");
    let verify = ["verify", "--run", &run];
    let restore = ["restore", "--run", &run, "--target", "restored"];
    for name in ["oxigraph.nq", "settings.sqlite3"] {
        let file = site.path(&run).join(name);
        fs::rename(&file, site.path(name)).expect("move");
        make_pipe(&file);
        let reason = format!("{name}: not a regular file");
        site.run(&[], &verify).refused(&[&reason]);
        site.run(&[], &restore).refused(&[&reason]);
        assert!(!site.path("restored").exists());
        fs::remove_file(&file).expect("remove");
        symlink(site.path(name), &file).expect("link");
    }
    site.run(&[], &verify).passed(&[]);
    site.run(&[], &restore).passed(&[]);
}

#[test]
fn a_checkpoint_whose_sidecar_is_a_pipe_is_passed_over() {
    let site = Site::new(5, 5);
    let newer = site.path("checkpoints/checkpoint-29990101T000000000Z");
    fs::create_dir_all(newer.join("store")).expect("mkdir");
    make_pipe(&newer.join(checkpoint::SIDECAR_FILE));
    let args = [
        "backup",
        "--data-dir",
        "data",
        "--checkpoint-dir",
        "checkpoints",
        "--dest",
        "nas",
    ];
    site.run(&[], &args).passed(&["5 statements"]);
}
