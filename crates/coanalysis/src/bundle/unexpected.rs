//! (d) `unexpected-link`: a recorded link that no simple method would expect.
//!
//! **Candidate set.** Every recorded pair of public pages with a server name of
//! their own and a relation other than `same-as`, except where an exclusion 1 to
//! 3 of `PROTOCOL.md` section 4.3 holds (equivalents, domain roots, nested
//! names): there a link is expected or the names decide.
//!
//! **Rule.** The five simple methods score each pair with the link itself left
//! out. The link is unexpected if all of these hold:
//!
//! 1. under each of the five methods, fewer than one in [`ONE_IN`] of the links
//!    of the set score lower;
//! 2. the pages share no neighbour, and neither body names the other page;
//! 3. each page has another neighbour and a text, as point 1 or 2 would hold
//!    without a reason otherwise;
//! 4. the link does not follow by logic from the others (exclusion 5).
//!
//! **Score and order.** One minus the largest share of links that score lower
//! under any method, highest first, then the seeded tie.
//!
//! **Simplest.** The first simple method under which the link is itself among the
//! `K` lowest of the set.
//!
//! **Limits.** The number of links must be low too, so an odd link between two
//! pages with many links is missed, and so is one whose pages share a single
//! neighbour or common words. Short or unusual texts and pages with few links
//! are reported though their link may be plainly right: the rule knows words and
//! links, not meaning. Where words have nothing to do with links, about as many
//! are found as chance gives.

use std::cmp::Reverse;

use rayon::prelude::*;
use visionclaw_candidate::{
    CounterCode, DisproofCode, DisproofNote, Evidence, Path, Question, Relation,
};

use super::{ends_of, simplest, Draft, Found, MakeError, Request, Scores, Work};
use crate::corpus::PageIx;
use crate::eligible::Rule;
use crate::methods;
use crate::stats::Score;

/// "The lowest part" is one in this many. Chosen on synthetic vaults alone, where
/// words and links have little to do with each other: one in ten reported about 1
/// in 100 links there, one in twenty 1 in 300 to 1 in 700.
pub(super) const ONE_IN: usize = 20;

const SHARED_NEIGHBOURS: usize = 1;
const NAMING: usize = 2;

/// Every score of one method, lowest first.
fn ascending(scores: &[Scores], method: usize) -> Vec<Score> {
    let mut sorted: Vec<Score> = scores.iter().map(|s| s[method]).collect();
    sorted.par_sort_unstable();
    sorted
}

/// Where a link stands in one method's order from the lowest score, from 1.
fn rank_from_lowest(scores: &[Scores], ties: &[u64], method: usize, at: usize) -> usize {
    let place = |i: usize| (scores[i][method], ties[i], i);
    1 + (0..scores.len()).filter(|&i| place(i) < place(at)).count()
}

pub(super) fn find(work: &Work<'_>, request: &Request) -> Result<Found, MakeError> {
    let graph = work.ground.graph();
    let set: Vec<[PageIx; 2]> = graph
        .edges()
        .iter()
        .filter(|&&(p, q)| {
            work.named[p].name.is_some()
                && work.named[q].name.is_some()
                && work.ground.excluded_by_name(p, q).is_none()
        })
        .map(|&(p, q)| [p, q])
        .collect();
    let scores = work.scores(&set)?;
    let ties = work.ties(request.seed, &set);
    let sorted: Vec<Vec<Score>> = (0..methods::NAMES.len())
        .map(|method| ascending(&scores, method))
        .collect();

    let has_more = |p: PageIx| graph.degree(p) > 1 && !work.counts.text[p].is_empty();
    let mut unexpected: Vec<(Reverse<Score>, u64, usize)> = (0..set.len())
        .into_par_iter()
        .filter_map(|at| {
            let [p, q] = set[at];
            let own = scores[at];
            let lower = |method: usize| sorted[method].partition_point(|s| *s < own[method]);
            let most = (0..sorted.len()).map(lower).max().unwrap_or(0);
            let is_unexpected = most * ONE_IN < set.len()
                && own[SHARED_NEIGHBOURS].value() == 0.0
                && own[NAMING].value() == 0.0
                && has_more(p)
                && has_more(q)
                && !work
                    .ground
                    .derivations()
                    .derivable(p, q, &[(p, q)], Rule::Registered);
            is_unexpected.then(|| {
                let score = Score::round(1.0 - most as f64 / set.len() as f64);
                score.map(|score| (Reverse(score), ties[at], at))
            })
        })
        .collect::<Result<_, _>>()?;
    unexpected.par_sort_unstable();

    let limit = request.limit as usize;
    let mut drafts = Vec::new();
    for &(Reverse(score), _, at) in unexpected.iter().take(limit) {
        let mut ranks = [None; 5];
        for (method, rank) in ranks.iter_mut().enumerate() {
            *rank = Some(rank_from_lowest(&scores, &ties, method, at));
        }
        let (question, evidence) = ask(work, set[at])?;
        drafts.push(Draft {
            question,
            evidence,
            score: score.value(),
            simplest: simplest(&ranks, None, limit)?,
            // A finding about the corpus, not a discovery (ADR-2276, point 8).
            novelty: None,
            ranks,
        });
    }
    Ok(Found {
        drafts,
        considered: set.len(),
        found: unexpected.len(),
    })
}

/// The question is about the relation declared first in the vocabulary. If there
/// are others, a note says so: they speak for the link.
fn ask(work: &Work<'_>, [p, q]: [PageIx; 2]) -> Result<(Question, Evidence), MakeError> {
    let corpus = &work.snapshot.corpus;
    let at = corpus
        .pairs
        .binary_search_by_key(&(p, q), |x| (x.a, x.b))
        .expect("every edge is a pair");
    let pair = &corpus.pairs[at];
    let mut relations = pair
        .relations
        .iter()
        .filter(|r| corpus.relations[r.relation].key != "same-as");
    let asked = relations.next().expect("an edge has such a relation");
    let (from, to) = ends_of(pair, *asked);
    let link = work.recorded(from, asked.relation, to)?;
    let question = Question::unexpected_link(
        link.from.clone(),
        link.to.clone(),
        Relation::named(link.relation.clone()),
    )?;
    let otherwise = relations.any(|r| r.relation != asked.relation);
    let evidence = Evidence {
        paths: vec![Path::new(vec![link])?],
        passages_for: work.entries(&work.statements(from, asked.relation, to)),
        passages_against: Vec::new(),
        counter: otherwise
            .then(|| work.note(CounterCode::LinkedOtherwise, &[from, to]))
            .into_iter()
            .collect(),
        disproof: vec![DisproofNote {
            code: DisproofCode::LinkIsSourced,
            pages: vec![work.name(from), work.name(to)],
        }],
    };
    Ok((question, evidence))
}
