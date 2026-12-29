//! Where a page records a link: the entry in its frontmatter.

use vault_core::Wikilink;
use visionclaw_candidate::{PassageRef, SYMMETRIC_RELATIONS};

use super::Work;
use crate::corpus::{PageIx, RelationIx};
use crate::eligible::Key;

/// One frontmatter entry: the page `holder` has a link to `target` under `key`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Statement {
    pub(super) holder: PageIx,
    key: RelationIx,
    target: PageIx,
}

impl Work<'_> {
    /// Every page that records `from` – `relation` – `to`, as it is, by the
    /// inverse relation, or from the other end if it has no direction. `relation`
    /// is the one that a pair is written with, of the two inverses.
    pub(super) fn statements(
        &self,
        from: PageIx,
        relation: RelationIx,
        to: PageIx,
    ) -> Vec<Statement> {
        let of = &self.snapshot.corpus.relations[relation];
        let turned = SYMMETRIC_RELATIONS
            .contains(&of.key.as_str())
            .then_some(relation);
        [
            Some((from, relation, to)),
            of.inverse.map(|inverse| (to, inverse, from)),
            turned.map(|same| (to, same, from)),
        ]
        .into_iter()
        .flatten()
        .filter(|&(holder, key, target)| {
            let keys = self.ground.keys(holder, target);
            keys.contains(&Key::Relation(key))
        })
        .map(|(holder, key, target)| Statement {
            holder,
            key,
            target,
        })
        .collect()
    }

    /// The bytes of an entry, from its key to the end of its link, so that they
    /// say which relation it is. Links listed before it under the same key are in
    /// between.
    ///
    /// `None` if the entry is not written as the corpus writes it: the key at the
    /// start of a line and the link plain, without an escape.
    pub(super) fn entry(&self, statement: Statement) -> Option<PassageRef> {
        let corpus = &self.snapshot.corpus;
        let page = &self.named[statement.holder];
        let key = corpus.relations[statement.key].key.as_str();
        let is_target = |link: &Wikilink| {
            let target = corpus.resolver.resolve(&link.target, link.alias.as_deref());
            target.page() == Some(statement.target)
        };
        let header = &page.source[..page.body_at?];
        let mut block = None;
        let mut next = 0;
        for line in header.split_inclusive('\n') {
            let here = next;
            next += line.len();
            if line.trim_start().starts_with('#') {
                continue;
            }
            let opens = |c: char| c.is_alphanumeric() || matches!(c, '"' | '\'');
            if line.starts_with(opens) || line.starts_with("---") {
                let rest = line.strip_prefix(key);
                let is_key = rest.is_some_and(|rest| rest.trim_start().starts_with(':'));
                block = is_key.then_some(here);
            }
            let Some(start) = block else { continue };
            let mut from = 0;
            while let Some(open) = line[from..].find("[[").map(|at| from + at) {
                let Some(end) = line[open..].find("]]").map(|at| open + at + 2) else {
                    break;
                };
                if Wikilink::parse(&line[open..end]).is_some_and(|link| is_target(&link)) {
                    return self.excerpt(statement.holder, start..here + end);
                }
                from = end;
            }
        }
        None
    }

    /// The entries of these statements, those left out that cannot be located.
    pub(super) fn entries(&self, statements: &[Statement]) -> Vec<PassageRef> {
        let entries = statements.iter();
        entries.filter_map(|&s| self.entry(s)).collect()
    }
}
