//! The run log in a real git repository with a local bare remote.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use coanalysis::run::synthetic::Row;
use coanalysis::run::{
    execute, log_crash, synthetic_tests_text, Error, Freeze, FreezeError, Git, Ledger, LedgerError,
    LogLine, Remote, State, LOG_PATH, RESULTS_PATH, SYNTHETIC_TESTS_PATH,
};

use super::{private, subject, vault};

const BRANCH: &str = "runs";
const SNAPSHOT: &str = "a synthetic snapshot";

fn git(dir: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A bare remote `public.git` and a clone with the committed freeze.
pub struct Repository {
    dir: tempfile::TempDir,
    freeze: Freeze,
}

impl Repository {
    pub fn new(snapshot: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bare = dir.path().join("public.git");
        fs::create_dir(&bare).unwrap();
        git(&bare, &["init", "-q", "--bare", "-b", BRANCH]);
        let new = Self {
            dir,
            freeze: Freeze::compute(snapshot).unwrap(),
        };
        new.clone_as("work");
        new.write(
            &format!("{RESULTS_PATH}/FREEZE.json"),
            &new.freeze.to_json(),
        );
        new.write(SYNTHETIC_TESTS_PATH, &passing(&new.freeze.code));
        new.commit("freeze");
        new.push();
        new
    }

    fn clone_as(&self, name: &str) -> PathBuf {
        let bare = self.dir.path().join("public.git");
        git(
            self.dir.path(),
            &["clone", "-q", bare.to_str().unwrap(), name],
        );
        let work = self.dir.path().join(name);
        git(&work, &["checkout", "-q", "-B", BRANCH]);
        git(&work, &["config", "user.name", "t"]);
        git(&work, &["config", "user.email", "t@example.invalid"]);
        work
    }

    fn work(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.work().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn commit(&self, message: &str) {
        git(&self.work(), &["add", "-A"]);
        git(&self.work(), &["commit", "-q", "-m", message]);
    }

    fn push(&self) {
        git(&self.work(), &["push", "-q", "origin", BRANCH]);
    }

    fn remote(&self) -> Git {
        let git = Git::open(&self.work(), "origin", "public", BRANCH).unwrap();
        git.pausing(Duration::from_millis(1))
    }

    pub fn ledger(&self) -> Ledger<Git> {
        Ledger::new(self.remote(), self.freeze.clone())
    }

    fn bare(&self) -> PathBuf {
        self.dir.path().join("public.git")
    }

    /// Have the remote run a script before it takes a push or after it took one.
    fn hook(&self, name: &str, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = self.bare().join("hooks").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Somebody else pushes a commit with one new file.
    fn push_of_another(&self, clone: &str) {
        let other = self.clone_as(clone);
        fs::write(other.join(clone), "x").unwrap();
        git(&other, &["add", "-A"]);
        git(&other, &["commit", "-q", "-m", "unrelated"]);
        git(&other, &["push", "-q", "origin", BRANCH]);
    }

    /// The checkout: its commit, its state and its log.
    fn checkout(&self) -> [String; 3] {
        let log = fs::read_to_string(self.work().join(LOG_PATH)).unwrap_or_default();
        let status = git(&self.work(), &["status", "--porcelain", "--ignored"]);
        [git(&self.work(), &["rev-parse", "HEAD"]), status, log]
    }

    /// A file as the bare remote holds it.
    pub fn published_file(&self, path: &str) -> String {
        git(&self.bare(), &["show", &format!("{BRANCH}:{path}")])
    }

    /// Every path in the remote's branch.
    fn published(&self) -> Vec<String> {
        let tree = git(&self.bare(), &["ls-tree", "-r", "--name-only", BRANCH]);
        tree.lines().map(str::to_owned).collect()
    }

    /// The log as the bare remote holds it.
    fn log(&self) -> Vec<LogLine> {
        let bare = self.dir.path().join("public.git");
        let text = git(&bare, &["show", &format!("{BRANCH}:{LOG_PATH}")]);
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    pub fn states(&self) -> Vec<State> {
        self.log().iter().map(|line| line.state).collect()
    }
}

/// A table of section 14 with every row passed.
fn passing(code: &str) -> String {
    let rows = Row::ALL.map(|row| {
        let vaults = if row.repeats() { 20 } else { 1 };
        format!("| {} | {vaults} | 9900 | 10000 | x | yes |\n", row.name())
    });
    synthetic_tests_text(code, &rows.concat())
}

fn refusal(result: Result<(), LedgerError>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn lines_reach_the_remote_in_order_and_a_run_happens_once() {
    let repository = Repository::new(SNAPSHOT);
    let mut ledger = repository.ledger();
    ledger.prepare().unwrap();
    let sent = Cell::new(false);
    ledger.scoring(&|| sent.set(true)).unwrap();
    assert!(sent.get());
    assert_eq!(repository.states(), [State::Prepared, State::Scoring]);
    assert!(refusal(repository.ledger().prepare()).contains("no crash is logged"));
    assert!(refusal(ledger.scoring(&|| ())).contains("no crash is logged"));

    // The remote moves on while the run scores: `complete` goes on top.
    repository.push_of_another("other");

    let public = repository.dir.path().join("report");
    fs::create_dir(&public).unwrap();
    fs::write(public.join("report.md"), "results\n").unwrap();
    ledger.complete(&public, RESULTS_PATH).unwrap();
    assert_eq!(
        repository.states(),
        [State::Prepared, State::Scoring, State::Complete]
    );
    let bare = repository.dir.path().join("public.git");
    let shown = format!("{BRANCH}:{RESULTS_PATH}/report.md");
    assert_eq!(git(&bare, &["show", &shown]), "results\n");
    assert!(refusal(repository.ledger().prepare()).contains("complete"));
    assert!(refusal(ledger.complete(&public, RESULTS_PATH)).contains("not `scoring`"));
}

#[test]
fn a_crash_is_logged_and_allows_one_rerun() {
    let repository = Repository::new(SNAPSHOT);
    for attempt in 0..2 {
        let mut ledger = repository.ledger();
        ledger.prepare().unwrap();
        ledger.scoring(&|| ()).unwrap();
        ledger.crashed("signal 9", "shuffles").unwrap();
        let last = repository.log().pop().unwrap();
        assert_eq!(last.state, State::Crashed, "attempt {attempt}");
        assert_eq!(last.status.as_deref(), Some("signal 9"));
        assert_eq!(last.stage.as_deref(), Some("shuffles"));
    }
    assert!(refusal(repository.ledger().prepare()).contains("one rerun"));
}

#[test]
fn nothing_starts_from_the_wrong_place() {
    let repository = Repository::new(SNAPSHOT);
    let work = repository.work();

    repository.write("stray", "x");
    assert!(refusal(repository.ledger().prepare()).contains("not clean"));
    repository.commit("local only");
    assert!(refusal(repository.ledger().prepare()).contains("not on the remote branch"));
    repository.push();
    repository.ledger().prepare().unwrap();
    // `prepared` waits in the log, the one file that may differ.
    repository.ledger().prepare().unwrap();

    let strange = Git::open(&work, "origin", "DreamLab-AI/VisionClaw", BRANCH).unwrap();
    let result = Ledger::new(strange, repository.freeze.clone()).prepare();
    assert!(refusal(result).contains("not the public repository"));

    let changed = Freeze {
        code: "other".into(),
        ..repository.freeze.clone()
    };
    let result = Ledger::new(repository.remote(), changed).prepare();
    assert!(matches!(
        result,
        Err(LedgerError::Freeze(FreezeError::Differs("code")))
    ));

    // The branch name is fixed: another branch's log could lack a line.
    git(&work, &["checkout", "-q", "-b", "elsewhere"]);
    let elsewhere = Git::open(&work, "origin", "public", BRANCH);
    assert!(refusal(elsewhere.map(drop)).contains("is not checked out"));
}

#[test]
fn the_synthetic_tests_must_be_of_the_frozen_code() {
    let repository = Repository::new(SNAPSHOT);
    repository.write(SYNTHETIC_TESTS_PATH, &passing("older code"));
    repository.commit("an older table");
    repository.push();
    let result = repository.ledger().prepare();
    assert!(matches!(
        result,
        Err(LedgerError::Freeze(FreezeError::Tests(_)))
    ));
    git(&repository.work(), &["rm", "-q", SYNTHETIC_TESTS_PATH]);
    repository.commit("none");
    repository.push();
    let result = repository.ledger().prepare();
    assert!(refusal(result).contains("not of this code"));
}

#[test]
fn a_file_git_ignores_in_a_frozen_folder_is_refused() {
    let repository = Repository::new(SNAPSHOT);
    repository.write(".gitignore", "*.log\n");
    repository.write("crates/coanalysis/src/lib.rs", "");
    repository.commit("sources");
    repository.push();
    repository.write("elsewhere.log", "x");
    repository.ledger().prepare().unwrap();
    repository.write("crates/coanalysis/src/odd.log", "x");
    assert!(refusal(repository.ledger().prepare()).contains("odd.log"));
}

/// Reading a public repository needs no credentials, so only a push shows that
/// they are missing. It is tried before any work.
#[test]
fn a_push_that_will_be_refused_shows_before_the_work() {
    let repository = Repository::new(SNAPSHOT);
    let before = repository.checkout();
    let gone = repository.dir.path().join("gone/public");
    let set = ["remote", "set-url", "--push", "origin"];
    git(
        &repository.work(),
        &[&set[..], &[gone.to_str().unwrap()]].concat(),
    );
    let result = repository.ledger().prepare();
    assert!(refusal(result).contains("push --quiet --dry-run"));
    assert_eq!(repository.checkout(), before);
}

/// A `scoring` line that did not land leaves the checkout as it was, and the next
/// attempt goes through. Before, it stayed as a commit that anybody's next push
/// published, which forbade the run for good.
#[test]
fn a_refused_scoring_line_leaves_nothing_behind() {
    let refused = |repository: &Repository, moved: bool| {
        let mut ledger = repository.ledger();
        ledger.prepare().unwrap();
        let before = repository.checkout();
        if moved {
            repository.push_of_another("other");
        }
        let sent = Cell::new(false);
        let result = ledger.scoring(&|| sent.set(true));
        assert!(!sent.get(), "nothing may be scored");
        assert_eq!(repository.checkout(), before);
        assert!(!repository.published().iter().any(|path| path == LOG_PATH));
        refusal(result)
    };
    let again = |repository: &Repository| {
        let mut ledger = repository.ledger();
        ledger.prepare().unwrap();
        ledger.scoring(&|| ()).unwrap();
        let scorings = repository.states();
        let scorings = scorings.iter().filter(|s| **s == State::Scoring);
        assert_eq!(scorings.count(), 1);
        ledger.crashed("signal 9", "scores").unwrap();
    };

    // A hook of the remote says no.
    let repository = Repository::new(SNAPSHOT);
    repository.hook("pre-receive", "exit 1");
    assert!(refused(&repository, false).contains("[remote rejected]"));
    fs::remove_file(repository.bare().join("hooks/pre-receive")).unwrap();
    again(&repository);

    // The branch moved.
    let repository = Repository::new(SNAPSHOT);
    assert!(refused(&repository, true).contains("moved on the remote"));
    let pull = ["pull", "-q", "--ff-only", "origin", BRANCH];
    git(&repository.work(), &pull);
    again(&repository);

    // It moves while the push is under way.
    let repository = Repository::new(SNAPSHOT);
    let moving = "[ -e moved ] && exit 0; touch moved
        new=$(git -c user.name=t -c user.email=t@example.invalid commit-tree -p runs -m unrelated 'runs^{tree}')
        env -u GIT_QUARANTINE_PATH git update-ref refs/heads/runs $new; exit 0";
    repository.hook("update", moving);
    refused(&repository, false);
    git(&repository.work(), &pull);
    again(&repository);
}

/// Kills the program that takes the push, so that no answer comes: once the branch
/// is updated, or the first time before anything is.
const DIES_AFTER: &str = "[ \"$1\" = committed ] && kill -9 $PPID; exit 0";
const DIES_ONCE_BEFORE: &str = "[ -e died ] || { touch died; kill -9 $PPID; }";

#[test]
fn a_lost_answer_is_resolved_by_reading_the_remote() {
    for (hook, script) in [
        ("reference-transaction", DIES_AFTER),
        ("pre-receive", DIES_ONCE_BEFORE),
    ] {
        let repository = Repository::new(SNAPSHOT);
        let mut ledger = repository.ledger();
        ledger.prepare().unwrap();
        repository.hook(hook, script);
        let sent = Cell::new(false);
        ledger.scoring(&|| sent.set(true)).unwrap();
        assert!(sent.get());
        assert_eq!(repository.states(), [State::Prepared, State::Scoring]);
        let [head, status, _] = repository.checkout();
        assert_eq!(head, git(&repository.bare(), &["rev-parse", BRANCH]));
        assert_eq!(status, "", "the checkout follows");
    }
}

/// The answer is lost and the remote cannot be read: nothing is concluded, and the
/// run can be closed when it can be read again.
#[test]
fn an_unreadable_remote_leaves_the_outcome_open() {
    let dir = tempfile::tempdir().unwrap();
    let vault_dir = dir.path().join("vault");
    vault(&vault_dir);
    let subject = subject(&vault_dir);
    let repository = Repository::new(subject.digest());
    let place = private(&dir.path().join("private"));
    let gone = "[ \"$1\" = committed ] && { mv ../public.git ../away.git; kill -9 $PPID; }; exit 0";
    repository.hook("reference-transaction", gone);
    let result = execute(&subject, &place, &mut repository.ledger());
    assert!(matches!(
        result,
        Err(Error::ScoringUnresolved(LedgerError::Unresolved(_)))
    ));
    assert_eq!(place.last_stage().as_deref(), Some("scoring line"));

    fs::rename(repository.dir.path().join("away.git"), repository.bare()).unwrap();
    fs::remove_file(repository.bare().join("hooks/reference-transaction")).unwrap();
    log_crash(&place, &mut repository.ledger(), "answer lost").unwrap();
    assert_eq!(
        repository.states(),
        [State::Prepared, State::Scoring, State::Crashed]
    );
    assert!(place.last_stage().is_none());
}

/// Between the lines of a run, hours apart, the runner sends its own files only,
/// and refuses if the checkout is not as it left it.
#[test]
fn only_what_the_runner_wrote_is_published() {
    type Meddle = fn(&Repository);
    let cases: [(&str, Meddle, &str); 6] = [
        (
            "a commit",
            |r| {
                r.write("draft", "x");
                r.commit("draft");
            },
            "is not the runner's",
        ),
        (
            "a pushed commit",
            |r| {
                r.write("draft", "x");
                r.commit("draft");
                r.push();
            },
            "is not the runner's",
        ),
        (
            "a staged file",
            |r| {
                r.write("draft", "x");
                git(&r.work(), &["add", "draft"]);
            },
            "draft is staged",
        ),
        (
            "a stray result",
            |r| r.write(&format!("{RESULTS_PATH}/notes.txt"), "x"),
            "notes.txt",
        ),
        (
            "a foreign line",
            |r| {
                let log = r.checkout()[2].clone();
                r.write(
                    LOG_PATH,
                    &(log.clone() + log.lines().last().unwrap() + "\n"),
                );
            },
            "did not make",
        ),
        (
            "another branch",
            |r| {
                git(&r.work(), &["checkout", "-q", "-b", "elsewhere"]);
            },
            "is not checked out",
        ),
    ];
    for (what, meddle, why) in cases {
        let repository = Repository::new(SNAPSHOT);
        let mut ledger = repository.ledger();
        ledger.prepare().unwrap();
        ledger.scoring(&|| ()).unwrap();
        meddle(&repository);
        let before = repository.published();
        let public = repository.dir.path().join("report");
        fs::create_dir(&public).unwrap();
        fs::write(public.join("report.md"), "results\n").unwrap();
        let result = refusal(ledger.complete(&public, RESULTS_PATH));
        assert!(result.contains(why), "{what}: {result}");
        let result = refusal(ledger.crashed("signal 9", "scores"));
        assert!(result.contains(why), "{what}: {result}");
        assert_eq!(repository.published(), before, "{what}");
        let states = repository.states();
        assert_eq!(states.last(), Some(&State::Scoring), "{what}");
    }
}

/// Elsewhere in the checkout work may go on: it stays there, and a branch that
/// moved gives no conflict and no second line.
#[test]
fn a_dirty_tree_does_not_stop_the_last_line() {
    let repository = Repository::new(SNAPSHOT);
    repository.write("tracked", "one");
    repository.commit("a file");
    repository.push();
    let mut ledger = repository.ledger();
    ledger.prepare().unwrap();
    ledger.scoring(&|| ()).unwrap();
    repository.write("tracked", "two");
    repository.write("untracked", "x");
    repository.push_of_another("other");
    let public = repository.dir.path().join("report");
    fs::create_dir(&public).unwrap();
    fs::write(public.join("report.md"), "results\n").unwrap();
    ledger.complete(&public, RESULTS_PATH).unwrap();
    assert_eq!(
        repository.states(),
        [State::Prepared, State::Scoring, State::Complete]
    );
    let published = repository.published();
    assert!(published.contains(&"other".to_owned()));
    assert!(!published.contains(&"untracked".to_owned()));
    let shown = format!("{BRANCH}:tracked");
    assert_eq!(git(&repository.bare(), &["show", &shown]), "one");
    let left = fs::read_to_string(repository.work().join("tracked")).unwrap();
    assert_eq!(left, "two");
}

/// The remote branch moves between the check and the `scoring` line.
#[test]
fn scoring_is_not_sent_past_another_push() {
    struct Moving<'r>(Git, &'r Repository);
    impl Remote for Moving<'_> {
        fn check(&mut self, freeze: &Freeze) -> Result<String, LedgerError> {
            self.0.check(freeze)
        }
        fn log(&mut self) -> Result<String, LedgerError> {
            self.0.log()
        }
        fn note(&mut self, line: &str) -> Result<(), LedgerError> {
            self.0.note(line)
        }
        fn push(
            &mut self,
            line: &str,
            files: Option<(&Path, &str)>,
            sent: &dyn Fn(),
        ) -> Result<(), LedgerError> {
            self.1.push_of_another("other");
            self.0.push(line, files, sent)
        }
        fn is_git(&self) -> bool {
            true
        }
    }
    let repository = Repository::new(SNAPSHOT);
    let remote = repository.remote();
    let mut ledger = Ledger::new(Moving(remote, &repository), repository.freeze.clone());
    ledger.prepare().unwrap();
    let sent = Cell::new(false);
    let result = ledger.scoring(&|| sent.set(true));
    assert!(refusal(result).contains("moved on the remote"));
    assert!(!sent.get(), "nothing may be scored");
}

/// Does something after a line is out, or instead of sending it.
struct Trap<A, I>(Git, A, I);

impl<A: Fn(&str), I: Fn(&str) -> bool> Remote for Trap<A, I> {
    fn check(&mut self, freeze: &Freeze) -> Result<String, LedgerError> {
        self.0.check(freeze)
    }
    fn log(&mut self) -> Result<String, LedgerError> {
        self.0.log()
    }
    fn note(&mut self, line: &str) -> Result<(), LedgerError> {
        self.0.note(line)
    }
    fn push(
        &mut self,
        line: &str,
        files: Option<(&Path, &str)>,
        sent: &dyn Fn(),
    ) -> Result<(), LedgerError> {
        if self.2(line) {
            return Err(LedgerError::Repository("the line was stopped".into()));
        }
        self.0.push(line, files, sent)?;
        self.1(line);
        Ok(())
    }
    fn is_git(&self) -> bool {
        true
    }
}

/// The runner itself, through git, with a failure injected after `scoring`.
#[test]
fn a_run_that_fails_after_scoring_logs_its_crash() {
    let dir = tempfile::tempdir().unwrap();
    let vault_dir = dir.path().join("vault");
    vault(&vault_dir);
    let subject = subject(&vault_dir);
    let repository = Repository::new(subject.digest());
    let place = private(&dir.path().join("private"));
    let partial = place.partial();

    // The crash cannot be logged: its cause is told all the same, and it can be
    // logged later.
    let block = |line: &str| {
        if line.contains("\"scoring\"") {
            fs::remove_file(partial.join("stage")).unwrap();
            fs::create_dir(partial.join("stage")).unwrap();
        }
    };
    let trap = Trap(repository.remote(), block, |line: &str| {
        line.contains("\"crashed\"")
    });
    let mut ledger = Ledger::new(trap, repository.freeze.clone());
    let error = execute(&subject, &place, &mut ledger).unwrap_err();
    let text = error.to_string();
    assert!(matches!(
        error,
        Error::CrashNotLogged {
            stage: "scores",
            cause: Some(_),
            ..
        }
    ));
    for part in [
        "at stage scores",
        "directory",
        "the line was stopped",
        "coanalysis crashed",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    fs::remove_dir(partial.join("stage")).unwrap();
    fs::write(partial.join("stage"), "scores\n").unwrap();
    log_crash(&place, &mut repository.ledger(), "101").unwrap();
    let last = repository.log().pop().unwrap();
    assert_eq!(last.state, State::Crashed);
    assert_eq!(last.stage.as_deref(), Some("scores"));
    assert!(!partial.exists() && !place.finished().exists());

    // The one rerun, stopped while it writes its report: no score may stay behind.
    let aside = dir.path().join("private/coanalysis-debian-1.crashed-2");
    let no_room = |line: &str| {
        if line.contains("\"scoring\"") {
            // The report is written after the private files.
            fs::create_dir_all(partial.join("public/report.json")).unwrap();
        }
    };
    let trap = Trap(repository.remote(), no_room, |_: &str| false);
    let mut ledger = Ledger::new(trap, repository.freeze.clone());
    let result = execute(&subject, &place, &mut ledger);
    assert!(matches!(
        result,
        Err(Error::Crashed {
            stage: "report",
            ..
        })
    ));
    assert_eq!(repository.states().last(), Some(&State::Crashed));
    let left: Vec<_> = fs::read_dir(&aside).unwrap().flatten().collect();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].file_name(), "stage");

    // Another vault's run goes through to the end.
    let repository = Repository::new(subject.digest());
    let mut ledger = repository.ledger();
    execute(&subject, &place, &mut ledger).unwrap();
    assert_eq!(repository.states().last(), Some(&State::Complete));
}
