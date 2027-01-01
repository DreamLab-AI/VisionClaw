//! The fusion test on a public corpus (`PROTOCOL-FUSION-PUBLIC.md`).
//!
//! This is only the order of the steps. The draw, the leak checks, the lists, the scores,
//! the labels and the report are those of the kit, called as `coanalysis-fusion-1` called
//! them. It is an example and not a part of the library, so that the digest of the kit's
//! code stays that of the earlier test.
//!
//! ```text
//! fusion_public sizes   --vault <dir>
//! fusion_public freeze  --vault <dir> --rules-commit <commit> --results <dir>
//! fusion_public prepare --vault <dir> --results <dir> --private <dir>
//! fusion_public score   --vault <dir> --results <dir> --private <dir>
//! ```
//!
//! `prepare` draws the links and checks for leaks, and writes the line `scoring`, which is
//! to be pushed before `score`. With `--made-up` a vault with the mark `SYNTHETIC` is taken
//! at the small scale, and the rules need not be fixed.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use coanalysis::corpus::Snapshot;
use coanalysis::eligible::Ground;
use coanalysis::fusion::freeze::{are_fixed, FusionFreeze};
use coanalysis::fusion::measure::{finds, Link};
use coanalysis::fusion::recovery::{Drawn, Scale, Sizes};
use coanalysis::fusion::report::Report;
use coanalysis::fusion::List;
use coanalysis::run::screen_log::{Line, State};
use coanalysis::run::SYNTHETIC_MARK;
use coanalysis::screen::calls::digest;
use coanalysis::screen::seen::Seen;
use coanalysis::seeds::Seeds;
use coanalysis::text::Texts;
use serde_json::json;

/// A group of hidden links: its name, and which numbers of naming units it holds.
type Group = (&'static str, fn(usize) -> bool);
type Outcome<T> = Result<T, Box<dyn Error>>;

const QUESTION: &str = "coanalysis-fusion-public-1";
const RULES: &str = include_str!("../PROTOCOL-FUSION-PUBLIC.md");
const FREEZE: &str = "fusion-freeze.json";
const LOG: &str = "fusion-runs.jsonl";

/// The numbers of the test: those of `coanalysis-fusion-1` (rules, section 4).
fn sizes(made_up: bool) -> Sizes {
    if made_up {
        Scale::Small.sizes()
    } else {
        Scale::Registered.sizes()
    }
}

/// The first 8 bytes of SHA-256 of `<question>|<commit of the rules>|<code>`.
fn master(commit: &str, code: &str) -> u64 {
    let text = digest(&format!("{QUESTION}|{commit}|{code}"));
    u64::from_str_radix(&text[..16], 16).expect("hexadecimal digits")
}

fn freeze_of(snapshot: &Snapshot, commit: String) -> Outcome<FusionFreeze> {
    let of = FusionFreeze::compute(&snapshot.input_digest, &Seen::none(), Some(commit), None)?;
    Ok(FusionFreeze {
        question: QUESTION.to_owned(),
        rules: digest(RULES),
        ..of
    })
}

fn log(results: &Path) -> Outcome<Vec<Line>> {
    let path = results.join(LOG);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

fn append(results: &Path, line: &Line) -> Outcome<()> {
    let mut lines = log(results)?;
    lines.push(line.clone());
    let text: Result<Vec<String>, _> = lines.iter().map(serde_json::to_string).collect();
    Ok(std::fs::write(results.join(LOG), text?.join("\n") + "\n")?)
}

/// How many text units of the two pages of a link name the other page. Hiding takes them.
fn lost(texts: &Texts, link: &Link) -> usize {
    let [p, q] = link.pages.map(|page| page as usize);
    texts.page(p).blocks(q).len() + texts.page(q).blocks(p).len()
}

/// Figures beside the report: every count as it is, since the corpus is public, and the
/// split by how many places named the other page.
fn supplement(texts: &Texts, links: &[Link], sizes: &Sizes) -> (serde_json::Value, String) {
    let groups: [Group; 4] = [
        ("all hidden links", |_| true),
        ("no text taken", |n| n == 0),
        ("one place named the other page", |n| n == 1),
        ("two or more places did", |n| n > 1),
    ];
    let mut text = String::from(
        "# Further counts\n\nNo label rests on these. Every count is given as it is, as the \
         corpus is public. The groups are by the number of text units, in both articles \
         together, that named the other article and were hidden.\n",
    );
    let mut out = Vec::new();
    for (name, holds) in groups {
        let of: Vec<Link> = links
            .iter()
            .filter(|link| holds(lost(texts, link)))
            .cloned()
            .collect();
        let in_pool = of.iter().filter(|link| link.in_pool).count();
        let [short, long] = sizes.lengths;
        let _ = write!(
            text,
            "\n## {name}: {} links, {in_pool} in the pool\n\n| List | In the first {short} | In \
             the first {long} |\n|---|---|---|\n",
            of.len()
        );
        let mut lists = BTreeMap::new();
        for list in List::ALL {
            let found = [0, 1].map(|length| finds(&of, list, length));
            let _ = writeln!(text, "| {} | {} | {} |", list.name(), found[0], found[1]);
            lists.insert(list.name(), found);
        }
        out.push(json!({"group": name, "links": of.len(), "in_pool": in_pool, "finds": lists}));
    }
    (json!({"places": sizes.lengths, "groups": out}), text)
}

struct Options(Vec<String>);

impl Options {
    fn path(&self, name: &str) -> Outcome<PathBuf> {
        self.text(name).map(PathBuf::from)
    }

    fn text(&self, name: &str) -> Outcome<String> {
        let at = self.0.iter().position(|word| word == name);
        let value = at.and_then(|at| self.0.get(at + 1));
        value.cloned().ok_or_else(|| format!("needs {name}").into())
    }
}

fn main() -> Outcome<()> {
    let options = Options(std::env::args().skip(1).collect());
    let step = options.0.first().cloned().unwrap_or_default();
    let made_up = options.0.iter().any(|word| word == "--made-up");
    let root = options.path("--vault")?;
    if made_up != root.join(SYNTHETIC_MARK).is_file() {
        return Err("--made-up goes with a made-up vault, and only with one".into());
    }
    let snapshot = Snapshot::load(&root)?;
    if step == "sizes" {
        return show_sizes(&snapshot);
    }
    if !made_up {
        are_fixed(RULES)?;
    }
    let results = options.path("--results")?;
    let frozen = results.join(FREEZE);
    if step == "freeze" {
        if frozen.exists() || !log(&results)?.is_empty() {
            return Err("there is a freeze already".into());
        }
        let freeze = freeze_of(&snapshot, options.text("--rules-commit")?)?;
        std::fs::write(&frozen, freeze.to_json())?;
        println!("{}freeze digest {}", freeze.to_json(), freeze.digest());
        return Ok(());
    }
    let freeze: FusionFreeze = serde_json::from_str(&std::fs::read_to_string(&frozen)?)?;
    let commit = freeze.rules_commit.clone().unwrap_or_default();
    if freeze != freeze_of(&snapshot, commit.clone())? {
        return Err("the vault, the code, the rules or the machine is not the frozen one".into());
    }
    let (seeds, sizes) = (Seeds::new(master(&commit, &freeze.code)), sizes(made_up));
    let bound = freeze.digest();
    let line = |state| Line::new(QUESTION, &freeze.snapshot, &bound, state);
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(&snapshot, &texts);
    let drawn = Drawn::new(
        &snapshot,
        &texts,
        &ground,
        &Seen::none(),
        None,
        &seeds,
        sizes.clone(),
    )?;
    let private = options.path("--private")?;
    match step.as_str() {
        "prepare" => {
            if !log(&results)?.is_empty() {
                return Err("the log has lines already: there is one run".into());
            }
            append(&results, &line(State::Listing))?;
            println!("{:#?}", drawn.counts);
            if drawn.counts.hidden < sizes.fewest_hidden {
                let mut void = line(State::Void);
                void.reason = Some("too-few-links".into());
                append(&results, &void)?;
                return Err("too few links to hide: the test is over".into());
            }
            let failures = drawn.check(&seeds);
            if !failures.is_empty() {
                let mut failed = line(State::ChecksFailed);
                failed.reason = Some(serde_json::to_string(&failures)?);
                append(&results, &failed)?;
                return Err(format!("leak checks failed: {failures:?}").into());
            }
            std::fs::create_dir_all(&private)?;
            std::fs::write(private.join("draw.jsonl"), drawn.text())?;
            let mut scoring = line(State::Scoring);
            scoring.list = Some(digest(&drawn.text()));
            append(&results, &scoring)?;
            println!("every leak check passed; push {LOG}, then score");
        }
        "score" => {
            let last = log(&results)?.pop().ok_or("prepare comes first")?;
            let draw = Some(digest(&drawn.text()));
            if last.state != State::Scoring || last.freeze != bound || last.list != draw {
                return Err("the log does not allow this draw to be scored".into());
            }
            let scored = drawn.score(&seeds)?;
            let report = Report::new(&freeze, made_up, &drawn.counts, &scored, &sizes);
            let text = serde_json::to_string_pretty(&report)? + "\n";
            std::fs::write(results.join("fusion-report.json"), &text)?;
            std::fs::write(results.join("fusion-report.md"), report.markdown())?;
            let links = &scored.lists.links;
            let (figures, words) = supplement(&texts, links, &sizes);
            let figures = serde_json::to_string_pretty(&figures)? + "\n";
            std::fs::write(results.join("fusion-further-counts.json"), figures)?;
            std::fs::write(results.join("fusion-further-counts.md"), words)?;
            let id = |page: u32| snapshot.corpus.pages[page as usize].title.as_str();
            let mut all = String::new();
            for link in links {
                let of = json!({"articles": link.pages.map(id), "naming_units": lost(&texts, link),
                                "link": link});
                all += &(of.to_string() + "\n");
            }
            std::fs::write(private.join("links.jsonl"), all)?;
            let mut complete = line(State::Complete);
            (complete.list, complete.report) = (draw, Some(digest(&text)));
            append(&results, &complete)?;
        }
        _ => return Err("the steps are sizes, freeze, prepare and score".into()),
    }
    Ok(())
}

/// The size of the graph, for the choice of K and of the rounds. No list, and no score.
fn show_sizes(snapshot: &Snapshot) -> Outcome<()> {
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(snapshot, &texts);
    let graph = ground.graph();
    let mut degrees: Vec<usize> = (0..snapshot.corpus.pages.len())
        .map(|page| graph.degree(page))
        .collect();
    degrees.sort_unstable();
    let eligible = ground.eligible();
    let at = |share: f64| degrees[(share * (degrees.len() - 1) as f64) as usize];
    let shares = [0.1, 0.25, 0.5, 0.75, 0.9, 0.99].map(at);
    let figures = json!({
        "pages": degrees.len(),
        "not_public": snapshot.corpus.non_public_pages,
        "linked": graph.edges().len(),
        "eligible": eligible.pairs.len(),
        "excluded": eligible.counts().iter().map(|(why, n)| (format!("{why:?}"), *n)).collect::<BTreeMap<_, _>>(),
        "degree_10_25_50_75_90_99": shares,
        "largest_degree": degrees.last(),
        "domain_roots_not_found": ground.unresolved_roots(),
        "snapshot": snapshot.input_digest,
    });
    println!("{}", serde_json::to_string_pretty(&figures)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seed_depends_on_the_commit_and_on_the_code() {
        assert_eq!(master("a", "b"), master("a", "b"));
        assert_ne!(master("a", "b"), master("b", "b"));
        assert_ne!(master("a", "b"), master("a", "c"));
    }

    #[test]
    fn the_rules_name_the_question_and_keep_the_sizes() {
        assert!(RULES.contains(QUESTION));
        let status = RULES.lines().filter(|line| line.starts_with("Status: "));
        assert_eq!(status.count(), 1);
        assert_eq!(sizes(false).lengths, [100, 1_000]);
        assert_eq!((sizes(false).rounds, sizes(false).matched), (20, 20_000));
    }
}
