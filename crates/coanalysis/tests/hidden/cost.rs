//! Timings, printed as counts and seconds only. Run in release mode:
//! `cargo test --release --test hidden -- --ignored --nocapture cost`

use std::path::Path;
use std::time::Instant;

use coanalysis::balance;
use coanalysis::corpus::Snapshot;
use coanalysis::eligible::Ground;
use coanalysis::matching::{Matching, SAMPLE_SIZE};
use coanalysis::residue;
use coanalysis::seeds::Seeds;
use coanalysis::text::{split_units, NameTable, Texts, Unit, UnitKind};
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
