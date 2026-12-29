//! The mark *trace of how the corpus was made* (`PROTOCOL.md` section 8.3 and
//! Deviation D2).

use coanalysis::corpus::Snapshot;
use coanalysis::eligible::Ground;
use coanalysis::linksonly::{shuffle_all, Effort, Shuffled};
use coanalysis::matching::Matching;
use coanalysis::run::synthetic;
use coanalysis::seeds::{Seeds, MATCH, SAMPLE};
use coanalysis::shuffle::Comparison;
use coanalysis::stats::AgainstShuffle;
use coanalysis::synth::{Size, Spec};
use coanalysis::text::Texts;

/// Section 8 on a small vault. It has all 200 chains: with few, the means over
/// chains are too rough for the mixing rule, and there is no label.
fn shuffled(spec: &Spec) -> Shuffled {
    let dir = tempfile::tempdir().unwrap();
    synthetic::write(spec, dir.path()).unwrap();
    let snapshot = Snapshot::load(dir.path()).unwrap();
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(&snapshot, &texts);
    let eligible = ground.eligible();
    let seeds = Seeds::rehearsal();
    let [sample, matching] = [SAMPLE, MATCH].map(|purpose| seeds.generator(purpose));
    let matching = Matching::run(&ground, &eligible, sample, matching, 10_000);
    let effort = Effort {
        replicates: 999,
        ..Effort::default()
    };
    shuffle_all(&ground, &eligible, &matching, &seeds, &effort)
        .unwrap()
        .0
}

/// SN under S3: all links, then eligible links.
fn under_s3(shuffled: &Shuffled) -> [&Comparison; 2] {
    let s3 = shuffled.shuffles.iter().find(|s| s.shuffle == "S3");
    let s3 = s3.unwrap();
    [&s3.all.sn, &s3.eligible.sn]
}

/// The eligible version vanishes here because derivable pairs, which share many
/// neighbours, are left out of it. That must not mark SN.
#[test]
fn communities_without_a_tool_effect_give_no_mark() {
    let mut spec = Spec::planted(Size::Small);
    spec.links.community = 0.2;
    spec.links.topic = 0.05;
    let found = shuffled(&spec);
    let [all, eligible] = under_s3(&found);
    // A label at all means that the chains mixed.
    assert!(all.label.is_some() && all.interval.lower > 0.0, "{all:?}");
    assert_eq!(eligible.label, Some(AgainstShuffle::Vanishes));
    assert!(!found.trace);
}

#[test]
fn links_drawn_by_tool_give_the_mark() {
    let found = shuffled(&Spec::tool_trace_links(Size::Small));
    assert_eq!(under_s3(&found)[0].label, Some(AgainstShuffle::Vanishes));
    assert!(found.trace);
}
