//! Counts for the plan, with test seeds and no score: what the exclusions leave, and
//! how many pairs can be matched.
use coanalysis::{
    corpus::Snapshot, eligible::Ground, matching::Matching, seeds::Seeds, text::Texts,
};
use std::collections::BTreeMap;

fn main() {
    let dir = std::env::args().nth(1).expect("the vault");
    let snapshot = Snapshot::load(dir.as_ref()).expect("a vault");
    let corpus = &snapshot.corpus;
    let unresolved = corpus
        .links
        .iter()
        .filter(|l| l.target.page().is_none())
        .count();
    println!("digest {}", snapshot.input_digest);
    println!(
        "pages {} links {} pairs {} unresolved {unresolved}",
        corpus.pages.len(),
        corpus.links.len(),
        corpus.pairs.len()
    );
    let texts = Texts::new(corpus);
    let ground = Ground::new(&snapshot, &texts);
    let left_out = (0..corpus.pages.len())
        .filter(|&p| ground.page_excluded(p))
        .count();
    println!(
        "pages with an equivalent {left_out}; edges {}",
        ground.graph().edges().len()
    );
    for (rule, pairs) in coanalysis::census::likely_synonyms(corpus, &Default::default()) {
        println!("  {rule} {}", pairs.len());
    }
    let eligible = ground.eligible();
    println!(
        "excluded {:?}; eligible {}",
        eligible.counts(),
        eligible.pairs.len()
    );
    let mut lost: BTreeMap<usize, usize> = BTreeMap::new();
    for pair in &eligible.pairs {
        let (a, b) = pair.pages;
        let ends = usize::from(!texts.page(a).blocks(b).is_empty())
            + usize::from(!texts.page(b).blocks(a).is_empty());
        *lost.entry(ends).or_default() += 1;
    }
    println!("ends that lose text {lost:?}");
    let seeds = Seeds::default();
    let matching = Matching::run(
        &ground,
        &eligible,
        seeds.generator("test/feasible-sample"),
        seeds.generator("test/feasible-match"),
        10_000,
    );
    println!(
        "matched {} of {} tried",
        matching.pairs(),
        matching.pairs() + matching.unmatched.len()
    );
}
