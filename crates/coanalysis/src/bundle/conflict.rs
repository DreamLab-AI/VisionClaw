//! (a) `conflicting-evidence`: two recorded statements that cannot both hold.
//!
//! **What is a conflict.** Only what follows from the names of the relations. A
//! *denial* is a recorded `disjoint-with` or `contrasts-with` between two pages
//! `A` and `B`. It is in conflict with the first of these that is recorded:
//!
//! 1. `A same-as B`;
//! 2. for `disjoint-with`, a chain of `is-a` from one of the two to the other, and
//!    for `contrasts-with` a single `is-a`; the shorter one, and of two equally
//!    long the one from the page that is first by name;
//! 3. for `disjoint-with` alone, a page with a chain of `is-a` to both: it would
//!    be of two kinds that share nothing. The one with the fewest steps in all is
//!    taken, then the first by name.
//!
//! Besides denials, `A is-a B` is in conflict with `B is-a A`.
//!
//! **What each rests on.** That `disjoint-with` cannot go with 1 to 3 is the
//! semantics of `owl:disjointWith`, with `same-as` read as "one and the same".
//! `contrasts-with` has no published semantics (ADR-2280, point 2): that it denies
//! a parent is the corpus's own rule, `RELATION_CONTRADICTION` of `vault
//! conflicts`, and that rule says nothing of a parent's parent, so neither does
//! this one; that it denies `same-as` was this module's reading, and the owner
//! confirmed it on 31 December 2026 (ADR-2275). `is-a` both ways would make the
//! two one class in OWL, which is consistent; the corpus's gate refuses it as
//! impossible (`SUBCLASS_CYCLE`).
//!
//! **What is left out.** The vocabulary cannot declare a relation asymmetric: OWL 2
//! EL has no such axiom and the loader refuses it (ADR-2126). So no other relation
//! recorded both ways, such as `part-of` or `requires`, is reported. Longer circles
//! of `is-a` are left to `vault conflicts`, duplicates and homonyms to the clean-up
//! of ADR-2278, and passages that disagree in words to people: nothing here reads
//! text.
//!
//! **Candidate set.** Every denial and every pair with an `is-a`, between public
//! pages with a server name of their own. A chain goes through such pages only.
//!
//! **Question.** The claim in dispute is the denial, or the `is-a` whose first page
//! comes first by name. The pages are those that record it. One claim gives one
//! question. The entries that record the claim are the passages for it, those that
//! record the other side the passages against it, and all of the links are paths.
//!
//! **Score and order.** Every conflict scores 1, since the rule is exact, so the
//! seeded tie orders them.
//!
//! **Simplest.** `vault-conflicts`, if that command names both pages of the claim in
//! one contradiction or circle. No simple method reads the name of a relation.
//!
//! **Limits.** A conflict says that the records disagree, not which is wrong. A
//! `contrasts-with` between a thing and its own kind may be meant as it stands.

use rayon::prelude::*;
use visionclaw_candidate::{
    CandidateError, Claim, CounterCode, DisproofCode, DisproofNote, Evidence, Path, Question,
    Relation,
};

use super::walk::{Along, Reached};
use super::{ends_of, method_ref, tie, Draft, Found, MakeError, Request, Work};
use crate::corpus::{PageIx, RelationIx};
use crate::inferred;

/// The relations that say that two pages are different things.
const DISJOINT: &str = "disjoint-with";
const CONTRAST: &str = "contrasts-with";
const SAME: &str = "same-as";
const PARENT: &str = "is-a";

/// `from` – `relation` – `to`, as pairs are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Link {
    from: PageIx,
    relation: RelationIx,
    to: PageIx,
}

/// A claim and the chains of links that cannot hold with it.
struct Conflict {
    claim: Link,
    against: Vec<Vec<Link>>,
}

/// The links of a chain through these pages.
fn chain(pages: &[PageIx], relation: RelationIx) -> Vec<Link> {
    let steps = pages.windows(2);
    steps
        .map(|step| Link {
            from: step[0],
            relation,
            to: step[1],
        })
        .collect()
}

struct Search<'w, 's> {
    work: &'w Work<'s>,
    /// `is-a`, if the vocabulary has it, and its links.
    parents: Option<(RelationIx, Along)>,
}

impl Search<'_, '_> {
    /// The other side of a denial between `a` and `b`, `a` first by name.
    fn against(&self, [a, b]: [PageIx; 2], is_disjoint: bool) -> Option<Vec<Vec<Link>>> {
        let corpus = &self.work.snapshot.corpus;
        let ends = (a.min(b), a.max(b));
        let at = corpus.pairs.binary_search_by_key(&ends, |x| (x.a, x.b));
        let pair = &corpus.pairs[at.ok()?];
        let same = pair
            .relations
            .iter()
            .find(|r| corpus.relations[r.relation].key == SAME);
        if let Some(r) = same {
            let (from, to) = ends_of(pair, *r);
            return Some(vec![vec![Link {
                from,
                relation: r.relation,
                to,
            }]]);
        }
        let (relation, along) = self.parents.as_ref()?;
        let shortest = [(a, b), (b, a)]
            .into_iter()
            .filter_map(|(from, to)| along.forward(from).path(to))
            .min_by_key(Vec::len);
        if let Some(pages) = shortest.filter(|pages| is_disjoint || pages.len() == 2) {
            return Some(vec![chain(&pages, *relation)]);
        }
        if !is_disjoint {
            return None;
        }
        let (below_a, below_b) = (along.backward(a), along.backward(b));
        let child = below_a
            .pages()
            .filter_map(|(page, steps)| Some((steps + below_b.distance(page)?, page)))
            .min_by_key(|&(steps, page)| (steps, &self.work.named[page].name))?
            .1;
        let to = |reached: &Reached| {
            let mut pages = reached.path(child)?;
            pages.reverse();
            Some(chain(&pages, *relation))
        };
        Some(vec![to(&below_a)?, to(&below_b)?])
    }
}

pub(super) fn find(work: &Work<'_>, request: &Request) -> Result<Found, MakeError> {
    let corpus = &work.snapshot.corpus;
    let parent = corpus.relations.iter().position(|r| r.key == PARENT);
    let search = Search {
        work,
        parents: parent.map(|relation| (relation, Along::new(work, relation, true))),
    };
    let mut denials = Vec::new();
    let mut conflicts = Vec::new();
    let mut considered = 0;
    for pair in &corpus.pairs {
        let (Some(a), Some(b)) = (&work.named[pair.a].name, &work.named[pair.b].name) else {
            continue;
        };
        let by_name = if a < b {
            [pair.a, pair.b]
        } else {
            [pair.b, pair.a]
        };
        // One group for each relation: one entry, or two if it runs both ways.
        for group in pair.relations.chunk_by(|x, y| x.relation == y.relation) {
            let relation = group[0].relation;
            let link = |[from, to]: [PageIx; 2]| Link { from, relation, to };
            let key = corpus.relations[relation].key.as_str();
            if key == DISJOINT || key == CONTRAST {
                considered += 1;
                let claim = link(ends_of(pair, group[0]).into());
                denials.push((claim, by_name, key == DISJOINT));
            } else if key == PARENT {
                considered += 1;
                if group.len() == 2 {
                    let [first, other] = by_name;
                    conflicts.push(Conflict {
                        claim: link(by_name),
                        against: vec![vec![link([other, first])]],
                    });
                }
            }
        }
    }
    conflicts.par_extend(
        denials
            .into_par_iter()
            .filter_map(|(claim, ends, is_disjoint)| {
                let against = search.against(ends, is_disjoint)?;
                Some(Conflict { claim, against })
            }),
    );

    let mut own = Vec::with_capacity(conflicts.len());
    for (at, conflict) in conflicts.iter().enumerate() {
        let (question, _) = ask(work, conflict)?;
        // By the whole question, as one pair can have two claims.
        let digest = question.digest().to_string();
        own.push((tie(request.seed, &digest, ""), digest, at));
    }
    own.sort_unstable();
    let known = inferred::conflicts(&work.snapshot.vault, &work.snapshot.vocabulary);
    let mut drafts = Vec::new();
    for (_, _, at) in own.into_iter().take(request.limit as usize) {
        let conflict = &conflicts[at];
        let ends = [conflict.claim.from, conflict.claim.to].map(|p| corpus.pages[p].id.as_str());
        let is_known = known
            .iter()
            .any(|pages| ends.iter().all(|&page| pages.contains(page)));
        let (question, evidence) = ask(work, conflict)?;
        drafts.push(Draft {
            question,
            evidence,
            score: 1.0,
            simplest: is_known
                .then(|| method_ref("vault-conflicts"))
                .transpose()?,
            // A finding about the corpus, not a discovery (ADR-2276, point 8).
            novelty: None,
            ranks: [None; 5],
        });
    }
    Ok(Found {
        drafts,
        considered,
        found: conflicts.len(),
    })
}

fn ask(work: &Work<'_>, conflict: &Conflict) -> Result<(Question, Evidence), CandidateError> {
    let claim = conflict.claim;
    let holders = work.statements(claim.from, claim.relation, claim.to);
    let link = work.recorded(claim.from, claim.relation, claim.to)?;
    let question = Question::conflicting_evidence(
        holders.iter().map(|s| work.name(s.holder)),
        Claim::Relation {
            subject: link.from.clone(),
            relation: Relation::named(link.relation.clone()),
            object: link.to.clone(),
        },
    )?;
    let mut paths = vec![Path::new(vec![link])?];
    for chain in &conflict.against {
        let links = chain.iter();
        let links = links.map(|l| work.recorded(l.from, l.relation, l.to));
        paths.push(Path::new(links.collect::<Result<_, _>>()?)?);
    }
    let others: Vec<_> = conflict
        .against
        .iter()
        .flatten()
        .flat_map(|l| work.statements(l.from, l.relation, l.to))
        .collect();
    let ends = [work.name(claim.from), work.name(claim.to)];
    // Two pages that rest on one source do not disagree independently.
    let sides = [holders.first(), others.first()].map(|s| s.map(|s| s.holder));
    let counter = match sides {
        [Some(p), Some(q)] if p != q && work.share_only_source(p, q) => {
            vec![work.note(CounterCode::OneSource, &[p, q])]
        }
        _ => Vec::new(),
    };
    let evidence = Evidence {
        paths,
        passages_for: work.entries(&holders),
        passages_against: work.entries(&others),
        counter,
        disproof: vec![DisproofNote {
            code: DisproofCode::BothCanHold,
            pages: ends.to_vec(),
        }],
    };
    Ok((question, evidence))
}
