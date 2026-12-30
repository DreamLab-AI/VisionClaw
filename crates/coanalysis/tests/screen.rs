//! The directional screen by language models from list to report, on a made-up vault
//! with a stand-in for the program that asks a model.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use coanalysis::run::screen_log::{Log, State, LOG, RESULTS};
use coanalysis::run::synthetic as vaults;
use coanalysis::screen::calls::Model;
use coanalysis::screen::draw::{Key, Shown, Sizes};
use coanalysis::screen::flow::{GivenUp, Screen, Step, Subject};
use coanalysis::screen::freeze::ScreenFreeze;
use coanalysis::screen::runner::{run, Program};
use coanalysis::screen::synthetic::Row;
use coanalysis::screen::{Arm, HEADLINE};
use coanalysis::synth::Size;
use serde_json::{json, Value};

/// A made-up vault, a private folder, a folder of calls, and a stand-in program.
struct Bench {
    dir: tempfile::TempDir,
    subject: Subject,
    screen: Screen,
    freeze: ScreenFreeze,
    program: Program,
}

fn sizes() -> Sizes {
    Sizes {
        list: 12,
        random: 12,
        known: 12,
        repeats: 6,
        matched: 100,
        ..Sizes::small()
    }
}

/// The stand-in prints the events of a clean call that says no, unless `body` says
/// otherwise.
fn stand_in(dir: &Path, body: &str) -> Program {
    let first = json!({"type":"system","subtype":"init","tools":[],"mcp_servers":[],"skills":[],
        "slash_commands":[],"additional_directories":[],"claude_code_version":"1.0"});
    let result = json!({"type":"result","subtype":"success","is_error":false,"num_turns":1,
        "result":"REPLY","modelUsage":{"MODEL":{}},"usage":{"input_tokens":700}});
    let script = format!(
        "#!/bin/sh\nmodel=$3\ncat > /dev/null\n\
         reply='{{\\\\\"answer\\\\\":\\\\\"no\\\\\",\\\\\"relation\\\\\":\\\\\"\\\\\",\
         \\\\\"quote_a\\\\\":\\\\\"\\\\\",\\\\\"quote_b\\\\\":\\\\\"\\\\\"}}'\n\
         first='{first}'\nresult='{result}'\n{body}\n\
         echo \"$first\"\necho \"$result\" | awk -v m=\"$model\" -v r=\"$reply\" \
         '{{i=index($0,\"MODEL\"); $0=substr($0,1,i-1) m substr($0,i+5); \
         i=index($0,\"REPLY\"); print substr($0,1,i-1) r substr($0,i+5)}}'\n"
    );
    let path = dir.join("stand-in");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    Program {
        path,
        timeout: Duration::from_secs(20),
        plain: false,
    }
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        vaults::write(&Row::Better.spec(Size::Small), &vault).unwrap();
        let subject = Subject::rehearsal(&vault, sizes()).unwrap();
        let screen = Screen::open(&dir.path().join("private"), Some(&vault)).unwrap();
        let program = stand_in(dir.path(), "");
        let (context, _) = program.probe().unwrap();
        let freeze = ScreenFreeze::compute(subject.digest(), &[], &context, None).unwrap();
        Self {
            dir,
            subject,
            screen,
            freeze,
            program,
        }
    }

    fn log(&self) -> Log {
        Log::rehearsal(&self.dir.path().join("public"))
    }

    fn calls(&self) -> PathBuf {
        self.dir.path().join("calls")
    }

    fn begin(&self) {
        let log = &mut self.log();
        let step = self.screen.prepare(&self.subject, &self.freeze, &[], log);
        assert_eq!(step.unwrap(), Step::Done);
        assert_eq!(self.screen.start(&self.calls(), log).unwrap().0, Step::Done);
    }

    fn change(&self, name: &str, change: impl Fn(&mut Value)) {
        let path = self.screen.folder().join(name);
        let mut value: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        change(&mut value);
        std::fs::write(path, serde_json::to_string_pretty(&value).unwrap() + "\n").unwrap();
    }
}

fn why<T>(result: Result<T, coanalysis::screen::Error>) -> String {
    match result {
        Ok(_) => panic!("it was allowed"),
        Err(e) => e.to_string(),
    }
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> T {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn from_list_to_report_with_no_way_to_look_early() {
    let bench = Bench::new();
    bench.begin();
    let (screen, calls) = (&bench.screen, bench.calls());
    let log = &mut bench.log();

    // The list: every arm is full, no page is in more than five pairs of an arm, and a
    // pair of two arms is one item.
    let key: Vec<Key> = read(&screen.folder().join("key.json"));
    let shown: Vec<Shown> = read(&screen.folder().join("list.json"));
    for arm in Arm::ALL {
        let of: Vec<_> = key.iter().filter(|k| k.arms.contains(&arm)).collect();
        assert_eq!(of.len(), 12, "{arm:?}");
        for page in of.iter().flat_map(|k| k.pages) {
            assert!(of.iter().filter(|k| k.pages.contains(&page)).count() <= 5);
        }
    }
    let mut pairs: Vec<_> = key.iter().map(|k| k.pages).collect();
    pairs.iter_mut().for_each(|pair| pair.sort_unstable());
    pairs.sort_unstable();
    pairs.dedup();
    assert_eq!(pairs.len(), key.len());

    // Nothing that a request holds tells its arm, pass or pair.
    let dir = calls.join("requests").join(Model::Opus.id());
    for entry in std::fs::read_dir(&dir).unwrap() {
        let request: Value = read(&entry.unwrap().path());
        let names: Vec<_> = request.as_object().unwrap().keys().collect();
        assert_eq!(names, ["prompt", "item"]);
    }
    assert!(shown.iter().all(|s| !s.a.text.contains("[[")));

    // Not before every call has ended, in this folder or in a copy.
    assert!(why(screen.score(log)).contains("still open"));
    let first = dir.join("0001.json");
    let aside = bench.dir.path().join("aside");
    std::fs::rename(&first, &aside).unwrap();
    let ran = run(&calls, &bench.program, 8).unwrap();
    assert_eq!((ran.failed, ran.left, ran.stopped), (0, 0, None));
    let (kept, all) = screen.collect(&calls, log).unwrap();
    assert_eq!(kept + 1, all);
    assert!(why(screen.score(log)).contains("still open"));
    let copy = bench.dir.path().join("copy");
    copy_folder(screen.folder(), &copy.join("coanalysis-model-screen-1"));
    let copy = Screen::open(&copy, None).unwrap();
    assert!(why(copy.score(log)).contains("still open"));

    std::fs::rename(&aside, &first).unwrap();
    assert_eq!(run(&calls, &bench.program, 1).unwrap().answered, 1);
    assert_eq!(screen.collect(&calls, log).unwrap(), (all, all));
    let (step, report) = screen.score(log).unwrap();
    assert_eq!(step, Step::Done);
    let report = report.unwrap();
    // The stand-in says no to all, so it cannot tell known links from others.
    assert!(!report.problems().is_empty());
    assert!(report.methods.iter().all(|m| m.label.is_none()));
    let folder = bench.dir.path().join("public").join(RESULTS);
    let text = std::fs::read_to_string(folder.join("model-screen-report.md")).unwrap();
    assert!(text.starts_with(&format!("# {HEADLINE}")));
    assert!(text.contains("not reliable, a gate failed"));
    let public: Value = read(&folder.join("model-screen-report.json"));
    assert_eq!(public["models_only"], true);
    for item in &key {
        for id in &item.ids {
            assert!(!text.contains(id.as_str()) && !public.to_string().contains(id.as_str()));
        }
    }

    // Once.
    assert!(why(screen.score(log)).contains("complete"));
    std::fs::remove_dir_all(screen.folder().join("result")).unwrap();
    assert!(why(screen.score(log)).contains("complete"));
    assert!(why(copy.score(log)).contains("still open"));
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            std::fs::copy(&path, to.join(path.file_name().unwrap())).unwrap();
        }
    }
}

#[test]
fn nothing_may_change_once_models_are_asked() {
    let bench = Bench::new();
    bench.begin();
    let log = &mut bench.log();
    let (screen, calls) = (&bench.screen, bench.calls());
    run(&calls, &bench.program, 8).unwrap();

    // The checks, the counts and the sizes are bound like the list and the key.
    for (name, change) in [
        (
            "screen.json",
            (|v: &mut Value| v["counts"]["pages"] = json!(7)) as fn(&mut Value),
        ),
        ("screen.json", |v| v["checks"]["names"] = json!(3)),
        ("key.json", |v| v[0]["arms"] = json!(["sn"])),
        ("list.json", |v| v[0]["a"]["title"] = json!("Another")),
        ("calls.json", |v| v[0]["pair"] = json!(2)),
    ] {
        let path = screen.folder().join(name);
        let before = std::fs::read(&path).unwrap();
        bench.change(name, change);
        assert!(
            why(screen.collect(&calls, log)).contains("not those"),
            "{name}"
        );
        std::fs::write(&path, before).unwrap();
    }

    // An answer that the runner did not write, or one to another request.
    let answers = calls.join("answers").join(Model::Opus.id());
    let one = answers.join("0001.json");
    let before = std::fs::read_to_string(&one).unwrap();
    std::fs::write(&one, before.replace("no", "yes")).unwrap();
    assert!(why(screen.collect(&calls, log)).contains("log of calls"));
    std::fs::copy(answers.join("0002.json"), &one).unwrap();
    let error = why(screen.collect(&calls, log));
    assert!(error.contains("another request"), "{error}");
    std::fs::write(&one, before).unwrap();
    let (kept, all) = screen.collect(&calls, log).unwrap();
    assert_eq!(kept, all);

    // Given up is given up.
    assert_eq!(screen.give_up(GivenUp::DataLost, log).unwrap(), Step::Done);
    assert!(why(screen.score(log)).contains("given up"));
    let other = Screen::open(&bench.dir.path().join("other"), None).unwrap();
    let again = other.prepare(&bench.subject, &bench.freeze, &[], log);
    assert!(why(again).contains("given up"));
    let text = std::fs::read_to_string(bench.dir.path().join("public").join(LOG)).unwrap();
    assert!(text.contains(State::Void.name()) && text.contains("data-lost"));
}

#[test]
fn a_call_that_is_given_more_ends_the_run() {
    let bench = Bench::new();
    bench.begin();
    let calls = bench.calls();
    let dir = bench.dir.path();
    let hook = r#"echo '{"type":"system","subtype":"hook_response","output":"a note"}'"#;
    let ran = run(&calls, &stand_in(dir, hook), 1).unwrap();
    assert_eq!((ran.answered, ran.failed), (0, 1), "one call, then the end");
    assert!(ran.stopped.unwrap().contains("breach"));
    let version = r#"first=$(echo "$first" | sed 's/1\.0/1.1/')"#;
    let ran = run(&calls, &stand_in(dir, version), 1).unwrap();
    assert!(ran.stopped.unwrap().contains("another version"));

    // The account's limit leaves calls open; an answer of another model is a failure.
    let limit = r#"echo '{"type":"rate_limit_event","rate_limit_info":{"status":"rejected"}}'"#;
    let ran = run(&calls, &stand_in(dir, limit), 1).unwrap();
    assert_eq!((ran.answered, ran.failed), (0, 0));
    assert!(ran.stopped.unwrap().contains("limit"));
    let ran = run(&calls, &stand_in(dir, "model=another"), 1).unwrap();
    assert_eq!((ran.answered, ran.failed), (0, 5), "five in a row end it");
}

#[test]
fn the_two_folders_must_be_apart() {
    let bench = Bench::new();
    let log = &mut bench.log();
    let step = bench
        .screen
        .prepare(&bench.subject, &bench.freeze, &[], log);
    assert_eq!(step.unwrap(), Step::Done);
    let inside = bench.dir.path().join("private/calls");
    assert!(why(bench.screen.start(&inside, log)).contains("apart"));
    assert!(why(bench.screen.start(bench.dir.path(), log)).contains("apart"));
}

#[test]
fn the_list_can_be_made_again_and_leaves_out_what_was_seen() {
    let bench = Bench::new();
    let one = bench.subject.list(&bench.freeze, &[]).unwrap().drawn;
    let two = bench.subject.list(&bench.freeze, &[]).unwrap().drawn;
    assert_eq!((&one.shown, &one.key), (&two.shown, &two.key));
    let seen: Vec<[String; 2]> = one.key.iter().map(|k| k.ids.clone()).collect();
    let other = bench.subject.list(&bench.freeze, &seen).unwrap().drawn;
    for item in &other.key {
        let [p, q] = item.ids.clone();
        assert!(!seen.contains(&[p.clone(), q.clone()]) && !seen.contains(&[q, p]));
    }
    // The freeze binds the list of seen pairs.
    let refused = bench
        .screen
        .prepare(&bench.subject, &bench.freeze, &seen, &mut bench.log());
    assert!(why(refused).contains("seen before"));
}
