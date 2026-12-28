//! The unit splitter (`PROTOCOL.md` section 3, *Unit* and *Removal block*).

use std::ops::Range;

use super::read::wikilinks;

/// Words after which a full stop ends no sentence.
const ABBREVIATED: [&str; 9] = ["e.g", "i.e", "etc", "vs", "cf", "al", "Fig", "No", "Dr"];

/// What kind of line a unit belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UnitKind {
    /// One to six `#` and a space.
    Heading,
    /// `-`, `*` or `+` and a space.
    Bullet,
    /// A line that starts with `|`.
    TableRow,
    /// A whole fenced block, its fence lines included.
    Code,
    /// Any other line.
    Prose,
}

/// A piece of a body in which names are looked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    /// Bytes of the body, without white space at the ends.
    pub range: Range<usize>,
    /// Number of its non-empty line, from 0. A fenced block counts as one line.
    pub line: usize,
    /// The kind of that line.
    pub kind: UnitKind,
    /// Number of its paragraph, from 0: the text in which a name may run from
    /// one unit into the next.
    pub paragraph: usize,
}

fn is_fence(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("```") || line.starts_with("~~~")
}

fn kind_of(line: &str) -> UnitKind {
    let line = line.trim();
    let after_hashes = line.trim_start_matches('#');
    let hashes = line.len() - after_hashes.len();
    let spaced = |rest: &str| rest.is_empty() || rest.starts_with(char::is_whitespace);
    if (1..=6).contains(&hashes) && spaced(after_hashes) {
        UnitKind::Heading
    } else if line.strip_prefix(['-', '*', '+']).is_some_and(spaced) {
        UnitKind::Bullet
    } else if line.starts_with('|') {
        UnitKind::TableRow
    } else {
        UnitKind::Prose
    }
}

/// Whether the text before a full stop ends in a lone letter, a number or one of
/// the listed abbreviations.
fn ends_no_sentence(before: &str) -> bool {
    let word = before
        .rsplit(char::is_whitespace)
        .next()
        .unwrap_or_default()
        .trim_start_matches(|c: char| !c.is_alphanumeric());
    let mut chars = word.chars();
    let lone_letter = chars.next().is_some_and(char::is_alphabetic) && chars.next().is_none();
    let number = word.contains(|c: char| c.is_ascii_digit())
        && word
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ','));
    lone_letter || number || ABBREVIATED.contains(&word)
}

/// Byte offsets at which a sentence of `line` ends, just after its mark.
fn sentence_ends(line: &str) -> Vec<usize> {
    let links = wikilinks(line);
    line.char_indices()
        .filter(|&(at, mark)| {
            let rest = &line[at + mark.len_utf8()..];
            let next = rest.trim_start();
            matches!(mark, '.' | '!' | '?')
                && next.len() < rest.len()
                && next.starts_with(|c: char| {
                    c.is_uppercase()
                        || c.is_ascii_digit()
                        || matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’' | '«' | '[')
                })
                && !links.iter().any(|(link, _)| link.contains(&at))
                && !ends_no_sentence(&line[..at])
        })
        .map(|(at, mark)| at + mark.len_utf8())
        .collect()
}

/// The range of `body[range]` without white space at its ends, if any is left.
fn trimmed(body: &str, range: Range<usize>) -> Option<Range<usize>> {
    let piece = &body[range.clone()];
    let start = range.start + piece.len() - piece.trim_start().len();
    let text = piece.trim();
    (!text.is_empty()).then(|| start..start + text.len())
}

/// Split a body into units (section 3).
///
/// Fences are opened and closed as the loader's wikilink scan does: any line
/// that starts with three backticks or tildes changes the state, and a fence
/// left open runs to the end of the body.
///
/// A line begins a new paragraph unless it and the line straight before it are
/// both [`UnitKind::Prose`]. A line of white space is a line too, so it ends a
/// paragraph.
#[must_use]
pub fn split_units(body: &str) -> Vec<Unit> {
    let mut units: Vec<Unit> = Vec::new();
    let mut line_number = 0;
    // The number of the last paragraph plus one, and whether the line straight
    // before is prose.
    let (mut paragraphs, mut after_prose) = (0, false);
    let mut fence: Option<usize> = None;
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let range = offset..offset + line.len();
        offset = range.end;
        if is_fence(line) {
            after_prose = false;
            if let Some(start) = fence.take() {
                paragraphs += 1;
                units.extend(trimmed(body, start..range.end).map(|range| Unit {
                    range,
                    line: line_number,
                    kind: UnitKind::Code,
                    paragraph: paragraphs - 1,
                }));
                line_number += 1;
            } else {
                fence = Some(range.start);
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        if line.trim().is_empty() {
            after_prose = false;
            continue;
        }
        let kind = kind_of(line);
        let goes_on = after_prose && kind == UnitKind::Prose;
        paragraphs += usize::from(!goes_on);
        after_prose = kind == UnitKind::Prose;
        let mut start = 0;
        for end in sentence_ends(line).into_iter().chain([line.len()]) {
            units.extend(
                trimmed(body, range.start + start..range.start + end).map(|range| Unit {
                    range,
                    line: line_number,
                    kind,
                    paragraph: paragraphs - 1,
                }),
            );
            start = end;
        }
        line_number += 1;
    }
    if let Some(start) = fence {
        units.extend(trimmed(body, start..body.len()).map(|range| Unit {
            range,
            line: line_number,
            kind: UnitKind::Code,
            paragraph: paragraphs,
        }));
    }
    units
}

/// The paragraphs of a body, each as its units.
pub fn paragraphs(units: &[Unit]) -> impl Iterator<Item = &[Unit]> {
    units.chunk_by(|a, b| a.paragraph == b.paragraph)
}

/// The unit that a removal block takes with its naming unit `at` (section 3):
/// the next one of the same line, or the first of the next non-empty line unless
/// that line is a heading, a bullet or a table row.
#[must_use]
pub fn following_unit(units: &[Unit], at: usize) -> Option<usize> {
    let next = units.get(at + 1)?;
    let same_line = next.line == units[at].line;
    let own_line = matches!(
        next.kind,
        UnitKind::Heading | UnitKind::Bullet | UnitKind::TableRow
    );
    (same_line || !own_line).then_some(at + 1)
}
