//! The kit of the blind review from a made-up vault to a report, and its rules on
//! order, on what may not change and on what must not show
//! (`PROTOCOL-BLIND-REVIEW.md` sections 6 to 12).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use coanalysis::corpus::Snapshot;
use coanalysis::review::draw::{Key, Sizes};
use coanalysis::review::flow::{GivenUp, Review, Step, Subject};
use coanalysis::review::freeze::{table_text, Decisions, ReviewFreeze, Which};
use coanalysis::review::measure::Label;
use coanalysis::review::pack::Pack;
use coanalysis::review::synthetic::{Row, Simulated};
use coanalysis::review::verdict::{Answer, Filled};
use coanalysis::review::{Arm, Error};
use coanalysis::run::review_log::{Line, Log, State, BRANCH, LOG, RESULTS, RULES};
use coanalysis::run::{crates_dir, synthetic as vaults, LedgerError};
use coanalysis::seeds::Seeds;
use coanalysis::synth::{self, Size, Truth};

/// A small made-up vault with its truth.
struct World {
    dir: tempfile::TempDir,
    truth: Truth,
}

impl World {
    fn new(row: Row) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut spec = row.spec(Size::Small);
        // As few random pairs of one topic as in a large vault.
        spec.topic_size = 20;
        vaults::write(&spec, &dir.path().join("vault")).unwrap();
        let twin = dir.path().join("twin");
        let truth = synth::write(&spec, &twin, &Seeds::default()).unwrap();
        Self { dir, truth }
    }

    fn vault(&self) -> PathBuf {
        self.dir.path().join("vault")
    }

    fn subject(&self) -> Subject {
        Subject::rehearsal(&self.vault(), Sizes::small()).unwrap()
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
}

fn freeze(subject: &Subject, reviewers: u8) -> ReviewFreeze {
    let decisions = Decisions {
        reviewers,
        ..Decisions::made_up()
    };
    ReviewFreeze::compute(subject.digest(), "rehearsal", &[], &decisions).unwrap()
}

fn pack(review: &Review, at: u8) -> Pack {
    Pack::from_html(&fs::read_to_string(review.pack_file(at)).unwrap()).unwrap()
}

fn key(review: &Review) -> Vec<Key> {
    let text = fs::read_to_string(review.folder().join("key/key.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn fill(world: &World, key: &[Key], pack: &Pack) -> Filled {
    let right = |number: usize| {
        let [p, q] = key[number - 1].pages;
        world.truth.is_right(p as usize, q as usize)
    };
    let careful = Simulated {
        accuracy: 0.95,
        leniency: 0.02,
        shared: 0.8,
        ..Simulated::CAREFUL
    };
    careful.fill(pack, right, 1)
}

fn save(path: &Path, filled: &Filled) -> PathBuf {
    fs::write(path, serde_json::to_string(filled).unwrap()).unwrap();
    path.to_path_buf()
}

fn refused<T: std::fmt::Debug>(result: Result<T, Error>, words: &str) {
    let error = result.unwrap_err().to_string();
    assert!(error.contains(words), "{error}");
}

#[test]
fn from_a_made_up_vault_to_a_report_once() {
    let world = World::new(Row::Better);
    let subject = world.subject();
    let freeze = freeze(&subject, 3);
    let review = Review::open(&world.at("private"), Some(&world.vault())).unwrap();
    let mut log = Log::rehearsal(&world.at("repository"));

    refused(review.start(&mut log), "no list was prepared");
    let made = review.prepare(&subject, &freeze, &[], &mut log).unwrap();
    assert_eq!(made, Step::Done);
    refused(
        review.prepare(&subject, &freeze, &[], &mut log),
        "holds a list already",
    );
    assert_eq!(review.start(&mut log).unwrap(), Step::Done);

    // What a reviewer gets.
    let key = key(&review);
    let packs: Vec<Pack> = (0..3).map(|at| pack(&review, at)).collect();
    let mut seen_by = vec![0; key.len()];
    for (at, pack) in (0..).zip(&packs) {
        for item in &pack.items {
            seen_by[item.number - 1] += 1;
            assert!(key[item.number - 1].reviewers.contains(&at));
        }
        let html = fs::read_to_string(review.pack_file(at)).unwrap();
        for word in ["\"arm", "chain", "known-true", "random", "score", "urn:"] {
            assert!(!html.contains(word), "{word}");
        }
        assert!(html.contains("Synthetic data: made-up test data"));
        assert!(html.contains("default-src 'none'"));
        for address in ["http:", "https:", "src=", "fetch(", "import("] {
            assert!(!html.contains(address), "nothing is fetched: {address}");
        }
    }
    assert!(seen_by.iter().all(|&n| n == 2), "two reviewers for each");
    let order = |pack: &Pack| pack.items.iter().map(|i| i.number).collect::<Vec<_>>();
    assert!(!order(&packs[0]).is_sorted(), "an order of their own");

    // What comes back.
    refused(review.score(&mut log), "handed in nothing");
    for (at, pack) in packs.iter().enumerate() {
        let whole = fill(&world, &key, pack);
        let file = |name: &str| world.at(&format!("{name}-{at}.json"));

        let mut part = whole.clone();
        part.verdicts.truncate(10);
        let collected = review
            .collect(&save(&file("part"), &part), &mut log)
            .unwrap();
        assert_eq!((collected.1, collected.2), (10, pack.items.len()));

        let mut changed = whole.clone();
        changed.items[0].a.text.push('.');
        let collect =
            |filled: &Filled, log: &mut Log| review.collect(&save(&file("other"), filled), log);
        refused(collect(&changed, &mut log), "not those of the pack");
        let mut changed = whole.clone();
        changed.verdicts[3].note = "I think otherwise now".into();
        refused(collect(&changed, &mut log), "missing or changed");
        let mut changed = whole.clone();
        changed.verdicts.remove(3);
        refused(collect(&changed, &mut log), "missing or changed");
        let mut changed = whole.clone();
        changed.verdicts.push(whole.verdicts[0].clone());
        refused(collect(&changed, &mut log), "two first verdicts");
        let mut changed = whole.clone();
        let last = changed.verdicts.last_mut().unwrap();
        (last.answer, last.source) = (Answer::KnownElsewhere, " ".into());
        refused(collect(&changed, &mut log), "names a source has none");

        let mut revised = whole.clone();
        let mut revision = whole.verdicts[0].clone();
        revision.answer = Answer::CannotTell;
        revised.revisions = vec![revision; 2];
        collect(&revised, &mut log).unwrap();
    }

    // The key may not change once a verdict exists.
    let path = review.folder().join("key/key.json");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replacen("random", "known-true", 1)).unwrap();
    refused(review.score(&mut log), "not the one that was given out");
    fs::write(&path, text).unwrap();

    let report = review.score(&mut log).unwrap();
    assert_eq!(report.problems, []);
    assert_eq!(report.label(Arm::Kw), Some(Label::HoldsUp));
    refused(review.score(&mut log), "complete");

    // The same snapshot, another folder and another number of reviewers.
    let other = Review::open(&world.at("another"), None).unwrap();
    let again = self::freeze(&subject, 2);
    for freeze in [&freeze, &again] {
        let result = other.prepare(&subject, freeze, &[], &mut log);
        assert!(matches!(result, Err(Error::Log(LedgerError::Forbidden(_)))));
    }

    // Nothing private is public.
    let snapshot = Snapshot::load(&world.vault()).unwrap();
    let mut public = String::new();
    for entry in fs::read_dir(world.at("repository").join(RESULTS)).unwrap() {
        public += &fs::read_to_string(entry.unwrap().path()).unwrap();
    }
    assert!(public.contains("Synthetic data: made-up test data"));
    for page in &snapshot.corpus.pages {
        assert!(!public.contains(&page.id) && !public.contains(&page.title));
    }
    let private = review.folder().join("result/private");
    let items = fs::read_to_string(private.join("items.jsonl")).unwrap();
    assert_eq!(items.lines().count(), key.len());
    let revisions = fs::read_to_string(private.join("revisions.jsonl")).unwrap();
    assert_eq!(revisions.lines().count(), 6);
}

/// The draw depends on the seed alone, leaves out what it must, and changes with
/// the list of pairs seen before.
#[test]
fn the_list_is_repeatable_and_leaves_out_pairs_seen_before() {
    let world = World::new(Row::Better);
    let subject = world.subject();
    let freeze = freeze(&subject, 2);
    let list = |threads, seen: &[[String; 2]]| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads);
        let made = pool
            .build()
            .unwrap()
            .install(|| subject.list(&freeze, seen));
        made.unwrap()
    };
    let one = list(3, &[]);
    let many = list(24, &[]);
    assert_eq!(one.drawn.shown, many.drawn.shown);
    assert_eq!(one.drawn.key, many.drawn.key);
    assert_eq!(one.checks, many.checks);
    let sizes = Sizes::small();
    for arm in Arm::ALL {
        let of = one.drawn.key.iter().filter(|k| k.arms.contains(&arm));
        let control = matches!(arm, Arm::Random | Arm::KnownTrue);
        let wanted = if control { sizes.controls } else { sizes.list };
        assert_eq!(of.count(), wanted, "{arm:?}");
    }
    let recorded = |key: &&Key| {
        let [p, q] = key.pages.map(|p| p as usize);
        let ends = (p.min(q), p.max(q));
        world.truth.links.iter().any(|l| (l.a, l.b) == ends)
    };
    for item in &one.drawn.key {
        assert_eq!(recorded(&item), item.arms == [Arm::KnownTrue]);
    }

    let seen: Vec<[String; 2]> = one.drawn.key[..40].iter().map(|k| k.ids.clone()).collect();
    let other = list(24, &seen);
    let pairs = |keys: &[Key]| -> BTreeSet<[String; 2]> {
        let sorted = |k: &Key| {
            let mut ids = k.ids.clone();
            ids.sort();
            ids
        };
        keys.iter().map(sorted).collect()
    };
    assert!(pairs(&other.drawn.key).is_disjoint(&pairs(&one.drawn.key[..40])));

    // The freeze names the pairs seen before, so they cannot change after it.
    let review = Review::open(&world.at("private"), None).unwrap();
    let mut log = Log::rehearsal(&world.at("repository"));
    refused(
        review.prepare(&subject, &freeze, &seen, &mut log),
        "list of pairs seen before",
    );
}

#[test]
fn a_review_that_is_given_up_has_no_result_and_no_second_try() {
    let world = World::new(Row::Better);
    let subject = world.subject();
    let freeze = freeze(&subject, 2);
    let review = Review::open(&world.at("private"), None).unwrap();
    let mut log = Log::rehearsal(&world.at("repository"));
    review.prepare(&subject, &freeze, &[], &mut log).unwrap();
    refused(
        review.give_up(GivenUp::NotBlind, &mut log),
        "no review is open",
    );
    review.start(&mut log).unwrap();
    review.give_up(GivenUp::NotBlind, &mut log).unwrap();
    refused(review.score(&mut log), "given up");
    refused(review.start(&mut log), "given up");
    let other = Review::open(&world.at("another"), None).unwrap();
    refused(other.prepare(&subject, &freeze, &[], &mut log), "given up");
}

fn git(dir: &Path, arguments: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "{arguments:?}: {output:?}");
}

fn push(work: &Path) {
    git(work, &["add", "-A"]);
    git(work, &["commit", "-q", "-m", "x"]);
    git(work, &["push", "-q", "origin", BRANCH]);
}

/// The steps against a git remote, on a made-up vault without its mark, so that the
/// program takes it for a real one.
#[test]
fn nothing_goes_on_before_its_line_is_on_the_remote() {
    let dir = tempfile::tempdir().unwrap();
    let bare = dir.path().join("public.git");
    fs::create_dir(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare", "-b", BRANCH]);
    git(dir.path(), &["clone", "-q", bare.to_str().unwrap(), "work"]);
    let work = dir.path().join("work");
    git(&work, &["checkout", "-q", "-B", BRANCH]);
    let write = |path: &str, text: &str| {
        let path = work.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let rules = crates_dir().parent().unwrap().join(RULES);
    write(RULES, &fs::read_to_string(rules).unwrap());
    push(&work);

    let vault = dir.path().join("vault");
    let spec = Row::Better.spec(Size::Full);
    synth::write(&spec, &vault, &Seeds::default()).unwrap();
    let subject = Subject::real(&vault).unwrap();
    let mut log = Log::git(&work, "origin", "public", BRANCH).unwrap();
    let decisions = Decisions {
        snapshot: Which::Fresh,
        ..Decisions::made_up()
    };
    let commit = log.rules_commit().unwrap();
    let freeze = ReviewFreeze::compute(subject.digest(), &commit, &[], &decisions).unwrap();
    let review = Review::open(&dir.path().join("private"), Some(&vault)).unwrap();
    let prepare = |log: &mut Log| review.prepare(&subject, &freeze, &[], log);

    refused(prepare(&mut log), "not on the remote branch");
    write(&format!("{RESULTS}/FREEZE.json"), &freeze.to_json());
    push(&work);
    refused(prepare(&mut log), "synthetic-tests");
    let row = |r: &Row| format!("| {} | {} | x | yes |\n", r.name(), r.pages());
    let table: String = Row::ALL.iter().map(row).collect();
    let tests = format!("{RESULTS}/synthetic-tests.md");
    write(
        &tests,
        &table_text(&freeze.code, &table.replacen("yes", "no", 1)),
    );
    push(&work);
    refused(prepare(&mut log), "missing, too small or failed");
    write(&tests, &table_text(&freeze.code, &table));
    push(&work);

    let listing = Step::PushFirst(State::Listing);
    assert_eq!(prepare(&mut log).unwrap(), listing);
    assert_eq!(prepare(&mut log).unwrap(), listing, "not pushed yet");
    assert!(
        !review.folder().exists(),
        "no list before the line is public"
    );
    let lines = || fs::read_to_string(work.join(LOG)).unwrap();
    assert_eq!(lines().lines().count(), 1, "written once");
    push(&work);
    assert_eq!(prepare(&mut log).unwrap(), Step::Done);

    let reviewing = Step::PushFirst(State::Reviewing);
    assert_eq!(review.start(&mut log).unwrap(), reviewing);
    assert!(!review.pack_file(0).exists(), "nobody sees an item yet");
    push(&work);
    assert_eq!(review.start(&mut log).unwrap(), Step::Done);
    assert_eq!(pack(&review, 0).label, None);
    let last: Line = serde_json::from_str(lines().lines().last().unwrap()).unwrap();
    assert!(last.state == State::Reviewing && last.list.is_some());

    // The public log takes no made-up data, and the throwaway one no other.
    let marked = dir.path().join("marked");
    vaults::write(&Row::Better.spec(Size::Small), &marked).unwrap();
    assert!(Subject::real(&marked).is_err());
    assert!(Subject::rehearsal(&vault, Sizes::small()).is_err());
    let made_up = Subject::rehearsal(&marked, Sizes::small()).unwrap();
    let other = Review::open(&dir.path().join("other"), None).unwrap();
    let of = ReviewFreeze::compute(made_up.digest(), "rehearsal", &[], &decisions).unwrap();
    refused(
        other.prepare(&made_up, &of, &[], &mut log),
        "do not go together",
    );
    let mut throwaway = Log::rehearsal(&dir.path().join("throwaway"));
    refused(
        other.prepare(&subject, &freeze, &[], &mut throwaway),
        "do not go together",
    );
}

/// No step takes a seed, and a real review needs what the owner decides.
#[test]
fn the_command_has_no_way_to_set_a_seed() {
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("private");
    let run = |arguments: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_coanalysis"))
            .arg("review")
            .args(arguments)
            .output()
            .unwrap();
        let said = String::from_utf8(output.stderr).unwrap();
        (output.status.success(), said)
    };
    let (ok, usage) = run(&[]);
    assert!(!ok && usage.contains("prepare") && !usage.contains("seed"));
    let place = private.to_str().unwrap();
    let vault = dir.path().to_str().unwrap();
    let (ok, said) = run(&[
        "prepare",
        "--rehearsal",
        vault,
        "--private",
        place,
        "--seed",
        "1",
    ]);
    assert!(!ok && said.contains("--seed is unknown"), "{said}");
}
