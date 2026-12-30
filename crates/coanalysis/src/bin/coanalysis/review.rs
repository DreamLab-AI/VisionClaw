//! The steps of the blind review `coanalysis-blind-1`
//! (`PROTOCOL-BLIND-REVIEW.md` section 11).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use coanalysis::review::draw::Sizes;
use coanalysis::review::flow::{published_decisions, read_seen, GivenUp, Review, Step, Subject};
use coanalysis::review::freeze::{check_table, table_text, Decisions, ReviewFreeze};
use coanalysis::review::synthetic::{self, Effort, Row};
use coanalysis::run::review_log::{Log, State, BRANCH, LOG, RESULTS};
use coanalysis::run::{
    crates_dir, synthetic as vaults, Freeze, PUBLIC_REMOTE, REGISTERED_SNAPSHOT,
};

use super::{size, Failure, Options};

const USAGE: &str = "\
usage: coanalysis review <step>

  freeze --snapshot <dir> --seen <file> [--remote origin]
      Write results/coanalysis-blind-1/FREEZE.json. Needs the rules and
      DECISIONS.json (the owner's answers to every OWNER DECISION) on the remote,
      and synthetic-tests.md of this very code. Commit and push what it writes.
      --seen names a private file of the pairs that somebody was shown before: a
      JSON list of two page ids on each line.
  prepare --snapshot <dir> --seen <file> --private <dir> [--remote origin]
      Make and check the list. The first time it only writes the line `listing`
      into RUNS.jsonl: commit it, push it, and give the same command again.
  start --private <dir> [--remote origin]
      Write a file for each reviewer. The first time it only writes the line
      `reviewing`: commit it, push it, and give the same command again.
  collect --private <dir> --file <answers-R1.json> [--remote origin]
      Check and keep what a reviewer handed in. It may be handed in in parts.
  score --private <dir> [--remote origin]
      Make the report, once. Commit and push report.md, report.json and RUNS.jsonl.
  void --private <dir> --reason <reason> [--remote origin]
      Give the review up: reviewer-left, not-blind, data-lost or owner-ends-it.
      There is no second review of this question on this snapshot.

On made-up data, with a throwaway log inside the private folder and no git:

  vault --row <row> --out <empty dir> [--size full|small]
      Write the made-up vault of a row of synthetic-tests.
  prepare --rehearsal <vault> --private <dir> [--size full|small]
          [--decisions <file>] [--seen <file>]
  start|collect|score|void --made-up --private <dir> ...
  synthetic-tests [--rows <row>,<row>] [--size full|small] [--out <file>]
      The rows of section 12 as a Markdown table.
";

fn root() -> PathBuf {
    let crates = crates_dir();
    crates.parent().unwrap_or(&crates).to_path_buf()
}

fn git_log(options: &mut Options) -> Result<Log, Failure> {
    let remote = options.take("--remote").unwrap_or_else(|| "origin".into());
    Ok(Log::git(&crates_dir(), &remote, PUBLIC_REMOTE, BRANCH)?)
}

fn throwaway(folder: &Path) -> Log {
    Log::rehearsal(&folder.join("throwaway-repository"))
}

/// The log of a step after `prepare`.
fn log(options: &mut Options, folder: &Path) -> Result<Log, Failure> {
    if options.switch("--made-up") {
        Ok(throwaway(folder))
    } else {
        git_log(options)
    }
}

fn say(step: &Step, done: &str) -> ExitCode {
    match step {
        Step::Done => println!("{done}"),
        Step::PushFirst(state) => {
            let what = match state {
                State::Listing => "listing",
                State::Reviewing => "reviewing",
                _ => "void",
            };
            println!(
                "wrote the line `{what}` into {LOG}, and did nothing else.\n\
                 Commit it, push it to {BRANCH}, and give the same command again."
            );
            return ExitCode::from(4);
        }
        Step::ChecksFailed(why) => {
            println!(
                "the checks failed, no list was kept: {}\nCommit and push {LOG}.",
                why.join("; ")
            );
            return ExitCode::from(3);
        }
    }
    ExitCode::SUCCESS
}

fn seen(options: &mut Options) -> Result<Vec<[String; 2]>, Failure> {
    let file = options.need("--seen")?;
    Ok(read_seen(Path::new(&file))?)
}

fn freeze(mut options: Options) -> Result<ExitCode, Failure> {
    let snapshot = PathBuf::from(options.need("--snapshot")?);
    let seen = seen(&mut options)?;
    let mut log = git_log(&mut options)?;
    options.end()?;
    let decisions = published_decisions(&mut log)?;
    let commit = log.rules_commit()?;
    let subject = Subject::real(&snapshot)?;
    let freeze = ReviewFreeze::compute(subject.digest(), &commit, &seen, &decisions)?;
    let folder = root().join(RESULTS);
    let tests = std::fs::read_to_string(folder.join("synthetic-tests.md"));
    check_table(&tests.unwrap_or_default(), &freeze.code)?;
    let path = folder.join("FREEZE.json");
    std::fs::write(&path, freeze.to_json())?;
    println!("{}\nfreeze digest {}", path.display(), freeze.digest());
    Ok(ExitCode::SUCCESS)
}

fn prepare(mut options: Options) -> Result<ExitCode, Failure> {
    let folder = PathBuf::from(options.need("--private")?);
    let done = "the list is made and checked; next: start";
    if let Some(vault) = options.take("--rehearsal") {
        let sizes = match options.take("--size").as_deref() {
            None | Some("full") => Sizes::default(),
            Some("small") => Sizes::small(),
            Some(other) => return Err(format!("no size {other}").into()),
        };
        let decisions = match options.take("--decisions") {
            None => Decisions::made_up(),
            Some(file) => Decisions::parse(&std::fs::read_to_string(file)?)?,
        };
        let seen = match options.take("--seen") {
            None => Vec::new(),
            Some(file) => read_seen(Path::new(&file))?,
        };
        options.end()?;
        let vault = Path::new(&vault);
        let subject = Subject::rehearsal(vault, sizes)?;
        let review = Review::open(&folder, Some(vault))?;
        let mut log = throwaway(&folder);
        let commit = log.rules_commit()?;
        let freeze = ReviewFreeze::compute(subject.digest(), &commit, &seen, &decisions)?;
        return Ok(say(
            &review.prepare(&subject, &freeze, &seen, &mut log)?,
            done,
        ));
    }
    let snapshot = PathBuf::from(options.need("--snapshot")?);
    let seen = seen(&mut options)?;
    let mut log = git_log(&mut options)?;
    options.end()?;
    let decisions = published_decisions(&mut log)?;
    let commit = log.rules_commit()?;
    let subject = Subject::real(&snapshot)?;
    let review = Review::open(&folder, Some(&snapshot))?;
    let freeze = ReviewFreeze::compute(subject.digest(), &commit, &seen, &decisions)?;
    Ok(say(
        &review.prepare(&subject, &freeze, &seen, &mut log)?,
        done,
    ))
}

fn row(name: &str) -> Result<Row, Failure> {
    let found = Row::ALL.into_iter().find(|row| row.name() == name);
    let names = || Row::ALL.map(Row::name).join(", ");
    found.ok_or_else(|| format!("no row {name}; there are {}", names()).into())
}

fn synthetic_tests(mut options: Options) -> Result<ExitCode, Failure> {
    let rows = match options.take("--rows") {
        None => Row::ALL.to_vec(),
        Some(names) => names.split(',').map(row).collect::<Result<_, _>>()?,
    };
    let effort = match options.take("--size").as_deref() {
        None | Some("full") => Effort::registered(),
        Some("small") => Effort::small(),
        Some(other) => return Err(format!("no size {other}").into()),
    };
    let out = options.take("--out");
    options.end()?;
    let code = Freeze::compute(REGISTERED_SNAPSHOT)?.code;
    let mut outcomes = Vec::new();
    for row in rows {
        let outcome = synthetic::run(row, &effort)?;
        let passed = if outcome.passes { "passes" } else { "FAILS" };
        eprintln!("{} {passed}", row.name());
        outcomes.push(outcome);
    }
    let table = table_text(&code, &synthetic::table(&outcomes));
    match out {
        Some(path) => std::fs::write(path, &table)?,
        None => print!("{table}"),
    }
    Ok(if outcomes.iter().all(|o| o.passes) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    })
}

/// Do a step.
pub fn command(arguments: &[String]) -> Result<ExitCode, Failure> {
    let Some((step, rest)) = arguments.split_first() else {
        return Err(USAGE.into());
    };
    let mut options = Options::parse(rest)?;
    match step.as_str() {
        "freeze" => return freeze(options),
        "prepare" => return prepare(options),
        "synthetic-tests" => return synthetic_tests(options),
        "vault" => {
            let row = row(&options.need("--row")?)?;
            let out = options.need("--out")?;
            let size = size(&mut options)?;
            options.end()?;
            vaults::write(&row.spec(size), Path::new(&out))?;
            return Ok(ExitCode::SUCCESS);
        }
        "start" | "collect" | "score" | "void" => {}
        _ => return Err(USAGE.into()),
    }
    let folder = PathBuf::from(options.need("--private")?);
    let review = Review::open(&folder, None)?;
    let mut log = log(&mut options, &folder)?;
    match step.as_str() {
        "start" => {
            options.end()?;
            let packs = review.folder().join("packs");
            let done = format!("one file for each reviewer is in {}", packs.display());
            Ok(say(&review.start(&mut log)?, &done))
        }
        "collect" => {
            let file = options.need("--file")?;
            options.end()?;
            let (reviewer, answered, items) = review.collect(Path::new(&file), &mut log)?;
            println!("{reviewer}: {answered} of {items} pairs answered");
            Ok(ExitCode::SUCCESS)
        }
        "score" => {
            options.end()?;
            review.score(&mut log)?;
            println!("the report is in {}", log.root().join(RESULTS).display());
            Ok(ExitCode::SUCCESS)
        }
        _ => {
            let name = options.need("--reason")?;
            options.end()?;
            let reason = GivenUp::ALL.into_iter().find(|r| r.name() == name);
            let reason = reason.ok_or_else(|| format!("no reason {name}\n\n{USAGE}"))?;
            Ok(say(
                &review.give_up(reason, &mut log)?,
                "the review is given up",
            ))
        }
    }
}
