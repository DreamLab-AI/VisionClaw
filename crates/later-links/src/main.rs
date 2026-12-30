//! `later-links <step> …`: see `USAGE`.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::{Path, PathBuf};

use later_links::cases::{Answer, Cases, Question, Set};
use later_links::meaning::{Model, Vectors};
use later_links::release::Release;
use later_links::report::Results;
use later_links::score::{halves, whole, Listed, Scored, Scorer};
use later_links::seeds::Seeds;
use rayon::prelude::*;
use serde::de::DeserializeOwned;
use serde::Serialize;

const USAGE: &str = "\
later-links cases   --old <Packages>,<Translation> --new <Packages>,<Translation> --step <name> --out <dir>
later-links vectors --old <Packages>,<Translation> --questions <file> --file <file> (--model <address> | --stand-in)
later-links score   --old <Packages>,<Translation> --vectors <file> --questions <file> --part checks|main --out <dir>
later-links checks  --dir <dir> --step <name>
later-links report  --dir <dir> --step <name>";

type Failure = Box<dyn Error>;

struct Options(BTreeMap<String, String>);

impl Options {
    fn need(&self, name: &str) -> Result<&str, Failure> {
        let value = self.0.get(name).map(String::as_str);
        value.ok_or_else(|| format!("{name} is missing\n{USAGE}").into())
    }
    fn release(&self, name: &str) -> Result<Release, Failure> {
        let (packages, texts) = self.need(name)?.split_once(',').ok_or(USAGE)?;
        Ok(Release::load(Path::new(packages), Path::new(texts))?)
    }
    fn dir(&self, name: &str) -> Result<PathBuf, Failure> {
        let dir = PathBuf::from(self.need(name)?);
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }
    fn seeds(&self) -> Result<Seeds, Failure> {
        Ok(Seeds {
            step: self.need("--step")?.to_owned(),
        })
    }
}

fn write<T: Serialize>(path: PathBuf, rows: &[T]) -> Result<(), Failure> {
    let rows: Result<Vec<String>, _> = rows.iter().map(serde_json::to_string).collect();
    Ok(std::fs::write(path, rows?.join("\n") + "\n")?)
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, Failure> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

/// Whether a question belongs to checks 1 and 2.
fn for_checks(q: &Question) -> bool {
    matches!(q.set, Set::KnownNeed | Set::Halves)
}

fn main() -> Result<(), Failure> {
    let mut args = std::env::args().skip(1);
    let step = args.next().ok_or(USAGE)?;
    let mut options = BTreeMap::new();
    while let Some(name) = args.next() {
        let value = if name == "--stand-in" {
            String::new()
        } else {
            args.next().ok_or(USAGE)?
        };
        options.insert(name, value);
    }
    let options = Options(options);
    match step.as_str() {
        "cases" => {
            let read = |name| options.release(name).map_err(|e| e.to_string());
            let (old, new) = rayon::join(|| read("--old"), || read("--new"));
            let (old, new) = (old?, new?);
            let out = options.dir("--out")?;
            let cases = Cases::new(&old, &new, &options.seeds()?);
            write(out.join("questions.jsonl"), &cases.questions)?;
            write(out.join("key.jsonl"), &cases.answers)?;
            let mut counts = cases.counts;
            counts.insert("packages in the older release".into(), old.names.len());
            counts.insert("packages in the newer release".into(), new.names.len());
            for q in &cases.questions {
                *counts.entry(format!("questions: {:?}", q.set)).or_insert(0) += 1;
            }
            let counts = serde_json::to_string_pretty(&counts)? + "\n";
            std::fs::write(out.join("counts.json"), &counts)?;
            print!("{counts}");
        }
        "vectors" => {
            let old = options.release("--old")?;
            let model = if options.0.contains_key("--stand-in") {
                Model::StandIn
            } else {
                Model::Service(options.need("--model")?.to_owned())
            };
            model.check()?;
            let mut texts: BTreeSet<String> =
                (0..old.names.len()).map(|p| whole(&old, p)).collect();
            // Every page of check 2 is the page of a question.
            let questions: Vec<Question> = read(Path::new(options.need("--questions")?))?;
            let halved = questions.iter().filter(|q| q.set == Set::Halves);
            let halved = halved.filter_map(|q| old.page(&q.page));
            texts.extend(halved.flat_map(|p| halves(&old, p)));
            Vectors::make(&model, &texts, Path::new(options.need("--file")?))?;
            println!("{} distinct texts", texts.len());
        }
        "score" => {
            let old = options.release("--old")?;
            let vectors = Vectors::load(Path::new(options.need("--vectors")?))?;
            let mut questions: Vec<Question> = read(Path::new(options.need("--questions")?))?;
            let part = options.need("--part")?;
            if !["checks", "main"].contains(&part) {
                return Err(USAGE.into());
            }
            questions.retain(|q| for_checks(q) == (part == "checks"));
            let out = options.dir("--out")?;
            let scorer = Scorer::new(&old, &vectors);
            let scored: Result<Vec<Scored>, _> =
                questions.par_iter().map(|q| scorer.score(q)).collect();
            write(out.join(format!("scores-{part}.jsonl")), &scored?)?;
            if part == "checks" {
                return Ok(());
            }
            // The controls of the whole archive leave no new need out.
            let main = questions.iter().filter(|q| q.set == Set::Archive);
            let pages: BTreeSet<usize> = main.filter_map(|q| old.page(&q.page)).collect();
            let pages: Vec<usize> = pages.into_iter().collect();
            let lists: Result<Vec<Listed>, _> = pages.par_iter().map(|&p| scorer.list(p)).collect();
            write(out.join("lists.jsonl"), &lists?)?;
        }
        "checks" | "report" => {
            let dir = options.dir("--dir")?;
            let mut questions: Vec<Question> = read(&dir.join("questions.jsonl"))?;
            let mut scored: Vec<Scored> = Vec::new();
            if step == "report" {
                scored = read(&dir.join("scores-main.jsonl"))?;
            } else {
                questions.retain(for_checks);
            }
            // The questions of the checks come last.
            scored.extend(read::<Scored>(&dir.join("scores-checks.jsonl"))?);
            let answers: Vec<Answer> = read(&dir.join("key.jsonl"))?;
            let seeds = options.seeds()?;
            let results = Results::new(&questions, &scored, &answers, &seeds);
            let checks = results.checks()?;
            std::fs::write(dir.join("checks.md"), checks.markdown())?;
            print!("{}", checks.markdown());
            if !checks.pass() {
                return Err("a check failed: nothing else is shown".into());
            }
            if step == "report" {
                let lists: Vec<Listed> = read(&dir.join("lists.jsonl"))?;
                let report = results.report(&lists)?;
                let json = serde_json::to_string_pretty(&report)? + "\n";
                std::fs::write(dir.join("report.json"), json)?;
                std::fs::write(dir.join("report.md"), report.markdown())?;
                print!("\n{}", report.markdown());
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}
