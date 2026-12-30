//! The steps of the directional screen `coanalysis-model-screen-1`
//! (`PROTOCOL-MODEL-SCREEN.md` section 10).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use coanalysis::run::screen_log::{Log, State, BRANCH, FREEZE, LOG, RESULTS, RULES, TESTS};
use coanalysis::run::{crates_dir, synthetic as vaults, Freeze, REGISTERED_SNAPSHOT};
use coanalysis::screen::beacon::Beacon;
use coanalysis::screen::draw::Sizes;
use coanalysis::screen::flow::{GivenUp, Screen, Step, Subject};
use coanalysis::screen::freeze::{check_table, table_text, ScreenFreeze, Seed};
use coanalysis::screen::runner::Context;
use coanalysis::screen::seen::{Seen, MARKED};
use coanalysis::screen::synthetic::{self, Effort, Row};

use super::{size, Failure, Options};

const USAGE: &str = "\
usage: coanalysis screen <step>

Directional screen by language models. No person judges anything in it.

  seen --recovery <private dir of the recovery run> --out <file>
      Before the rules are pushed: write the private list of the pairs that the
      recovery test scored or tried, and a random salt beside it in <file>.salt. The
      private files must be those that its public report names. Prints the salted digest,
      which goes into the line `Seen-pairs digest:` of the rules. The number of
      pairs is not to be published. Keep both files.
  freeze --snapshot <dir> --seen <file> --context <file>
      Write model-screen-freeze.json. Needs the rules, with the digest of --seen, and
      this very code on the remote branch, model-screen-synthetic-tests.md of this
      code, and the round of the beacon that is due 6 hours after GitHub took the push
      of the last commit to change rules or code. That commit must be the last of its
      push, and the branch must never have been rewritten. --context is what
      `model-caller probe` wrote. Commit and push what this writes.
  prepare --snapshot <dir> --seen <file> --private <dir>
      Make and check the list. The first time it only writes the line `listing`:
      commit it, push it, and give the same command again.
  start --private <dir> --calls <dir>
      Write one request for each call into another folder, once. The first time it only
      writes the line `asking`, which binds that folder: commit it, push it, and give
      the same command again. Then: model-caller run --calls <dir>
  collect --private <dir> --calls <dir>
      Check and keep the answers. Some now and more later is fine.
  score --private <dir> --calls <dir>
      Once every call has ended: check every answer again, push the line `scoring`,
      make the report, and push it with the line `complete`. It pushes by itself, and
      the checkout must be at the tip of the remote branch. If a push fails, give the
      same command again.
  void --private <dir> --reason <reason>
      Give the screen up: calls-unfinished, context-not-clean, data-lost or
      owner-ends-it. It pushes the line by itself, with the report if one was made.
      There is no second screen of this question.

On made-up data, with a throwaway log inside the private folder and no git:

  vault --row <row> --out <empty dir> [--size full|small]
      Write the made-up vault of a row of synthetic-tests.
  prepare --rehearsal <vault> --private <dir> [--size full|small|trial]
          [--seen <file>] [--context <file>]
  seen --made-up --recovery <private dir of a rehearsal> --out <file>
  start|collect|score|void --made-up --private <dir> ...
  synthetic-tests [--rows <row>,<row>] [--size full|small] [--out <file>]
      The rows of section 11 as a Markdown table.
";

fn root() -> PathBuf {
    let crates = crates_dir();
    crates.parent().unwrap_or(&crates).to_path_buf()
}

fn throwaway(folder: &Path) -> Log {
    Log::rehearsal(&folder.join("throwaway-repository"))
}

/// The log of a step after `prepare`.
fn log(options: &mut Options, folder: &Path) -> Result<Log, Failure> {
    if options.switch("--made-up") {
        Ok(throwaway(folder))
    } else {
        Ok(Log::git(&crates_dir())?)
    }
}

fn push_first(state: State) -> ExitCode {
    println!(
        "wrote the line `{}` into {LOG}, and did nothing else.\n\
         Commit it, push it to {BRANCH}, and give the same command again.",
        state.name()
    );
    ExitCode::from(4)
}

fn say(step: &Step, done: &str) -> ExitCode {
    match step {
        Step::Done => println!("{done}"),
        Step::PushFirst(state) => return push_first(*state),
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

fn context(file: &str) -> Result<Context, Failure> {
    let context: Context = serde_json::from_str(&std::fs::read_to_string(file)?)?;
    if !context.is_of_this_program() {
        return Err("the context is not one that this program's model-caller wrote".into());
    }
    Ok(context)
}

fn seen(mut options: Options) -> Result<ExitCode, Failure> {
    let recovery = PathBuf::from(options.need("--recovery")?);
    let out = PathBuf::from(options.need("--out")?);
    // A made-up run has its report beside its private files.
    let report = if options.switch("--made-up") {
        recovery.join("coanalysis-1/public/report.json")
    } else {
        crates_dir().join("coanalysis/results/coanalysis-1/report.json")
    };
    options.end()?;
    let report =
        std::fs::read_to_string(&report).map_err(|e| format!("{}: {e}", report.display()))?;
    let seen = Seen::of_the_recovery(&recovery, &report)?;
    seen.save(&out)?;
    println!(
        "wrote the list and its salt; keep both private. The line for {RULES}:\n\n{MARKED}`{}`",
        seen.digest()
    );
    Ok(ExitCode::SUCCESS)
}

fn freeze(mut options: Options) -> Result<ExitCode, Failure> {
    let snapshot = PathBuf::from(options.need("--snapshot")?);
    let seen = Seen::load(Path::new(&options.need("--seen")?))?;
    let context = context(&options.need("--context")?)?;
    options.end()?;
    let mut log = Log::git(&crates_dir())?;
    let registered = log.registered()?.ok_or("there is no public log")?;
    // `registered` saw that the rules here are those of the remote.
    seen.is_named_in(&std::fs::read_to_string(root().join(RULES))?)?;
    let subject = Subject::real(&snapshot)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let beacon = Beacon::fetch(Seed::round(&registered)?, now)?;
    let commits = registered.commits;
    let seed = Seed { registered, beacon };
    seed.check()?;
    let freeze = ScreenFreeze::compute(subject.digest(), &seen, &context, Some(seed))?;
    let tests = std::fs::read_to_string(root().join(TESTS));
    check_table(&tests.unwrap_or_default(), &freeze.code)?;
    let path = root().join(FREEZE);
    std::fs::write(&path, freeze.to_json())?;
    println!(
        "{}\nfreeze digest {}\nregistering commits pushed to the branch so far: {commits}",
        path.display(),
        freeze.digest()
    );
    Ok(ExitCode::SUCCESS)
}

fn prepare(mut options: Options) -> Result<ExitCode, Failure> {
    let folder = PathBuf::from(options.need("--private")?);
    let done = "the list is made and checked; next: start";
    if let Some(vault) = options.take("--rehearsal") {
        let sizes = match options.take("--size").as_deref() {
            None | Some("full") => Sizes::default(),
            Some("small") => Sizes::small(),
            Some("trial") => Sizes::trial(),
            Some(other) => return Err(format!("no size {other}").into()),
        };
        let context = match options.take("--context") {
            None => Context::none(),
            Some(file) => context(&file)?,
        };
        let seen = match options.take("--seen") {
            None => Seen::none(),
            Some(file) => Seen::load(Path::new(&file))?,
        };
        options.end()?;
        let vault = Path::new(&vault);
        let subject = Subject::rehearsal(vault, sizes)?;
        let screen = Screen::open(&folder, Some(vault))?;
        let freeze = ScreenFreeze::compute(subject.digest(), &seen, &context, None)?;
        let step = screen.prepare(&subject, &freeze, &seen, &mut throwaway(&folder))?;
        return Ok(say(&step, done));
    }
    let snapshot = PathBuf::from(options.need("--snapshot")?);
    let seen = Seen::load(Path::new(&options.need("--seen")?))?;
    options.end()?;
    let mut log = Log::git(&crates_dir())?;
    let text = log.published(FREEZE)?.ok_or("the freeze is not public")?;
    let public: ScreenFreeze = serde_json::from_str(&text)?;
    let subject = Subject::real(&snapshot)?;
    let screen = Screen::open(&folder, Some(&snapshot))?;
    // Everything but the seed and the context is worked out again.
    let freeze = ScreenFreeze::compute(subject.digest(), &seen, &public.context, public.seed)?;
    Ok(say(
        &screen.prepare(&subject, &freeze, &seen, &mut log)?,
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
        Some(path) => {
            if let Some(dir) = Path::new(&path).parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, &table)?;
        }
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
        "seen" => return seen(options),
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
    let screen = Screen::open(&folder, None)?;
    let mut log = log(&mut options, &folder)?;
    match step.as_str() {
        "start" => {
            let calls = options.need("--calls")?;
            options.end()?;
            let (step, count) = screen.start(Path::new(&calls), &mut log)?;
            let done =
                format!("{count} requests are written; next: model-caller run --calls {calls}");
            Ok(say(&step, &done))
        }
        "collect" => {
            let calls = options.need("--calls")?;
            options.end()?;
            let (kept, all) = screen.collect(Path::new(&calls), &mut log)?;
            println!("{kept} of {all} calls have ended and are kept");
            Ok(ExitCode::SUCCESS)
        }
        "score" => {
            let calls = options.need("--calls")?;
            options.end()?;
            screen.score(Path::new(&calls), &mut log)?;
            println!("the report is in {}", log.root().join(RESULTS).display());
            Ok(ExitCode::SUCCESS)
        }
        _ => {
            let name = options.need("--reason")?;
            options.end()?;
            let reason = GivenUp::ALL.into_iter().find(|r| r.name() == name);
            let reason = reason.ok_or_else(|| format!("no reason {name}\n\n{USAGE}"))?;
            screen.give_up(reason, &mut log)?;
            println!("the screen is given up");
            Ok(ExitCode::SUCCESS)
        }
    }
}
