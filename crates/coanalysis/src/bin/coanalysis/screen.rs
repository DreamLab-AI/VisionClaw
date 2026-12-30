//! The steps of the directional screen `coanalysis-model-screen-1`
//! (`PROTOCOL-MODEL-SCREEN.md` section 10).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use coanalysis::run::screen_log::{Log, State, BRANCH, FREEZE, LOG, RESULTS, TESTS};
use coanalysis::run::{crates_dir, synthetic as vaults, Freeze, REGISTERED_SNAPSHOT};
use coanalysis::screen::beacon::Beacon;
use coanalysis::screen::draw::Sizes;
use coanalysis::screen::flow::{read_seen, GivenUp, Screen, Step, Subject};
use coanalysis::screen::freeze::{check_table, table_text, ScreenFreeze, Seed};
use coanalysis::screen::runner::Context;
use coanalysis::screen::synthetic::{self, Effort, Row};

use super::{size, Failure, Options};

const USAGE: &str = "\
usage: coanalysis screen <step>

Directional screen by language models. No person judges anything in it.

  freeze --snapshot <dir> --seen <file> --context <file>
      Write model-screen-freeze.json. Needs the rules and this very code on the
      remote branch, model-screen-synthetic-tests.md of this code, and the round of
      the beacon that the last commit to change rules or code fixes: 6 hours after
      it. --seen names a private file of the pairs that somebody was shown before: a
      JSON list of two page ids on each line. --context is what `model-caller probe`
      wrote. Commit and push what this writes.
  prepare --snapshot <dir> --seen <file> --private <dir>
      Make and check the list. The first time it only writes the line `listing`:
      commit it, push it, and give the same command again.
  start --private <dir> --calls <dir>
      Write one request for each call into another folder. The first time it only
      writes the line `asking`: commit it, push it, and give the same command again.
      Then: model-caller run --calls <dir>
  collect --private <dir> --calls <dir>
      Check and keep the answers. Some now and more later is fine.
  score --private <dir>
      Make the report, once every call has ended. The first time it only writes the
      line `scoring`: commit it, push it, and give the same command again. Commit and
      push the report and the log.
  void --private <dir> --reason <reason>
      Give the screen up: calls-unfinished, context-not-clean, data-lost or
      owner-ends-it. There is no second screen of this question.

On made-up data, with a throwaway log inside the private folder and no git:

  vault --row <row> --out <empty dir> [--size full|small]
      Write the made-up vault of a row of synthetic-tests.
  prepare --rehearsal <vault> --private <dir> [--size full|small|trial]
          [--seen <file>] [--context <file>]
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

fn freeze(mut options: Options) -> Result<ExitCode, Failure> {
    let snapshot = PathBuf::from(options.need("--snapshot")?);
    let seen = read_seen(Path::new(&options.need("--seen")?))?;
    let context = context(&options.need("--context")?)?;
    options.end()?;
    let mut log = Log::git(&crates_dir())?;
    let registered = log.registered()?.ok_or("there is no public log")?;
    let subject = Subject::real(&snapshot)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let beacon = Beacon::fetch(Seed::round(&registered), now)?;
    let seed = Seed { registered, beacon };
    seed.check()?;
    let freeze = ScreenFreeze::compute(subject.digest(), &seen, &context, Some(seed))?;
    let tests = std::fs::read_to_string(root().join(TESTS));
    check_table(&tests.unwrap_or_default(), &freeze.code)?;
    let path = root().join(FREEZE);
    std::fs::write(&path, freeze.to_json())?;
    println!(
        "{}\nfreeze digest {}\n{} pairs seen before are left out",
        path.display(),
        freeze.digest(),
        freeze.seen_pairs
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
            None => Vec::new(),
            Some(file) => read_seen(Path::new(&file))?,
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
    let seen = read_seen(Path::new(&options.need("--seen")?))?;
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
            options.end()?;
            let (step, _) = screen.score(&mut log)?;
            let folder = log.root().join(RESULTS);
            Ok(say(
                &step,
                &format!("the report is in {}", folder.display()),
            ))
        }
        _ => {
            let name = options.need("--reason")?;
            options.end()?;
            let reason = GivenUp::ALL.into_iter().find(|r| r.name() == name);
            let reason = reason.ok_or_else(|| format!("no reason {name}\n\n{USAGE}"))?;
            Ok(say(
                &screen.give_up(reason, &mut log)?,
                "the screen is given up",
            ))
        }
    }
}
