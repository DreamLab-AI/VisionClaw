//! The directional screen by language models from list to report, on a made-up vault
//! with a stand-in for the program that asks a model.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use coanalysis::run::screen_log::{Log, State, LOG, RESULTS};
use coanalysis::run::synthetic as vaults;
use coanalysis::screen::calls::Model;
use coanalysis::screen::draw::{Key, Shown, Sizes};
use coanalysis::screen::flow::{GivenUp, Screen, Step, Subject};
use coanalysis::screen::freeze::ScreenFreeze;
use coanalysis::screen::runner::{run, Program};
use coanalysis::screen::seen::Seen;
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
        "#!/bin/sh\nmodel=$3\nitem=$(cat)\n\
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
    Program { path, plain: false }
}

/// `body` for the calls of the screen alone, and not for the made-up question before.
fn for_items(body: &str) -> String {
    format!("case \"$item\" in *'=== PAGE'*) {body} ;; esac")
}

/// Add `line` to the end of one in every `every` pages.
fn add_to_pages(folder: &Path, line: &str, every: usize) {
    let mut files: Vec<PathBuf> = Vec::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|end| end == "md") {
                files.push(path);
            }
        }
    }
    files.sort();
    for path in files.iter().step_by(every) {
        let text = std::fs::read_to_string(path).unwrap();
        std::fs::write(path, format!("{}\n{line}\n", text.trim_end())).unwrap();
    }
}

impl Bench {
    fn new() -> Self {
        Self::with(|_| ())
    }

    fn with(change: impl Fn(&Path)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        vaults::write(&Row::Better.spec(Size::Small), &vault).unwrap();
        change(&vault);
        let subject = Subject::rehearsal(&vault, sizes()).unwrap();
        let screen = Screen::open(&dir.path().join("private"), Some(&vault)).unwrap();
        let program = stand_in(dir.path(), "");
        let (context, _) = program.probe().unwrap();
        let freeze =
            ScreenFreeze::compute(subject.digest(), &Seen::none(), &context, None).unwrap();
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
        let step = self
            .screen
            .prepare(&self.subject, &self.freeze, &Seen::none(), log);
        assert_eq!(step.unwrap(), Step::Done);
        assert_eq!(self.screen.start(&self.calls(), log).unwrap().0, Step::Done);
    }

    fn published(&self, name: &str) -> PathBuf {
        self.dir.path().join("public").join(RESULTS).join(name)
    }

    /// The steps in the log, and its lines.
    fn lines(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.dir.path().join("public").join(LOG)).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// Take the last line of the log away, as if its push had failed.
    fn unpush(&self) {
        let path = self.dir.path().join("public").join(LOG);
        let text = std::fs::read_to_string(&path).unwrap();
        let kept: Vec<&str> = text.lines().collect();
        std::fs::write(&path, kept[..kept.len() - 1].join("\n") + "\n").unwrap();
    }

    /// Asked, answered and collected.
    fn ask(&self) {
        self.begin();
        run(&self.calls(), &self.program, 8).unwrap();
        self.screen.collect(&self.calls(), &mut self.log()).unwrap();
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
    assert!(why(screen.score(&calls, log)).contains("still open"));
    let first = dir.join("0001.json");
    let aside = bench.dir.path().join("aside");
    std::fs::rename(&first, &aside).unwrap();
    let ran = run(&calls, &bench.program, 8).unwrap();
    assert_eq!((ran.failed, ran.left, ran.stopped), (0, 0, None));
    let (kept, all) = screen.collect(&calls, log).unwrap();
    assert_eq!(kept + 1, all);
    assert!(why(screen.score(&calls, log)).contains("still open"));
    let copy = bench.dir.path().join("copy");
    copy_folder(screen.folder(), &copy.join("coanalysis-model-screen-1"));
    let copy = Screen::open(&copy, None).unwrap();
    assert!(why(copy.score(&calls, log)).contains("still open"));

    std::fs::rename(&aside, &first).unwrap();
    assert_eq!(run(&calls, &bench.program, 1).unwrap().answered, 1);
    assert_eq!(screen.collect(&calls, log).unwrap(), (all, all));
    screen.score(&calls, log).unwrap();
    let folder = bench.dir.path().join("public").join(RESULTS);
    let text = std::fs::read_to_string(folder.join("model-screen-report.md")).unwrap();
    assert!(text.starts_with(&format!("# {HEADLINE}")));
    assert!(text.contains("not reliable, a gate failed"));
    let public: Value = read(&folder.join("model-screen-report.json"));
    assert_eq!(public["models_only"], true);
    // The stand-in says no to all, so it cannot tell known links from others.
    assert!(public["methods"]
        .as_array()
        .unwrap()
        .iter()
        .all(|m| m["label"].is_null()));
    for item in &key {
        for id in &item.ids {
            assert!(!text.contains(id.as_str()) && !public.to_string().contains(id.as_str()));
        }
    }

    // Once.
    assert!(why(screen.score(&calls, log)).contains("complete"));
    std::fs::remove_dir_all(screen.folder().join("result")).unwrap();
    assert!(why(screen.score(&calls, log)).contains("complete"));
    assert!(why(copy.score(&calls, log)).contains("still open"));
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
    screen.give_up(GivenUp::DataLost, log).unwrap();
    assert!(why(screen.score(&calls, log)).contains("given up"));
    let other = Screen::open(&bench.dir.path().join("other"), None).unwrap();
    let again = other.prepare(&bench.subject, &bench.freeze, &Seen::none(), log);
    assert!(why(again).contains("given up"));
    let text = std::fs::read_to_string(bench.dir.path().join("public").join(LOG)).unwrap();
    assert!(text.contains(State::Void.name()) && text.contains("data-lost"));
}

/// The public log says that a result is about to be known before anything is worked out,
/// and a push that failed can only be made up for with the same report.
#[test]
fn no_result_without_a_public_trace() {
    let bench = Bench::new();
    bench.ask();
    let (screen, calls, log) = (&bench.screen, bench.calls(), &mut bench.log());
    // The log can be read and not written: nothing is worked out.
    let path = bench.dir.path().join("public").join(LOG);
    let may_write = std::fs::metadata(&path).unwrap().permissions();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
    assert!(screen.score(&calls, log).is_err());
    assert!(!screen.folder().join("result").exists());
    std::fs::set_permissions(&path, may_write).unwrap();

    screen.score(&calls, log).unwrap();
    let lines = bench.lines();
    let states: Vec<_> = lines.iter().map(|l| l["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["listing", "asking", "scoring", "complete"]);
    assert!(lines[2]["answers"].is_string() && lines[2]["report"].is_null());
    assert!(lines[3]["report"].is_string());

    // `complete` did not land. The same command publishes the same report.
    let report = bench.published("model-screen-report.json");
    let first = std::fs::read(&report).unwrap();
    bench.unpush();
    std::fs::remove_file(&report).unwrap();
    screen.score(&calls, log).unwrap();
    assert_eq!(std::fs::read(&report).unwrap(), first);
    assert_eq!(bench.lines()[3]["report"], lines[3]["report"]);

    // Given up with the report made: the line names it, and it is published.
    bench.unpush();
    std::fs::remove_file(&report).unwrap();
    screen.give_up(GivenUp::OwnerEndsIt, log).unwrap();
    assert_eq!(std::fs::read(&report).unwrap(), first);
    let last = bench.lines().pop().unwrap();
    assert_eq!(last["state"], "void");
    assert_eq!(last["report"], lines[3]["report"]);
    assert!(why(screen.score(&calls, log)).contains("given up"));
}

#[test]
fn models_are_asked_once_and_from_one_folder() {
    let bench = Bench::new();
    bench.begin();
    let (screen, calls, log) = (&bench.screen, bench.calls(), &mut bench.log());
    assert!(why(screen.start(&calls, log)).contains("written before"));
    let other = bench.dir.path().join("second");
    let error = why(screen.start(&other, log));
    assert!(error.contains("folder of the calls"), "{error}");
    // Nor by taking the mark away, or from a copy of the private folder.
    std::fs::remove_file(screen.folder().join("started")).unwrap();
    assert!(why(screen.start(&other, log)).contains("folder of the calls"));
    run(&calls, &bench.program, 8).unwrap();
    assert!(why(screen.start(&calls, log)).contains("written before"));
    // Answers of another folder are not taken.
    copy_tree(&calls, &other);
    assert!(why(screen.collect(&other, log)).contains("folder of the calls"));
    screen.collect(&calls, log).unwrap();

    // An answer changed after it was taken in stops the score, wherever it was changed.
    let one = calls
        .join("answers")
        .join(Model::Opus.id())
        .join("0001.json");
    let before = std::fs::read_to_string(&one).unwrap();
    std::fs::write(&one, before.replace("no", "yes")).unwrap();
    assert!(why(screen.score(&calls, log)).contains("log of calls"));
    std::fs::remove_file(&one).unwrap();
    assert!(why(screen.score(&calls, log)).contains("gone"));
    std::fs::write(&one, before).unwrap();
    let kept = screen.folder().join("answers.jsonl");
    let before = std::fs::read_to_string(&kept).unwrap();
    std::fs::write(&kept, before.replacen("no", "yes", 1)).unwrap();
    assert!(screen.score(&calls, log).is_err());
    std::fs::write(&kept, before).unwrap();
    assert_eq!(bench.lines().len(), 2, "nothing was scored so far");
    screen.score(&calls, log).unwrap();
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let to = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_tree(&path, &to);
        } else {
            std::fs::copy(&path, to).unwrap();
        }
    }
}

const HOOK: &str = r#"echo '{"type":"system","subtype":"hook_response","output":"a note"}'"#;

#[test]
fn a_call_that_is_given_more_ends_the_screen() {
    let bench = Bench::new();
    bench.begin();
    let (screen, calls, dir) = (&bench.screen, bench.calls(), bench.dir.path());
    let ran = run(&calls, &stand_in(dir, &for_items(HOOK)), 1).unwrap();
    assert_eq!((ran.answered, ran.failed), (0, 1), "one call, then the end");
    assert!(ran.stopped.unwrap().contains("breach"));
    // For good, even with a clean program.
    let log = &mut bench.log();
    assert!(why(run(&calls, &stand_in(dir, ""), 1)).contains("given up"));
    assert!(why(screen.collect(&calls, log)).contains("context-not-clean"));
    screen.give_up(GivenUp::ContextNotClean, log).unwrap();
    let last = bench.lines().pop().unwrap();
    assert_eq!(
        (&last["state"], &last["reason"]),
        (&json!("void"), &json!("context-not-clean"))
    );
    let other = Screen::open(&dir.join("other"), None).unwrap();
    let again = other.prepare(&bench.subject, &bench.freeze, &Seen::none(), log);
    assert!(why(again).contains("given up"), "the snapshot is spent");
}

/// A program that was updated since the freeze is found before a pair is asked about, so
/// it costs nothing.
#[test]
fn a_changed_program_is_found_before_the_first_call() {
    let bench = Bench::new();
    bench.begin();
    let (calls, dir) = (bench.calls(), bench.dir.path());
    let version = r#"first=$(echo "$first" | sed 's/1\.0/1.1/')"#;
    for changed in [version, HOOK] {
        let error = why(run(&calls, &stand_in(dir, changed), 1));
        assert!(error.contains("nothing was asked"), "{error}");
        assert!(!calls.join("answers").exists());
    }
    let ran = run(&calls, &stand_in(dir, ""), 8).unwrap();
    assert_eq!((ran.failed, ran.left, ran.stopped), (0, 0, None));
}

#[test]
fn an_outage_or_a_limit_leaves_calls_open() {
    let bench = Bench::new();
    bench.begin();
    let (calls, dir) = (bench.calls(), bench.dir.path());
    let all = |ran: &coanalysis::screen::runner::Ran| ran.left;
    let limit = r#"echo '{"type":"rate_limit_event","rate_limit_info":{"status":"rejected"}}'"#;
    let first = run(&calls, &stand_in(dir, &for_items(limit)), 1).unwrap();
    assert_eq!((first.answered, first.failed), (0, 0));
    assert!(first.stopped.clone().unwrap().contains("limit"));
    // An answer of another model is a failure, and five in a row end the run.
    let ran = run(&calls, &stand_in(dir, &for_items("model=another")), 1).unwrap();
    assert_eq!((ran.answered, ran.failed), (0, 5));
    assert_eq!(all(&ran) + 5, all(&first));
    // An answer lost after its line in the log is written again, not asked for again.
    run(&calls, &bench_program(dir), 8).unwrap();
    let one = calls
        .join("answers")
        .join(Model::Opus.id())
        .join("0009.json");
    let before = std::fs::read(&one).unwrap();
    std::fs::remove_file(&one).unwrap();
    let ran = run(&calls, &bench_program(dir), 1).unwrap();
    assert_eq!(ran.answered, 0);
    assert_eq!(std::fs::read(&one).unwrap(), before);
}

fn bench_program(dir: &Path) -> Program {
    stand_in(dir, "")
}

/// When nothing works any more, the calls that got no answer stay open, also if an
/// earlier call is answered after the run has stopped.
#[test]
fn calls_without_an_answer_stay_open_when_five_fail_in_a_row() {
    let bench = Bench::new();
    bench.begin();
    let (calls, dir) = (bench.calls(), bench.dir.path());
    let slots = dir.join("slots");
    std::fs::create_dir(&slots).unwrap();
    // The first call is slow and is answered; the others end without a word.
    let body = format!(
        "if mkdir {}/first 2>/dev/null; then sleep 12; else exit 1; fi",
        slots.display()
    );
    let ran = run(&calls, &stand_in(dir, &for_items(&body)), 6).unwrap();
    assert_eq!((ran.answered, ran.failed), (1, 0), "{ran:?}");
    assert!(ran.stopped.is_some());
    let left = ran.left;
    let ran = run(&calls, &bench_program(dir), 8).unwrap();
    assert_eq!((ran.answered, ran.failed, ran.left), (left, 0, 0));
}

/// The call that met the limit stays open; one that had used up its tries has failed.
#[test]
fn the_limit_leaves_only_its_own_call_open() {
    let bench = Bench::new();
    bench.begin();
    let (calls, dir) = (bench.calls(), bench.dir.path());
    let tries = dir.join("tries");
    let body = format!(
        "echo x >> {0}; if [ $(wc -l < {0}) -le 3 ]; then exit 1; fi; \
         echo '{{\"type\":\"rate_limit_event\",\"rate_limit_info\":{{\"status\":\"rejected\"}}}}'",
        tries.display()
    );
    let ran = run(&calls, &stand_in(dir, &for_items(&body)), 1).unwrap();
    assert_eq!((ran.answered, ran.failed), (0, 1), "{ran:?}");
    assert!(ran.stopped.unwrap().contains("limit"));
    let left = ran.left;
    let ran = run(&calls, &bench_program(dir), 8).unwrap();
    assert_eq!((ran.answered, ran.left), (left, 0));
}

/// Each repeated pair is asked about three times more: swapped, as it was, and in the
/// second wording.
#[test]
fn the_three_repeats_are_written_as_the_rules_say() {
    let bench = Bench::new();
    bench.begin();
    let calls: Vec<Value> = read(&bench.screen.folder().join("calls.json"));
    let request = |call: &Value| {
        let model = if call["model"] == "opus" {
            Model::Opus
        } else {
            Model::Sonnet
        };
        let name = format!("{}.json", call["name"].as_str().unwrap());
        let path = bench.calls().join("requests").join(model.id()).join(name);
        read::<Value>(&path)
    };
    let of = |pass: &str| -> Vec<&Value> { calls.iter().filter(|c| c["pass"] == pass).collect() };
    let (pairs, repeats) = (of("full").len() / 2, 2 * sizes().repeats);
    assert_eq!(calls.len(), 4 * pairs + 3 * repeats);
    for pass in ["again", "same-order", "reworded"] {
        assert_eq!(of(pass).len(), repeats, "{pass}");
        for call in of(pass) {
            let first = *of("full")
                .iter()
                .find(|c| c["pair"] == call["pair"] && c["model"] == call["model"])
                .unwrap();
            let (one, two) = (request(first), request(call));
            let same = [one["prompt"] == two["prompt"], one["item"] == two["item"]];
            let wanted = match pass {
                "again" => [true, false],
                "same-order" => [true, true],
                _ => [false, true],
            };
            assert_eq!(same, wanted, "{pass}");
        }
    }
}

/// One page with markup in its text must not be able to stop a screen.
#[test]
fn pages_with_markup_are_passed_over_and_counted() {
    let bench = Bench::with(|vault| {
        add_to_pages(
            vault,
            "- a last line that speaks of urn:example:thing in passing",
            6,
        );
    });
    let made = bench.subject.list(&bench.freeze, &Seen::none()).unwrap();
    assert_eq!(made.checks.markup, 0);
    assert!(made
        .drawn
        .shown
        .iter()
        .all(|s| !s.a.text.contains("urn:") && !s.b.text.contains("urn:")));
    let passed: usize = made.drawn.counts.arms.iter().map(|(_, of)| of.markup).sum();
    assert!(passed > 0);
    bench.begin();
}

#[test]
fn the_two_folders_must_be_apart() {
    let bench = Bench::new();
    let log = &mut bench.log();
    let step = bench
        .screen
        .prepare(&bench.subject, &bench.freeze, &Seen::none(), log);
    assert_eq!(step.unwrap(), Step::Done);
    let inside = bench.dir.path().join("private/calls");
    assert!(why(bench.screen.start(&inside, log)).contains("apart"));
    assert!(why(bench.screen.start(bench.dir.path(), log)).contains("apart"));
}

#[test]
fn the_list_can_be_made_again_and_leaves_out_what_was_seen() {
    let bench = Bench::new();
    let one = bench
        .subject
        .list(&bench.freeze, &Seen::none())
        .unwrap()
        .drawn;
    let two = bench
        .subject
        .list(&bench.freeze, &Seen::none())
        .unwrap()
        .drawn;
    assert_eq!((&one.shown, &one.key), (&two.shown, &two.key));
    let seen: Vec<[String; 2]> = one.key.iter().map(|k| k.ids.clone()).collect();
    let list = Seen::new(seen.clone(), [1; 32]).unwrap();
    let other = bench.subject.list(&bench.freeze, &list).unwrap().drawn;
    for item in &other.key {
        let [p, q] = item.ids.clone();
        assert!(!seen.contains(&[p.clone(), q.clone()]) && !seen.contains(&[q, p]));
    }
    // The freeze binds the list of seen pairs.
    let refused = bench
        .screen
        .prepare(&bench.subject, &bench.freeze, &list, &mut bench.log());
    assert!(why(refused).contains("seen before"));
}

/// Whether this is the process in which test `name` goes on, with a umask that lets
/// others read what is made without a mode. Any other process starts that one and waits.
fn with_an_open_umask(name: &str) -> bool {
    const INNER: &str = "COANALYSIS_TEST_WITH_OPEN_UMASK";
    if std::env::var_os(INNER).is_some() {
        return true;
    }
    let done = std::process::Command::new("sh")
        .args(["-c", "umask 022 && exec \"$0\" \"$@\""])
        .arg(std::env::current_exe().unwrap())
        .args([name, "--exact"])
        .env(INNER, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(
        done.status.success() && said.contains("1 passed"),
        "{said}{}",
        String::from_utf8_lossy(&done.stderr)
    );
    false
}

/// Requests, answers and streams hold page texts: nobody else may read them, whatever
/// the umask is.
#[test]
fn the_folder_of_the_calls_is_of_this_user_alone() {
    if !with_an_open_umask("the_folder_of_the_calls_is_of_this_user_alone") {
        return;
    }
    let bench = Bench::new();
    let (screen, calls, log) = (&bench.screen, bench.calls(), &mut bench.log());
    let set = |mode| {
        std::fs::set_permissions(&calls, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let step = screen.prepare(&bench.subject, &bench.freeze, &Seen::none(), log);
    assert_eq!(step.unwrap(), Step::Done);

    // One that is there already and is open to others gets no request.
    std::fs::create_dir(&calls).unwrap();
    set(0o755);
    assert!(why(screen.start(&calls, log)).contains("not 0700"));
    assert_eq!(std::fs::read_dir(&calls).unwrap().count(), 0);
    std::fs::remove_dir(&calls).unwrap();

    assert_eq!(screen.start(&calls, log).unwrap().0, Step::Done);
    run(&calls, &bench.program, 8).unwrap();
    let (mut open, mut files, mut folders) = (vec![calls.clone()], 0, 0);
    while let Some(path) = open.pop() {
        let found = std::fs::metadata(&path).unwrap();
        let mode = found.permissions().mode() & 0o7777;
        if found.is_dir() {
            assert_eq!(mode, 0o700, "{}", path.display());
            folders += 1;
            open.extend(std::fs::read_dir(path).unwrap().map(|e| e.unwrap().path()));
        } else {
            assert_eq!(mode, 0o600, "{}", path.display());
            files += 1;
        }
    }
    // Requests, answers and streams, each with a folder for either model; the context
    // and the log of calls.
    let asked: Vec<Value> = read(&screen.folder().join("calls.json"));
    assert_eq!((folders, files), (1 + 3 * 3, 3 * asked.len() + 2));

    // Nor is it used once it was opened.
    for mode in [0o750, 0o701] {
        set(mode);
        assert!(why(run(&calls, &bench.program, 1)).contains("not 0700"));
        assert!(why(screen.collect(&calls, log)).contains("not 0700"));
        assert!(why(screen.score(&calls, log)).contains("not 0700"));
    }
    set(0o700);
    screen.collect(&calls, log).unwrap();
}
