//! The steps of the fusion test `coanalysis-fusion-1` (`PROTOCOL-FUSION.md` section 7).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use coanalysis::fusion::flow::{Fusion, GivenUp, Step, Subject};
use coanalysis::fusion::freeze::{are_fixed, check_table, fresh_seed, table_text, FusionFreeze};
use coanalysis::fusion::recovery::Scale;
use coanalysis::fusion::synthetic::{self, Effort, Row};
use coanalysis::fusion::{power, REGISTRATION};
use coanalysis::run::screen_log::{code_commit, Log, Registration};
use coanalysis::run::source::Source;
use coanalysis::run::{crates_dir, synthetic as vaults, Freeze, REGISTERED_SNAPSHOT};
use coanalysis::screen::seen::Seen;

use super::{size, Failure, Options};

const USAGE: &str = "\
usage: coanalysis fusion <step>

Is a list fused from two simple methods better, as it is served, than the list of the
better of the two? Recovery of hidden recorded links; no person judges anything.
A development test: its rules are written before the run. Until the status line of
PROTOCOL-FUSION.md says that they are fixed, the steps on real data refuse.

  freeze --snapshot <dir> --old <dir> --seen <file>
      Write fusion-freeze.json. Needs the rules, with the digest of --seen, and this very
      code on the remote branch, and fusion-synthetic-tests.md of this code. --snapshot is
      a fresh clone of the corpus repository, at the head of main, with no other file in
      it; --old is the snapshot of the recovery test. Commit and push what this writes.
  prepare --snapshot <dir> --old <dir> --seen <file> --private <dir>
      Needs the line `listing` on the remote; if it is not there, writes it for you to
      push. Then draws the links to hide and checks them. Nothing is scored. If there are
      too few links, the test ends, and the program pushes the line `void`.
  score --snapshot <dir> --old <dir> --seen <file> --private <dir>
      Push the line `scoring`, score, make the report, and push it with the line
      `complete`. It pushes by itself, and the checkout must be at the tip of the remote
      branch. If it stops on the way, give the same command again.
  void --private <dir> --reason <reason>
      Give the test up: program-fails, data-lost or owner-ends-it. It pushes the line by
      itself. There is no second test of this question.

On made-up data, with a throwaway log inside the private folder and no git:

  vault --row <row> --out <empty dir> [--size full|small]
      Write the made-up vault of a row of synthetic-tests.
  prepare|score --rehearsal <vault> --private <dir> [--size full|small] [--seen <file>]
                [--old <vault>]
  void --made-up --private <dir> --reason <reason>
  synthetic-tests [--rows <row>,<row>] [--size full|small] [--fresh] [--out <file>]
      The rows of section 6 as a Markdown table. With --fresh the vaults have the seed of
      the last commit that changed the code, as the freeze asks.
  power [--hidden <n>] [--clean <share>] [--trials <n>]
      How often each label comes and the claim holds, by the size of the true gain.
";

fn root() -> PathBuf {
    let crates = crates_dir();
    crates.parent().unwrap_or(&crates).to_path_buf()
}

/// The rules of this checkout, if they are fixed.
fn rules() -> Result<String, Failure> {
    let rules = std::fs::read_to_string(root().join(REGISTRATION.rules))?;
    are_fixed(&rules)?;
    Ok(rules)
}

fn public_log() -> Result<Log, Failure> {
    Ok(Log::git_of(&REGISTRATION, &crates_dir())?)
}

fn throwaway(folder: &Path) -> Log {
    Log::rehearsal_of(&REGISTRATION, &folder.join("throwaway-repository"))
}

fn freeze(mut options: Options) -> Result<ExitCode, Failure> {
    let snapshot = PathBuf::from(options.need("--snapshot")?);
    let old = PathBuf::from(options.need("--old")?);
    let seen = options.need("--seen")?;
    options.end()?;
    let rules = rules()?;
    let seen = Seen::load(Path::new(&seen))?;
    seen.is_named_in(&rules)?;
    // The log sees that the rules here are those of the remote.
    let mut log = public_log()?;
    let commit = log.rules_commit()?;
    let source = Source::of(&snapshot)?;
    let subject = Subject::real(&snapshot, &old, &rules)?;
    let freeze = FusionFreeze::compute(subject.digest(), &seen, commit, Some(source))?;
    let tests = std::fs::read_to_string(root().join(REGISTRATION.tests));
    let code = code_commit(&crates_dir())?;
    check_table(&tests.unwrap_or_default(), &freeze.code, &code)?;
    let path = root().join(REGISTRATION.freeze);
    std::fs::write(&path, freeze.to_json())?;
    println!(
        "{}\nfreeze digest {}\nCommit and push it.",
        path.display(),
        freeze.digest()
    );
    Ok(ExitCode::SUCCESS)
}

/// The snapshot, the pairs seen before, the freeze and the log of `prepare` and `score`.
struct Given {
    subject: Subject,
    seen: Seen,
    freeze: FusionFreeze,
    fusion: Fusion,
    log: Log,
}

fn given(mut options: Options) -> Result<Given, Failure> {
    let folder = PathBuf::from(options.need("--private")?);
    if let Some(vault) = options.take("--rehearsal") {
        let scale = match size(&mut options)? {
            coanalysis::synth::Size::Full => Scale::Registered,
            coanalysis::synth::Size::Small => Scale::Small,
        };
        let seen = match options.take("--seen") {
            None => Seen::none(),
            Some(file) => Seen::load(Path::new(&file))?,
        };
        let old = options.take("--old").map(PathBuf::from);
        options.end()?;
        let vault = Path::new(&vault);
        let subject = Subject::rehearsal(vault, old.as_deref(), scale)?;
        return Ok(Given {
            freeze: FusionFreeze::compute(subject.digest(), &seen, None, None)?,
            fusion: Fusion::open(&folder, Some(vault))?,
            log: throwaway(&folder),
            subject,
            seen,
        });
    }
    let snapshot = PathBuf::from(options.need("--snapshot")?);
    let old = PathBuf::from(options.need("--old")?);
    let seen = options.need("--seen")?;
    options.end()?;
    let rules = rules()?;
    let seen = Seen::load(Path::new(&seen))?;
    let mut log = public_log()?;
    let public = log.published(REGISTRATION.freeze)?;
    let public: FusionFreeze = serde_json::from_str(&public.ok_or("the freeze is not public")?)?;
    let subject = Subject::real(&snapshot, &old, &rules)?;
    // Everything but the commit of the rules and the source is worked out again.
    Ok(Given {
        freeze: FusionFreeze::compute(subject.digest(), &seen, public.rules_commit, public.source)?,
        fusion: Fusion::open(&folder, Some(&snapshot))?,
        log,
        subject,
        seen,
    })
}

fn prepare(options: Options) -> Result<ExitCode, Failure> {
    let mut of = given(options)?;
    let step = of
        .fusion
        .prepare(&of.subject, &of.freeze, &of.seen, &mut of.log)?;
    let Registration { log, branch, .. } = REGISTRATION;
    Ok(match step {
        Step::Done => {
            println!("the links to hide are drawn and checked; next: score");
            ExitCode::SUCCESS
        }
        Step::PushFirst => {
            println!(
                "wrote the line `listing` into {log}, and did nothing else.\n\
                 Commit it, push it to {branch}, and give the same command again."
            );
            ExitCode::from(4)
        }
        Step::TooFewLinks => {
            println!("there are too few links to hide: the test is over, and the log says so");
            ExitCode::from(5)
        }
        Step::ChecksFailed(why) => {
            println!("the checks failed, nothing was kept: {why}\nCommit and push {log}.");
            ExitCode::from(3)
        }
    })
}

fn score(options: Options) -> Result<ExitCode, Failure> {
    let mut of = given(options)?;
    of.fusion.score(&of.subject, &of.seen, &mut of.log)?;
    let results = of.log.root().join(REGISTRATION.results);
    println!("the report is in {}", results.display());
    Ok(ExitCode::SUCCESS)
}

fn void(mut options: Options) -> Result<ExitCode, Failure> {
    let folder = PathBuf::from(options.need("--private")?);
    let name = options.need("--reason")?;
    let made_up = options.switch("--made-up");
    options.end()?;
    let reason = GivenUp::ALL.into_iter().find(|r| r.name() == name);
    let reason = reason.ok_or_else(|| format!("no reason {name}\n\n{USAGE}"))?;
    let mut log = if made_up {
        throwaway(&folder)
    } else {
        rules()?;
        public_log()?
    };
    Fusion::open(&folder, None)?.give_up(reason, &mut log)?;
    println!("the test is given up");
    Ok(ExitCode::SUCCESS)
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
    let commit = if options.switch("--fresh") {
        Some(code_commit(&crates_dir())?)
    } else {
        None
    };
    options.end()?;
    let code = Freeze::compute(REGISTERED_SNAPSHOT)?.code;
    let mut outcomes = Vec::new();
    for row in rows {
        let outcome = synthetic::run(row, &effort, commit.as_deref().map(fresh_seed))?;
        let passed = if outcome.passes { "passes" } else { "FAILS" };
        eprintln!("{} {passed}", row.name());
        outcomes.push(outcome);
    }
    let table = table_text(&code, commit.as_deref(), &synthetic::table(&outcomes));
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
        "freeze" => freeze(options),
        "prepare" => prepare(options),
        "score" => score(options),
        "void" => void(options),
        "synthetic-tests" => synthetic_tests(options),
        "vault" => {
            let row = row(&options.need("--row")?)?;
            let out = options.need("--out")?;
            let size = size(&mut options)?;
            options.end()?;
            let spec = row.spec(size).ok_or("this row has no vault")?;
            vaults::write(&spec, Path::new(&out))?;
            Ok(ExitCode::SUCCESS)
        }
        "power" => {
            let hidden = options.take("--hidden").map_or(Ok(19_500), |n| n.parse())?;
            let clean = options.take("--clean").map_or(Ok(0.4), |x| x.parse())?;
            let trials = options.take("--trials").map_or(Ok(2_000), |n| n.parse())?;
            options.end()?;
            if !(0.0..=1.0).contains(&clean) {
                return Err("--clean is a share from 0 to 1".into());
            }
            print!(
                "{}",
                power::table(&Scale::Registered.sizes(), hidden, clean, trials)
            );
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(USAGE.into()),
    }
}
