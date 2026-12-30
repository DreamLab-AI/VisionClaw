//! `PROTOCOL-debian.md` section 6: does the model know a page by its other half? No link
//! is read. Arguments: the vault, and the address of the embedding service.
use std::collections::BTreeSet;

use coanalysis::meaning::{Model, Vectors};
use coanalysis::{corpus::Snapshot, seeds::Seeds, text::Texts};
use rand::Rng;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("the vault");
    let model = Model::Service(args.next().expect("the address of the service"));
    model.check().expect("the registered model");
    let snapshot = Snapshot::load(dir.as_ref()).expect("a vault");
    let texts = Texts::new(&snapshot.corpus);
    let mut pages: Vec<usize> = (0..texts.len())
        .filter(|&p| texts.page(p).units().len() >= 4)
        .collect();
    println!("{} pages of four or more units", pages.len());
    let mut rng = Seeds::rehearsal().generator("model/halves");
    for at in 0..1_000 {
        let other = rng.gen_range(at..pages.len());
        pages.swap(at, other);
    }
    pages.truncate(1_000);
    let halves: Vec<[String; 2]> = pages
        .iter()
        .map(|&p| {
            let body = &snapshot.corpus.pages[p].body;
            let units: Vec<&str> = texts
                .page(p)
                .units()
                .iter()
                .map(|u| &body[u.range.clone()])
                .collect();
            let (a, b) = units.split_at(units.len() / 2);
            [a.join("\n"), b.join("\n")]
        })
        .collect();
    let all: BTreeSet<String> = halves.iter().flatten().cloned().collect();
    let vectors = Vectors::new(&model, all).expect("vectors");
    let closer = (0..halves.len()).filter(|&at| {
        let other = (at + rng.gen_range(1..halves.len())) % halves.len();
        vectors.cosine(&halves[at][0], &halves[at][1])
            > vectors.cosine(&halves[at][0], &halves[other][1])
    });
    let share = closer.count() as f64 / halves.len() as f64;
    println!(
        "own half closer in {share:.3}, at least 0.900 needed: {}",
        if share >= 0.9 { "passes" } else { "fails" }
    );
}
