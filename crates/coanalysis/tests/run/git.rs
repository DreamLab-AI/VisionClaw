//! The run log in a real git repository with a local bare remote.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use coanalysis::run::{
    execute, Error, Freeze, FreezeError, Git, Ledger, LedgerError, LogLine, Remote, State,
    LOG_PATH, RESULTS_PATH,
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
struct Repository {
    dir: tempfile::TempDir,
    freeze: Freeze,
}

impl Repository {
    fn new(snapshot: &str) -> Self {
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

    fn ledger(&self) -> Ledger<Git> {
        let remote = Git::open(&self.work(), "origin", "public").unwrap();
        Ledger::new(remote, self.freeze.clone())
    }

    /// The log as the bare remote holds it.
    fn log(&self) -> Vec<LogLine> {
        let bare = self.dir.path().join("public.git");
        let text = git(&bare, &["show", &format!("{BRANCH}:{LOG_PATH}")]);
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn states(&self) -> Vec<State> {
        self.log().iter().map(|line| line.state).collect()
    }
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
    let other = repository.clone_as("other");
    git(&other, &["pull", "-q", "origin", BRANCH]);
    fs::write(other.join("unrelated"), "x").unwrap();
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", "unrelated"]);
    git(&other, &["push", "-q", "origin", BRANCH]);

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

    let strange = Git::open(&work, "origin", "DreamLab-AI/VisionClaw").unwrap();
    let result = Ledger::new(strange, repository.freeze.clone()).prepare();
    assert!(refusal(result).contains("not the public repository"));

    let changed = Freeze {
        code: "other".into(),
        ..repository.freeze.clone()
    };
    let remote = Git::open(&work, "origin", "public").unwrap();
    let result = Ledger::new(remote, changed).prepare();
    assert!(matches!(
        result,
        Err(LedgerError::Freeze(FreezeError::Differs("code")))
    ));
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
            let other = self.1.clone_as("other");
            fs::write(other.join("unrelated"), "x").unwrap();
            git(&other, &["add", "-A"]);
            git(&other, &["commit", "-q", "-m", "unrelated"]);
            git(&other, &["push", "-q", "origin", BRANCH]);
            self.0.push(line, files, sent)
        }
        fn is_git(&self) -> bool {
            true
        }
    }
    let repository = Repository::new(SNAPSHOT);
    let remote = Git::open(&repository.work(), "origin", "public").unwrap();
    let mut ledger = Ledger::new(Moving(remote, &repository), repository.freeze.clone());
    ledger.prepare().unwrap();
    let sent = Cell::new(false);
    let result = ledger.scoring(&|| sent.set(true));
    assert!(refusal(result).contains("moved on the remote"));
    assert!(!sent.get(), "nothing may be scored");
}

/// The runner itself, through git, with a failure injected after `scoring`.
#[test]
fn a_run_that_fails_after_scoring_logs_its_crash() {
    /// Blocks the private folder once `scoring` is out.
    struct Trap<'p>(Git, &'p Path);
    impl Remote for Trap<'_> {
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
            self.0.push(line, files, sent)?;
            if line.contains("\"scoring\"") {
                fs::remove_file(self.1.join("stage")).unwrap();
                fs::create_dir(self.1.join("stage")).unwrap();
            }
            Ok(())
        }
        fn is_git(&self) -> bool {
            true
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let vault_dir = dir.path().join("vault");
    vault(&vault_dir);
    let subject = subject(&vault_dir);
    let repository = Repository::new(subject.digest());
    let place = private(&dir.path().join("private"));
    let partial = place.partial();
    let remote = Git::open(&repository.work(), "origin", "public").unwrap();
    let mut ledger = Ledger::new(Trap(remote, &partial), repository.freeze.clone());
    let result = execute(&subject, &place, &mut ledger);
    assert!(matches!(
        result,
        Err(Error::Crashed {
            stage: "scores",
            ..
        })
    ));
    let last = repository.log().pop().unwrap();
    assert_eq!(last.state, State::Crashed);
    assert_eq!(last.stage.as_deref(), Some("scores"));
    assert!(!partial.exists() && !place.finished().exists());

    // The one rerun goes through to the end.
    let mut ledger = repository.ledger();
    execute(&subject, &place, &mut ledger).unwrap();
    assert_eq!(repository.states().last(), Some(&State::Complete));
}
