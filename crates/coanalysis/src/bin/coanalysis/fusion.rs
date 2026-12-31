//! The steps of the fusion test `coanalysis-fusion-1` (`PROTOCOL-FUSION.md` section 7).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use coanalysis::fusion::flow::{frozen, Fusion, GivenUp, Step, Subject};
use coanalysis::fusion::freeze::{
    check_table, fresh_seed, is_registered, table_text, FusionFreeze,
};
use coanalysis::fusion::recovery::Scale;
use coanalysis::fusion::synthetic::{self, Effort, Row};
use coanalysis::fusion::{power, REGISTRATION};
use coanalysis::run::screen_log::{code_commit, Log, Registration};
use coanalysis::run::source::{self, Source};
use coanalysis::run::{crates_dir, synthetic as vaults, Freeze, REGISTERED_SNAPSHOT};
use coanalysis::screen::beacon::{due, Beacon};
use coanalysis::screen::freeze::Seed;
use coanalysis::screen::seen::Seen;

use super::{size, Failure, Options};

const USAGE: &str = "\
usage: coanalysis fusion <step>

Is a list fused from two simple methods better, as it is served, than the list of the
better of the two? Recovery of hidden recorded links; no person judges anything.
PROTOCOL-FUSION.md is a DRAFT: until its status line says that it is registered, the
steps on real data refuse before they read any.

  source
      After the registering push, once its round of the beacon is due: print the second
      that chooses the commit of the corpus.
  freeze --snapshot <dir> --old <dir> --seen <file> --private <dir>
      Write fusion-freeze.json, and the line `frozen` into the log. Needs the rules, with the digest of --seen, and this very
      code on the remote branch, fusion-synthetic-tests.md of this code, and the round of
      the beacon. --snapshot is a whole clone of the corpus repository, checked out at the
      commit that `source` chooses, with no other file in it; --old is the snapshot of the
      recovery test. GitHub's answer about the pushes is kept in --private. Commit and push
      what this writes.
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
      the last commit that changed the code, as registration asks.
  power [--hidden <n>] [--clean <share>] [--trials <n>]
      How often each label comes and the claim holds, by the size of the true gain.
";

fn root() -> PathBuf {
    let crates = crates_dir();
    crates.parent().unwrap_or(&crates).to_path_buf()
}

/// The rules of this checkout, if they are registered.
fn rules() -> Result<String, Failure> {
    let rules = std::fs::read_to_string(root().join(REGISTRATION.rules))?;
    is_registered(&rules)?;
    Ok(rules)
}

fn public_log() -> Result<Log, Failure> {
    Ok(Log::git_of(&REGISTRATION, &crates_dir())?)
}

fn throwaway(folder: &Path) -> Log {
    Log::rehearsal_of(&REGISTRATION, &folder.join("throwaway-repository"))
}

/// The seed that the registering push fixes.
fn seed(log: &mut Log) -> Result<Seed, Failure> {
    let registered = log.registered()?.ok_or("there is no public log")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let beacon = Beacon::fetch(Seed::round(&registered)?, now)?;
    let seed = Seed { registered, beacon };
    seed.check()?;
    Ok(seed)
}

fn chosen(options: Options) -> Result<ExitCode, Failure> {
    options.end()?;
    rules()?;
    let seed = seed(&mut public_log()?)?;
    let source = Source::at(due(seed.beacon.round), &source::ask()?)?;
    println!(
        "round {} was due at {}. The corpus was then at the push that GitHub recorded at {}. In a \
         whole clone of the corpus repository:\n\n  git checkout --detach {}",
        seed.beacon.round, source.due, source.pushed, source.commit
    );
    Ok(ExitCode::SUCCESS)
}

fn freeze(mut options: Options) -> Result<ExitCode, Failure> {
    let snapshot = PathBuf::from(options.need("--snapshot")?);
    let old = PathBuf::from(options.need("--old")?);
    let seen = options.need("--seen")?;
    let folder = PathBuf::from(options.need("--private")?);
    options.end()?;
    let rules = rules()?;
    let seen = Seen::load(Path::new(&seen))?;
    seen.is_named_in(&rules)?;
    // The log sees that the rules here are those of the remote.
    let mut log = public_log()?;
    let seed = seed(&mut log)?;
    let commits = seed.registered.commits;
    let answer = source::ask()?;
    let source = Source::at(due(seed.beacon.round), &answer)?;
    source.check(&snapshot)?;
    let subject = Subject::real(&snapshot, &old, &rules)?;
    let freeze = FusionFreeze::compute(subject.digest(), &seen, Some(seed), Some(source))?;
    let tests = std::fs::read_to_string(root().join(REGISTRATION.tests));
    let code = code_commit(&crates_dir())?;
    check_table(&tests.unwrap_or_default(), &freeze.code, &code)?;
    let kept = Fusion::open(&folder, Some(&snapshot))?.keep_answer(&answer)?;
    let path = root().join(REGISTRATION.freeze);
    std::fs::write(&path, freeze.to_json())?;
    log.on_remote(&frozen(&freeze))?;
    println!(
        "{}\nfreeze digest {}\nGitHub's answer is in {}\nregistering commits pushed to the branch \
         so far, drafts among them: {commits}\nCommit and push the freeze and the line `frozen` \
         of {}.",
        path.display(),
        freeze.digest(),
        kept.display(),
        REGISTRATION.log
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
    // Everything but the seed and the source is worked out again.
    Ok(Given {
        freeze: FusionFreeze::compute(subject.digest(), &seen, public.seed, public.source)?,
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
        "source" => chosen(options),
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
            let trials = options.take("--trials").map_or(Ok(1_000), |n| n.parse())?;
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
