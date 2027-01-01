//! The registered hidden-link run `coanalysis-1` (`PROTOCOL.md` section 12).

mod fusion;
mod screen;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use coanalysis::bundle::{self, Request};
use coanalysis::methods;
use coanalysis::run::synthetic::{self, Effort, Row};
use coanalysis::run::{
    check_synthetic_tests, crates_dir, execute, log_crash, publish, synthetic_tests_text, Design,
    Ending, Folder, Freeze, Git, Ledger, Private, Subject, PUBLIC_BRANCH, PUBLIC_REMOTE,
    REGISTERED_SNAPSHOT, RESULTS_PATH, SYNTHETIC_TESTS_PATH,
};
use coanalysis::synth::Size;

const USAGE: &str = "\
usage: coanalysis <command>

  freeze --snapshot <dir>
      Write results/coanalysis-1/FREEZE.json for this program and the registered
      snapshot. Commit and push it, and what it covers, before the run. Refused
      unless results/coanalysis-1/synthetic-tests.md is of this very code.
  run --snapshot <dir> --private <dir> [--remote origin]
      The registered run. It happens once: see below.
  run --rehearsal <synthetic vault> --private <dir> [--design registered|small]
      The same stages on a synthetic vault, with a throwaway log and no git.
  crashed --private <dir> --status <exit status> [--remote origin]
      Log a run that ended after `scoring` without logging its own crash.
  publish --private <dir> [--remote origin]
      Publish a finished run whose results could not be pushed.
  synthetic-vault --row <row> --out <empty dir> [--size full|small] [--plants <n>]
      Write the vault of a row of section 14, marked for a rehearsal. --plants adds
      <n> conflicts, missing steps and unexpected links for `bundle` to find.
  synthetic-tests [--rows <row>,<row>] [--vaults 20] [--size full|small] [--out <file>]
      The rows of section 14 that need whole vaults, as a Markdown table.
  bundle --snapshot <dir> --kind <kind>[,<kind>] [--method NL|SN|NM|KW|TS]
         --k <K> --seed <n> --out <file> [--ranks <file>]
         (--synthetic | --i-know-this-is-the-real-corpus)
      Write the candidate bundle of one run, for the server to load, with at most
      K candidates of each kind: conflicting-evidence, missing-step, missing-link,
      unexpected-link, open-chain.
      --method selects missing links and open chains; the other kinds have a rule
      each. A real corpus is refused until the registered run is logged as complete.
      The run is written under one method name, made of --method and the rules of
      the kinds, and the command prints it. Loading it replaces only what a run of
      the same name found before: with other kinds or another method the name is
      another, and the candidates under the earlier name stay until that name is
      loaded again or they are erased. The server does not say so when it loads.
  screen <step>
      The directional screen of missing links by language models
      (PROTOCOL-MODEL-SCREEN.md). `coanalysis screen` alone lists the steps.
  fusion <step>
      The test of a fused list against its parts (PROTOCOL-FUSION.md, a draft).
      `coanalysis fusion` alone lists the steps.

The registered run, detached, from a clone that serves nothing else:

  git clone --branch coanalysis/census-and-tests \\
      https://github.com/DreamLab-AI/VisionClaw.git <clone>
  cd <clone>/crates/coanalysis
  CARGO_TARGET_DIR=<target> cargo build --release --locked
  mkdir -p <private>
  setsid nohup <target>/release/coanalysis run --snapshot <dir> --private <private> \\
      > <private>/stages.log 2>&1 < /dev/null &

  The clone must be on the branch above, where the run log is, and nobody may work
  in it until the run has ended: the runner refuses to log if it finds a commit,
  a staged file or a file among the results that is not its own. Build in the
  clone, since the program checks the sources it was built from. git needs a name
  and the right to push. <private> lies outside every git work tree.
  stages.log gets the name of each stage as it begins, then how the run ended; no
  score. If the process vanished, close it with `crashed` before a rerun.
";

/// Said of every bundle: the server's answer to a load has no body that could say it (ADR-2280,
/// point 6).
const OTHER_NAMES_STAY: &str = "warning: candidates stored under another method name stay until \
that name is loaded again or they are erased";

type Failure = Box<dyn std::error::Error>;

/// Options that take no value.
const SWITCHES: [&str; 4] = [
    "--fresh",
    "--synthetic",
    "--i-know-this-is-the-real-corpus",
    "--made-up",
];

/// `--name value` pairs and switches, each used once.
struct Options(Vec<(String, String)>);

impl Options {
    fn parse(arguments: &[String]) -> Result<Self, Failure> {
        let mut options = Vec::new();
        let is_switch = |a: &&String| SWITCHES.contains(&a.as_str());
        let (switches, valued): (Vec<&String>, Vec<&String>) =
            arguments.iter().partition(is_switch);
        options.extend(switches.into_iter().map(|s| (s.clone(), String::new())));
        let valued: Vec<String> = valued.into_iter().cloned().collect();
        for pair in valued.chunks(2) {
            match pair {
                [name, value] if name.starts_with("--") && !value.starts_with("--") => {
                    options.push((name.clone(), value.clone()));
                }
                _ => return Err(format!("{} needs a value\n\n{USAGE}", pair[0]).into()),
            }
        }
        Ok(Self(options))
    }

    fn take(&mut self, name: &str) -> Option<String> {
        let at = self.0.iter().position(|(n, _)| n == name)?;
        Some(self.0.remove(at).1)
    }

    fn switch(&mut self, name: &str) -> bool {
        self.take(name).is_some()
    }

    fn need(&mut self, name: &str) -> Result<String, Failure> {
        let missing = || format!("{name} is missing\n\n{USAGE}").into();
        self.take(name).ok_or_else(missing)
    }

    fn end(self) -> Result<(), Failure> {
        match self.0.first() {
            None => Ok(()),
            Some((name, _)) => Err(format!("{name} is unknown or given twice\n\n{USAGE}").into()),
        }
    }
}

fn git_ledger(options: &mut Options) -> Result<Ledger<Git>, Failure> {
    let remote = options.take("--remote").unwrap_or_else(|| "origin".into());
    let git = Git::open(&crates_dir(), &remote, PUBLIC_REMOTE, PUBLIC_BRANCH)?;
    Ok(Ledger::new(git, Freeze::compute(REGISTERED_SNAPSHOT)?))
}

fn ended(ending: &Ending) -> ExitCode {
    match ending {
        Ending::Complete => println!("complete"),
        Ending::ChecksFailed(failures) => println!("checks failed, nothing scored: {failures:?}"),
        Ending::SampleTooSmall => println!("too few pairs matched, nothing scored"),
    }
    match ending {
        Ending::Complete => ExitCode::SUCCESS,
        _ => ExitCode::from(3),
    }
}

fn run(mut options: Options) -> Result<ExitCode, Failure> {
    let folder = PathBuf::from(options.need("--private")?);
    if let Some(vault) = options.take("--rehearsal") {
        let design = match options.take("--design").as_deref() {
            None | Some("registered") => Design::default(),
            Some("small") => Design::small(),
            Some(other) => return Err(format!("no design {other}").into()),
        };
        options.end()?;
        let vault = Path::new(&vault);
        let subject = Subject::rehearsal(vault, design)?;
        let private = Private::open(&folder, Some(vault))?;
        let throwaway = Folder::new(&folder.join("throwaway-repository"));
        let mut ledger = Ledger::new(throwaway, Freeze::compute(subject.digest())?);
        return Ok(ended(&execute(&subject, &private, &mut ledger)?));
    }
    let snapshot = PathBuf::from(options.need("--snapshot")?);
    let mut ledger = git_ledger(&mut options)?;
    options.end()?;
    let subject = Subject::registered(&snapshot)?;
    let private = Private::open(&folder, Some(&snapshot))?;
    Ok(ended(&execute(&subject, &private, &mut ledger)?))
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
    let mut effort = Effort::registered();
    if let Some(vaults) = options.take("--vaults") {
        effort.vaults = vaults.parse()?;
    }
    match options.take("--size").as_deref() {
        None | Some("full") => {}
        Some("small") => effort.size = Size::Small,
        Some(other) => return Err(format!("no size {other}").into()),
    }
    let out = options.take("--out");
    options.end()?;
    // The same digest as in `FREEZE.json`: which code these results are for.
    let code = Freeze::compute(REGISTERED_SNAPSHOT)?.code;
    let outcomes = synthetic::run_all(&rows, &effort, |outcome, seconds| {
        let passed = if outcome.passes { "passes" } else { "FAILS" };
        eprintln!("{} {passed} ({seconds:.0} s)", outcome.row.name());
    })?;
    let table = synthetic_tests_text(&code, &synthetic::table(&outcomes));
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

fn size(options: &mut Options) -> Result<Size, Failure> {
    match options.take("--size").as_deref() {
        None | Some("full") => Ok(Size::Full),
        Some("small") => Ok(Size::Small),
        Some(other) => Err(format!("no size {other}").into()),
    }
}

/// Bundles of a real corpus name its pages, so they stay out of the public
/// repository (ADR-2280).
fn outside_the_repository(file: &Path) -> Result<(), Failure> {
    let crates = crates_dir();
    let root = crates.parent().ok_or("the crate has no repository")?;
    let folder = match file.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    if folder.canonicalize()?.starts_with(root.canonicalize()?) {
        return Err("a bundle of a real corpus is written outside the repository".into());
    }
    Ok(())
}

fn make_bundle(mut options: Options) -> Result<ExitCode, Failure> {
    let snapshot = PathBuf::from(options.need("--snapshot")?);
    let method = options
        .take("--method")
        .map(|name| {
            let found = methods::NAMES.iter().position(|n| *n == name);
            let names = methods::NAMES.join(", ");
            found.ok_or_else(|| format!("no method {name}; there are {names}"))
        })
        .transpose()?;
    let kinds = options.need("--kind")?;
    let request = Request {
        method,
        kinds: kinds.split(',').map(str::parse).collect::<Result<_, _>>()?,
        limit: options.need("--k")?.parse()?,
        seed: options.need("--seed")?.parse()?,
        synthetic: options.switch("--synthetic"),
        real_corpus: options.switch("--i-know-this-is-the-real-corpus"),
    };
    let out = PathBuf::from(options.need("--out")?);
    let ranks = options.take("--ranks").map(PathBuf::from);
    options.end()?;
    if !request.synthetic {
        for file in std::iter::once(&out).chain(&ranks) {
            outside_the_repository(file)?;
        }
    }
    let made = bundle::make(&snapshot, &request)?;
    std::fs::write(&out, made.bundle.to_json()?)?;
    if let Some(ranks) = ranks {
        std::fs::write(ranks, serde_json::to_string_pretty(&made.ranks)? + "\n")?;
    }
    for count in &made.counts {
        println!(
            "{}: {} found among {} considered",
            count.kind, count.found, count.considered
        );
    }
    println!("{} candidates written", made.bundle.candidates().len());
    println!("method name: {}", made.bundle.run().method.name);
    println!("{OTHER_NAMES_STAY}");
    Ok(ExitCode::SUCCESS)
}

fn command(name: &str, mut options: Options) -> Result<ExitCode, Failure> {
    match name {
        "freeze" => {
            let snapshot = PathBuf::from(options.need("--snapshot")?);
            options.end()?;
            let subject = Subject::registered(&snapshot)?;
            let freeze = Freeze::compute(subject.digest())?;
            let crates = crates_dir();
            let root = crates.parent().ok_or("the crate has no repository")?;
            let tests = std::fs::read_to_string(root.join(SYNTHETIC_TESTS_PATH));
            check_synthetic_tests(&tests.unwrap_or_default(), &freeze.code)?;
            let folder = root.join(RESULTS_PATH);
            std::fs::create_dir_all(&folder)?;
            let path = folder.join("FREEZE.json");
            std::fs::write(&path, freeze.to_json())?;
            println!("{}\nfreeze digest {}", path.display(), freeze.digest());
        }
        "run" => return run(options),
        "crashed" => {
            let private = Private::open(Path::new(&options.need("--private")?), None)?;
            let status = options.need("--status")?;
            let mut ledger = git_ledger(&mut options)?;
            options.end()?;
            log_crash(&private, &mut ledger, &status)?;
        }
        "publish" => {
            let private = Private::open(Path::new(&options.need("--private")?), None)?;
            let mut ledger = git_ledger(&mut options)?;
            options.end()?;
            publish(&private, &mut ledger)?;
        }
        "synthetic-vault" => {
            let row = row(&options.need("--row")?)?;
            let out = options.need("--out")?;
            let size = size(&mut options)?;
            let plants = options.take("--plants").map_or(Ok(0), |n| n.parse())?;
            options.end()?;
            synthetic::write(&row.spec(size).with_plants(plants), Path::new(&out))?;
        }
        "bundle" => return make_bundle(options),
        "synthetic-tests" => return synthetic_tests(options),
        _ => return Err(USAGE.into()),
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    // A panic's message could quote the corpus; its place cannot.
    std::panic::set_hook(Box::new(|panic| {
        let place = panic.location().map(ToString::to_string);
        eprintln!("coanalysis: panic at {}", place.unwrap_or_default());
    }));
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some((name, rest)) = arguments.split_first() else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    let result = match name.as_str() {
        "screen" => screen::command(rest),
        "fusion" => fusion::command(rest),
        _ => Options::parse(rest).and_then(|options| command(name, options)),
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            eprintln!("coanalysis: {error}");
            ExitCode::FAILURE
        }
    }
}
