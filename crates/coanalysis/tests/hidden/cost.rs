//! Timings, printed as counts and seconds only. Run in release mode:
//! `cargo test --release --test hidden -- --ignored --nocapture cost`

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;

use coanalysis::balance;
use coanalysis::corpus::Snapshot;
use coanalysis::eligible::Ground;
use coanalysis::matching::{Matching, SAMPLE_SIZE};
use coanalysis::names::fold_tokens;
use coanalysis::residue;
use coanalysis::seeds::Seeds;
use coanalysis::text::{paragraphs, split_units, NameTable, Passage, Texts, Unit, UnitKind};
use coanalysis::view::{Level, Views};
use rayon::prelude::*;

use crate::vault::{random, Shape};

fn timed<T>(stage: &str, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = work();
    println!("{stage}: {:.2} s", start.elapsed().as_secs_f64());
    out
}

/// Loader, unit splitter and name table on the snapshot in
/// `COANALYSIS_SNAPSHOT`. Nothing else may run on it before the freeze
/// (`PROTOCOL.md` section 12).
#[test]
#[ignore = "needs a corpus snapshot"]
fn cost_of_the_first_steps_on_a_snapshot() {
    let root = std::env::var("COANALYSIS_SNAPSHOT").expect("COANALYSIS_SNAPSHOT is set");
    let snapshot = timed("load", || Snapshot::load(Path::new(&root)).unwrap());
    let corpus = &snapshot.corpus;
    let units: Vec<Vec<Unit>> = timed("split", || {
        corpus
            .pages
            .par_iter()
            .map(|p| split_units(&p.body))
            .collect()
    });
    let names = timed("name table", || NameTable::new(corpus, &units));
    let kind = |k: UnitKind| units.iter().flatten().filter(|u| u.kind == k).count();
    let mut per_page: Vec<usize> = units.iter().map(Vec::len).collect();
    per_page.sort_unstable();
    println!("pages {}", corpus.pages.len());
    println!("units {}", per_page.iter().sum::<usize>());
    println!("units on the median page {}", per_page[per_page.len() / 2]);
    println!(
        "headings {}, bullets {}, table rows {}, code {}, prose {}",
        kind(UnitKind::Heading),
        kind(UnitKind::Bullet),
        kind(UnitKind::TableRow),
        kind(UnitKind::Code),
        kind(UnitKind::Prose)
    );
    println!("distinct names (folded, cased) {:?}", names.sizes());
}

/// What Deviation D4 reports of the snapshot in `COANALYSIS_SNAPSHOT`: counts of
/// pages, titles and names, from the loader, the splitter and the name table
/// alone. It knows of no link between pages and prints no name.
#[test]
#[ignore = "needs a corpus snapshot"]
fn names_across_units_on_a_snapshot() {
    let root = std::env::var("COANALYSIS_SNAPSHOT").expect("COANALYSIS_SNAPSHOT is set");
    let snapshot = Snapshot::load(Path::new(&root)).unwrap();
    let corpus = &snapshot.corpus;
    let units: Vec<Vec<Unit>> = corpus
        .pages
        .par_iter()
        .map(|p| split_units(&p.body))
        .collect();
    let names = NameTable::new(corpus, &units);
    let wrapped = |units: &Vec<Unit>| paragraphs(units).any(|p| p[0].line != p[p.len() - 1].line);
    println!(
        "bodies with a prose paragraph of two lines or more: {}",
        units.iter().filter(|u| wrapped(u)).count()
    );
    // By page: other pages named only across a line break; only across a cut within
    // a line; and only between a bullet and the prose line straight below it, which
    // section 3 does not join.
    let found: Vec<[usize; 3]> = corpus
        .pages
        .par_iter()
        .zip(&units)
        .enumerate()
        .map(|(page, (record, units))| {
            let read = |units: &[Unit]| Passage::new(&record.body, units, &corpus.resolver);
            let mut sets: [BTreeSet<usize>; 4] = Default::default();
            for paragraph in paragraphs(units) {
                let passage = read(paragraph);
                sets[0].extend(passage.reading.links.iter().filter_map(|l| l.page));
                for (place, other) in names.matches(&passage.reading.text) {
                    let at = passage.touched(&place);
                    let (first, last) = (&paragraph[at.start], &paragraph[at.end - 1]);
                    let kind = if first.line != last.line {
                        1
                    } else {
                        2 * usize::from(at.len() > 1)
                    };
                    sets[kind].insert(other);
                }
            }
            for i in 1..units.len() {
                let gap = &record.body[units[i - 1].range.end..units[i].range.start];
                let below = gap.matches('\n').count() == 1 && units[i].kind == UnitKind::Prose;
                if below && units[i - 1].kind == UnitKind::Bullet {
                    let passage = read(&units[i - 1..=i]);
                    let matches = names.matches(&passage.reading.text).into_iter();
                    sets[3].extend(
                        matches
                            .filter(|(at, _)| passage.touched(at).len() > 1)
                            .map(|m| m.1),
                    );
                }
            }
            let mut seen = std::mem::take(&mut sets[0]);
            seen.insert(page);
            [1, 2, 3].map(|kind| {
                let new = sets[kind].difference(&seen).count();
                seen.extend(sets[kind].iter());
                new
            })
        })
        .collect();
    for (kind, what) in [
        "a line break",
        "a cut within a line",
        "a bullet and the line below",
    ]
    .iter()
    .enumerate()
    {
        let pages = found.iter().filter(|f| f[kind] > 0).count();
        let all: usize = found.iter().map(|f| f[kind]).sum();
        println!("bodies that name another page only across {what}: {pages}, names {all}");
    }
    let cut = corpus
        .pages
        .iter()
        .filter(|p| split_units(&p.title).len() > 1)
        .count();
    println!("titles that the splitter cuts: {cut}");
    // Titles of the form `X (Y)`, and which part no alias, stem, slug or tail gives.
    let mut titles = [0; 6];
    for page in &corpus.pages {
        let title = page.title.trim();
        let Some((x, y)) = title.strip_suffix(')').and_then(|t| t.rsplit_once('(')) else {
            continue;
        };
        let stem = page.id.rsplit('/').next().unwrap_or(&page.id);
        let own: BTreeSet<String> = [stem, &page.slug, &page.resource_slug]
            .into_iter()
            .chain(page.aliases.iter().map(String::as_str))
            .map(|name| fold_tokens(name).concat())
            .collect();
        let [no_x, no_y] = [x, y].map(|part| !own.contains(&fold_tokens(part).concat()));
        let short = (2..=8).contains(&y.chars().count());
        let abbreviation = short && y.chars().filter(|c| c.is_uppercase()).count() > 1;
        let one_word = !abbreviation && fold_tokens(y).len() == 1;
        for (n, holds) in [true, no_x, no_y, no_x && no_y, !abbreviation, one_word]
            .iter()
            .enumerate()
        {
            titles[n] += usize::from(*holds);
        }
    }
    let [all, no_x, no_y, neither, ordinary, one_word] = titles;
    println!(
        "titles X (Y): {all}; without X as alias {no_x}, without Y {no_y}, without both {neither}"
    );
    println!("of them Y is no abbreviation: {ordinary}, and is one word: {one_word}");
}

/// Every step on an invented vault of the real one's size.
#[test]
#[ignore = "takes a minute"]
fn cost_of_every_step_on_a_full_invented_vault() {
    let shape = Shape {
        pages: 9_900,
        links: 103_000,
        filler: 12,
    };
    let snapshot = timed("write and load", || random(&shape, "test/full").load());
    let corpus = &snapshot.corpus;
    println!("pages {}, pairs {}", corpus.pages.len(), corpus.pairs.len());
    let texts = timed("texts", || Texts::new(corpus));
    let ground = timed("ground", || Ground::new(&snapshot, &texts));
    let eligible = timed("eligible", || ground.eligible());
    println!("eligible {}", eligible.pairs.len());
    let seeds = Seeds::default();
    let matching = timed("matching", || {
        Matching::run(
            &ground,
            &eligible,
            seeds.generator("test/sample"),
            seeds.generator("test/match"),
            SAMPLE_SIZE,
        )
    });
    println!(
        "matched {}, unmatched {}",
        matching.pairs(),
        matching.unmatched.len()
    );
    let views = timed("views", || Views::new(corpus, &texts, ground.graph()));
    let tokens: usize = timed("every view at every level", || {
        matching
            .items
            .par_iter()
            .map(|item| {
                Level::ALL
                    .map(|level| {
                        let view = views.view(item, level);
                        view.text(item.a).len() + view.text(item.b).len()
                    })
                    .iter()
                    .sum::<usize>()
            })
            .sum()
    });
    println!("tokens {tokens}");
    assert!(timed("balance", || balance::check(&ground, &matching.items)).passes());
    let residue = timed("residue", || {
        residue::check(&matching.items, &views, texts.names(), &corpus.resolver)
    });
    assert!(residue.is_clean());
}
