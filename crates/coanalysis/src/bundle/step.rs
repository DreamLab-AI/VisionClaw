//! (b) `missing-step`: a recorded link of a relation that chains, and a page that
//! may lie between its ends.
//!
//! **Relations.** Those that the vocabulary declares transitive, and their
//! inverses. For any other, such as `part-of` where it is not declared so, nothing
//! that the crate can read says that a step may lie between.
//!
//! **Candidate set.** For such a relation `R`, a *half* is two pages `X` and `Y`
//! with a page that makes them two thirds of a triangle: `A R C` is recorded, and
//! either `A R B`, so that the half is `B`, `C`, or `B R C`, so that it is `A`,
//! `B`. The set has the halves for which all three pages are public with a server
//! name of their own, the text of `X` names `Y`, and the third page is neither a
//! domain root, which nearly all pages of a domain lead to, nor one with an
//! equivalent. Of several third pages the first by name is taken, so that one half
//! gives one question.
//!
//! **Rule.** `B` may be a missing step between `A` and `C` if the half `X R Y` is
//! not recorded, but its first page names its last, and:
//!
//! 1. no chain of recorded links of `R` leads from `X` to `Y`, since the step would
//!    be recorded then, nor from `Y` to `X`, since the order would be the other way;
//! 2. no other relation is recorded between them either, since that link would
//!    explain the name in the text, or deny the step;
//! 3. exclusions 1 to 3 of `PROTOCOL.md` section 4.3 do not hold for `X` and `Y`
//!    (equivalents, domain roots, nested names).
//!
//! If each names the other, both orders are asked, as nothing tells which holds.
//!
//! **Score and order.** The number of units of `X` that name `Y`, highest first,
//! then the seeded tie.
//!
//! **Simplest.** The first simple method that puts the half among its first `K` of
//! those the rule finds. The novelty is `D2` if exclusion 5 derives a link of the
//! half, and unset otherwise.
//!
//! **Limits.** Only steps are found of which one half is recorded and the other is
//! named in a text. A step that is linked with the page beyond it by a looser
//! relation, such as `related-to`, is missed. That a page names another says
//! nothing about how they are related, so siblings that mention each other are
//! asked about too. A question
//! without a proposed page is never made: no exact rule says that a step is
//! missing while none is known.

use std::collections::BTreeMap;

use rayon::prelude::*;
use visionclaw_candidate::{
    DisproofCode, DisproofNote, Evidence, Novelty, Path, Question, Relation, RelationName,
    SYMMETRIC_RELATIONS,
};

use super::walk::Along;
use super::{ranks_of, simplest, Draft, Found, MakeError, Request, Work};
use crate::corpus::{PageIx, RelationIx};
use crate::eligible::Rule;

/// A half `x R y` that is not recorded, and the two that are.
struct Half {
    relation: RelationIx,
    x: PageIx,
    y: PageIx,
    /// The page that both have a link with.
    third: PageIx,
    /// The ends `A` and `C`, and `B`.
    ends: [PageIx; 2],
    step: PageIx,
}

/// The relations that chain, written as pairs write them.
fn chaining(work: &Work<'_>) -> Vec<RelationIx> {
    let corpus = &work.snapshot.corpus;
    let is_transitive = |relation: RelationIx| {
        let key = corpus.relations[relation].key.as_str();
        let declared = work.snapshot.vocabulary.relations.get(key);
        declared.is_some_and(vault_core::vocabulary::RelationDef::is_transitive)
    };
    (0..corpus.relations.len())
        .filter(|&r| {
            let relation = &corpus.relations[r];
            // Of two inverses, pairs are written with the one declared first.
            relation.inverse.is_none_or(|inverse| inverse >= r)
                && !SYMMETRIC_RELATIONS.contains(&relation.key.as_str())
                && (is_transitive(r) || relation.inverse.is_some_and(is_transitive))
        })
        .collect()
}

/// How many units of the text of `x` name `y`.
fn namings(work: &Work<'_>, x: PageIx, y: PageIx) -> usize {
    work.texts.page(x).naming(y).len()
}

/// The candidate set for one relation.
fn halves(work: &Work<'_>, relation: RelationIx, along: &Along) -> Vec<Half> {
    let is_named = |p: &PageIx| work.named[*p].name.is_some();
    let mut halves: BTreeMap<(PageIx, PageIx), Half> = BTreeMap::new();
    let thirds = (0..work.named.len()).filter(|p| is_named(p) && !work.ground.page_excluded(*p));
    for third in thirds {
        for (pages, is_first) in [(along.next(third), true), (along.previous(third), false)] {
            let pages: Vec<PageIx> = pages.iter().copied().filter(is_named).collect();
            for &x in &pages {
                for &y in &pages {
                    if x == y || namings(work, x, y) == 0 {
                        continue;
                    }
                    let (ends, step) = if is_first {
                        ([third, y], x)
                    } else {
                        ([x, third], y)
                    };
                    let half = Half {
                        relation,
                        x,
                        y,
                        third,
                        ends,
                        step,
                    };
                    let known = halves.get(&(x, y));
                    if known.is_none_or(|k| work.named[third].name < work.named[k.third].name) {
                        halves.insert((x, y), half);
                    }
                }
            }
        }
    }
    halves.into_values().collect()
}

pub(super) fn find(work: &Work<'_>, request: &Request) -> Result<Found, MakeError> {
    let mut considered = 0;
    let mut missing: Vec<Half> = Vec::new();
    for relation in chaining(work) {
        // Also through pages that may not be named: a chain is a chain.
        let along = Along::new(work, relation, false);
        let halves = halves(work, relation, &along);
        considered += halves.len();
        missing.par_extend(halves.into_par_iter().filter(|half| {
            let (x, y) = (half.x, half.y);
            work.ground.excluded_by_name(x, y).is_none()
                && !work.ground.graph().linked(x, y)
                && !along.forward(x).has(y)
                && !along.forward(y).has(x)
        }));
    }

    let pairs: Vec<[PageIx; 2]> = missing.iter().map(|half| [half.x, half.y]).collect();
    let scores = work.scores(&pairs)?;
    let ties = work.ties(request.seed, &pairs);
    let mut own: Vec<_> = (0..missing.len())
        .map(|at| {
            let named = namings(work, missing[at].x, missing[at].y);
            (std::cmp::Reverse(named), ties[at], at)
        })
        .collect();
    own.sort_unstable();
    let limit = request.limit as usize;
    let chosen: Vec<usize> = own.iter().take(limit).map(|&(_, _, at)| at).collect();
    let ranks = ranks_of(&scores, &ties, &chosen);
    let mut drafts = Vec::with_capacity(chosen.len());
    for (&at, ranks) in chosen.iter().zip(ranks) {
        let half = &missing[at];
        let (question, evidence) = ask(work, half)?;
        let derivable = work
            .ground
            .derivations()
            .derivable(half.x, half.y, &[], Rule::Registered);
        drafts.push(Draft {
            question,
            evidence,
            score: namings(work, half.x, half.y) as f64,
            simplest: simplest(&ranks, None, limit)?,
            novelty: derivable.then_some(Novelty::D2),
            ranks,
        });
    }
    Ok(Found {
        drafts,
        considered,
        found: missing.len(),
    })
}

fn ask(work: &Work<'_>, half: &Half) -> Result<(Question, Evidence), MakeError> {
    let (x, y, relation) = (half.x, half.y, half.relation);
    let [a, c] = half.ends;
    let key = work.snapshot.corpus.relations[relation].key.as_str();
    let question = Question::missing_step(
        work.name(a),
        Some(work.name(half.step)),
        work.name(c),
        Relation::named(RelationName::new(key)?),
    )?;
    let recorded = if half.step == x {
        (a, half.step)
    } else {
        (half.step, c)
    };
    let mut paths = Vec::with_capacity(2);
    for (from, to) in [(a, c), recorded] {
        paths.push(Path::new(vec![work.recorded(from, relation, to)?])?);
    }
    let evidence = Evidence {
        paths,
        passages_for: [(x, y), (y, x)]
            .into_iter()
            .filter_map(|(from, to)| work.passage(from, to))
            .collect(),
        passages_against: Vec::new(),
        counter: work.against(x, y, &work.shared(x, y)),
        disproof: vec![DisproofNote {
            code: DisproofCode::LinkIsDirect,
            pages: vec![work.name(a), work.name(c)],
        }],
    };
    Ok((question, evidence))
}
