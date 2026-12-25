//! Cutting links out of authored text by the page they lead to.
//!
//! One pass over the text, for every way a link can be written there: `[[Page]]` and `![[Page]]`,
//! `[text](Page.md)` and images, `[text][ref]` with `[ref]: Page.md`, `<Page.md>` and HTML
//! attributes, and bare `obsidian://` addresses. Who may see which page is the caller's judgement
//! ([`cut_links`]). Where it cannot be decided what a link leads to, the link goes. What is no link
//! stays: `m[i][j]`, `Vec<T>`, `[words][12]` without a definition.
//!
//! The work per byte is bounded: a target is read for at most [`MAX_TARGET`] bytes, and what lies
//! between two brackets is read once for each of them, not once for each pair around it.

use std::borrow::Cow;
use std::collections::HashMap;

use unicode_normalization::UnicodeNormalization;

/// Longest target that is read; no page name comes near it.
pub(super) const MAX_TARGET: usize = 2048;
/// How often a target is decoded before it counts as undecidable.
const MAX_ROUNDS: usize = 8;
/// How deep parentheses may nest in a target.
const MAX_PARENS: usize = 8;
/// Longest label of a reference link (CommonMark).
const MAX_LABEL: usize = 999;

/// `target` without percent-encoding, HTML entities and backslash escapes, however often they
/// were applied. `None` if that has no end or no meaning.
pub(super) fn decode(target: &str) -> Option<String> {
    let mut now = target.trim().to_string();
    for _ in 0..MAX_ROUNDS {
        let plain = unescape(&now)?;
        let bytes = urlencoding::decode_binary(plain.as_bytes()).into_owned();
        let next = String::from_utf8(bytes).ok()?;
        if next == now {
            return Some(now);
        }
        now = next;
    }
    None
}

/// Undo HTML entities and backslash escapes once. `None` for an entity that is not known here.
fn unescape(text: &str) -> Option<Cow<'_, str>> {
    if !text.contains(['&', '\\']) {
        return Some(text.into());
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['&', '\\']) {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if rest.as_bytes()[at] == b'\\' {
            match after.chars().next() {
                Some(c) if c.is_ascii_punctuation() || c.is_whitespace() => {
                    out.push(c);
                    rest = &after[c.len_utf8()..];
                }
                // A path in the Windows way.
                Some(_) => {
                    out.push('/');
                    rest = after;
                }
                None => rest = after,
            }
            continue;
        }
        let name = after.find(|c: char| !c.is_ascii_alphanumeric() && c != '#');
        match name.filter(|&end| end > 0 && after[end..].starts_with(';')) {
            Some(end) => {
                out.push(entity(&after[..end])?);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Some(out.into())
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        return char::from_u32(code.ok()?);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" | "Tab" | "NewLine" => ' ',
        "num" => '#',
        "quest" => '?',
        "percnt" => '%',
        "sol" => '/',
        "period" => '.',
        "lowbar" => '_',
        "hyphen" | "dash" | "ndash" | "mdash" => '-',
        "lpar" => '(',
        "rpar" => ')',
        _ => return None,
    })
}

/// One spelling for composed and decomposed letters, either case, and no invisible characters.
pub(super) fn same_letters(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let invisible = |c: &char| {
        matches!(
            c,
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}'
        )
    };
    let lower: String = text.nfkc().filter(|c| !invisible(c)).collect();
    // Lower case can come apart again.
    lower.to_lowercase().nfkc().collect()
}

/// Every run of blanks, `_` and dashes as one blank.
pub(super) fn same_blanks(text: &str) -> String {
    let blank = |c: char| c.is_whitespace() || matches!(c, '_' | '-' | '\u{2010}'..='\u{2015}');
    let mut out = String::with_capacity(text.len());
    for c in text.trim_matches(blank).chars() {
        if !blank(c) {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}

/// The first `max` bytes of `text`, or a little less.
fn head(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `text` without the links that lead to a page `judge` hides, their words included. `judge`
/// takes a target as it is written: `Some(true)` for a hidden page, `Some(false)` for anything
/// else, `None` if it cannot tell.
pub(super) fn cut_links(text: &str, judge: &dyn Fn(&str) -> Option<bool>) -> String {
    let written = has_brackets(text).then(|| cut_written_links(text, judge));
    cut_addresses(written.as_deref().unwrap_or(text), judge)
}

fn has_brackets(text: &str) -> bool {
    text.bytes().any(|b| matches!(b, b'[' | b'<'))
}

/// Whether `text` can hold a link at all. Most texts cannot, and are not looked at further.
pub(super) fn may_link(text: &str) -> bool {
    has_brackets(text)
        || text
            .match_indices("://")
            .any(|(at, _)| vault_scheme(text, at).is_some())
}

/// The vault scheme that ends at `at`.
fn vault_scheme(text: &str, at: usize) -> Option<&'static str> {
    VAULT_SCHEMES.into_iter().find(|scheme| {
        let word = at
            .checked_sub(scheme.len())
            .and_then(|from| text.get(from..at));
        word.is_some_and(|word| word.eq_ignore_ascii_case(scheme))
    })
}

/// The schemes of addresses that open a page or file of the vault.
pub(super) const VAULT_SCHEMES: [&str; 3] = ["obsidian", "logseq", "file"];

/// `text` without the bare addresses of hidden pages.
fn cut_addresses(text: &str, judge: &dyn Fn(&str) -> Option<bool>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, _) in text.match_indices("://") {
        let Some(scheme) = vault_scheme(text, at).filter(|s| at - s.len() >= done) else {
            continue;
        };
        let start = at - scheme.len();
        let ends = |c: char| c.is_whitespace() || "<>[]()\"'`".contains(c);
        let end = text[at..].find(ends).map_or(text.len(), |n| at + n);
        out.push_str(&text[done..start]);
        if judge(&text[start..end]) == Some(false) {
            out.push_str(&text[start..end]);
        }
        done = end;
    }
    out.push_str(&text[done..]);
    out
}

/// Whether a word ends right before `at`: then a bracket there is an index or a type, no link.
fn after_word(text: &str, at: usize) -> bool {
    let before = text[..at].chars().next_back();
    before.is_some_and(|c| c.is_alphanumeric() || c == '_')
}

fn cut_written_links(text: &str, judge: &dyn Fn(&str) -> Option<bool>) -> String {
    let definitions = definitions(text, judge);
    let mut index_end = None;
    let mut out = String::with_capacity(text.len());
    // The `[` still open, each with its place in the text and in `out`.
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut newest = 0;
    let mut at = 0;
    while let Some(next) = text[at..].find(['\\', '[', ']', '<']) {
        out.push_str(&text[at..at + next]);
        at += next;
        match text.as_bytes()[at] {
            b'\\' => {
                let escaped = text[at + 1..].chars().next().map_or(0, char::len_utf8);
                out.push_str(&text[at..at + 1 + escaped]);
                at += 1 + escaped;
            }
            b'[' => {
                open.push((at, out.len()));
                newest = at;
                out.push('[');
                at += 1;
            }
            b'<' => match cut_tag(&text[at..], after_word(text, at), judge) {
                Some(length) => at += length,
                None => {
                    out.push('<');
                    at += 1;
                }
            },
            _ => {
                let Some((start, mut keep)) = open.pop() else {
                    // The text of this link is a link itself, or its `[` is escaped.
                    match cut_target(&text[at + 1..], judge) {
                        Some(length) => at += 1 + length,
                        None => {
                            out.push(']');
                            at += 1;
                        }
                    }
                    continue;
                };
                let inner = &text[start + 1..at];
                let wiki = text[at + 1..].starts_with(']')
                    && open.last().is_some_and(|(outer, _)| outer + 1 == start);
                let mut end = at + 1;
                let mut gone = false;
                // `m[i][j]`: the second bracket belongs to the word as well.
                let index = !wiki && (after_word(text, start) || index_end == Some(start));
                if wiki {
                    keep = open.pop().map_or(keep, |(_, place)| place);
                    end += 1;
                    let target = &inner[..inner.find(['|', '[']).unwrap_or(inner.len())];
                    // No page has `[` in its name, so nobody can say what that would lead to.
                    gone = inner[target.len()..].starts_with('[') || judge(target) != Some(false);
                }
                let rest = &text[end..];
                if let Some(length) = cut_target(rest, judge) {
                    gone = true;
                    end += length;
                } else if rest.starts_with('(') {
                    // A link to something else.
                } else if let Some(label) = label(rest) {
                    let own = label.trim().is_empty();
                    let name = if own { inner } else { label };
                    let plain = newest == start;
                    let known = (!own || plain)
                        .then(|| definitions.get(&label_key(name)))
                        .flatten();
                    // Without a definition it is no link, but it can still name the page.
                    let names =
                        || judge(label) == Some(true) || (plain && judge(inner) == Some(true));
                    if known == Some(&true) || (known.is_none() && !wiki && !index && names()) {
                        gone = true;
                        end += label.len() + 2;
                    }
                } else if wiki {
                    // Nothing more to it.
                } else if rest.starts_with(':') {
                    let (hidden, length) = definition(&rest[1..], judge);
                    if hidden {
                        gone = true;
                        end += 1 + length;
                    }
                } else if newest == start && !inner.starts_with('^') {
                    // `[label]` alone, or plain words in brackets; `[x]` is a ticked box.
                    gone = definitions.get(&label_key(inner)) == Some(&true)
                        || (!index
                            && !matches!(inner.trim(), "x" | "X")
                            && judge(inner) == Some(true));
                }
                if gone {
                    out.truncate(keep);
                    // An embed or image goes with its `!`.
                    if out.ends_with('!') {
                        out.pop();
                    }
                } else {
                    out.push_str(&text[at..at + 1 + usize::from(wiki)]);
                    end = at + 1 + usize::from(wiki);
                    if index {
                        index_end = Some(end);
                    }
                }
                at = end;
            }
        }
    }
    out.push_str(&text[at..]);
    out
}

/// The length of a `(target)` that is to be cut, if `rest` starts with one.
fn cut_target(rest: &str, judge: &dyn Fn(&str) -> Option<bool>) -> Option<usize> {
    let inside = rest.strip_prefix('(')?;
    if let Some(end) = target_end(inside) {
        return (judge(target_of(&inside[..end])) != Some(false)).then_some(end + 2);
    }
    // It has no end that was found: what stands before the next bracket or line end is judged.
    let line = head(inside, MAX_TARGET);
    let line = &line[..line.find(['[', ']', '\n']).unwrap_or(line.len())];
    let word = line.split_whitespace().next().unwrap_or("");
    let file = line
        .to_ascii_lowercase()
        .find(".md")
        .map_or("", |end| &line[..end]);
    let hidden = line.trim_start().starts_with('<')
        || [line, target_of(line), word, file]
            .iter()
            .any(|t| judge(t) == Some(true));
    hidden.then_some(line.len() + 1)
}

/// Where the `>` is that ends a `<target>`, which has no `<` inside.
fn bracketed_end(bracketed: &str) -> Option<usize> {
    let end = bracketed.find(['<', '>'])?;
    bracketed[end..].starts_with('>').then_some(end)
}

/// Where the `)` is that ends a target.
fn target_end(inside: &str) -> Option<usize> {
    let window = head(inside, MAX_TARGET);
    let mut from = 0;
    if let Some(bracketed) = window.trim_start().strip_prefix('<') {
        from = window.len() - bracketed.len() + bracketed_end(bracketed)?;
    }
    let mut depth = 0;
    let mut blank = false;
    let mut chars = window[from..].char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            // A title: brackets in it do not count.
            '"' | '\'' if blank => {
                let after = from + i + 1;
                if let Some(end) = window[after..].find(c) {
                    from = after + end + 1;
                    chars = window[from..].char_indices();
                }
            }
            '(' if depth == MAX_PARENS => return None,
            '(' => depth += 1,
            ')' if depth == 0 => return Some(from + i),
            ')' => depth -= 1,
            _ => {}
        }
        blank = c.is_whitespace();
    }
    None
}

/// The target in `(target "title")` or `(<target> "title")`.
fn target_of(inside: &str) -> &str {
    let inside = inside.trim();
    if let Some(bracketed) = inside.strip_prefix('<') {
        return &bracketed[..bracketed.find('>').unwrap_or(bracketed.len())];
    }
    let title = [" \"", " '", "\t\"", "\n\""]
        .iter()
        .filter_map(|quote| inside.find(quote))
        .min();
    &inside[..title.unwrap_or(inside.len())]
}

/// The `label` of `[label]`, if `rest` starts with one that can be a reference.
fn label(rest: &str) -> Option<&str> {
    let inside = head(rest.strip_prefix('[')?, MAX_LABEL);
    let end = inside.find(['[', ']'])?;
    (inside[end..].starts_with(']') && !inside.starts_with('^')).then_some(&inside[..end])
}

fn label_key(label: &str) -> String {
    same_blanks(&same_letters(head(label, MAX_LABEL)))
}

/// Whether the page behind each `[label]: target` is hidden. The lines of a paragraph may have
/// been joined, so a definition can stand anywhere.
fn definitions(text: &str, judge: &dyn Fn(&str) -> Option<bool>) -> HashMap<String, bool> {
    let mut found = HashMap::new();
    for (at, _) in text.match_indices("]:") {
        let before = &text[..at];
        let Some(start) = before.rfind(['[', ']']) else {
            continue;
        };
        if before[start..].starts_with('[') {
            let (hidden, _) = definition(&text[at + 2..], judge);
            *found.entry(label_key(&before[start + 1..])).or_default() |= hidden;
        }
    }
    found
}

/// Whether the target at the start of `rest` is hidden, and how long it is with its title.
fn definition(rest: &str, judge: &dyn Fn(&str) -> Option<bool>) -> (bool, usize) {
    let window = head(rest, MAX_TARGET);
    let body = window.trim_start();
    let blanks = window.len() - body.len();
    let line = &body[..body.find(['[', ']', '\n']).unwrap_or(body.len())];
    let word = match body.strip_prefix('<').and_then(bracketed_end) {
        Some(end) => &body[..end + 2],
        None => &line[..line.find(char::is_whitespace).unwrap_or(line.len())],
    };
    let verdict = judge(target_of(word));
    if verdict.is_none() && !word.starts_with('<') && judge(target_of(line)).is_none() {
        // The word may be the first of a longer name.
        return (true, blanks + line.len());
    }
    if verdict != Some(false) {
        let after = &body[word.len()..];
        let quoted = after.trim_start();
        let title = quoted
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))
            .and_then(|quote| quoted[1..].find(quote))
            .map_or(0, |end| after.len() - quoted.len() + end + 2);
        return (true, blanks + word.len() + title);
    }
    (judge(target_of(line)) == Some(true), blanks + line.len())
}

/// The length of what is to be cut if `rest` starts with a tag or `<target>` that leads to a
/// hidden page: for `<a …>` all up to its end tag. Right after a word (`typed`) it can only be a tag.
fn cut_tag(rest: &str, typed: bool, judge: &dyn Fn(&str) -> Option<bool>) -> Option<usize> {
    let window = head(&rest[1..], MAX_TARGET);
    if !window.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | '/' | '%' | '&')) {
        return None;
    }
    let mut quote = None;
    let end = window.char_indices().find(|&(_, c)| match quote {
        Some(q) => {
            if c == q {
                quote = None;
            }
            false
        }
        None if c == '"' || c == '\'' => {
            quote = Some(c);
            false
        }
        None => c == '<' || c == '>',
    });
    let Some((end, '>')) = end else {
        // Not a whole tag. If it was to lead somewhere, nobody can say where.
        let part = window[..end.map_or(window.len(), |(end, _)| end)].to_ascii_lowercase();
        if !(part.contains("href") || part.contains("src")) {
            return None;
        }
        let after = 1 + part.len();
        let close = rest[after..].find(['>', '<']);
        return Some(close.map_or(rest.len(), |n| {
            after + n + usize::from(rest[after + n..].starts_with('>'))
        }));
    };
    let inside = &window[..end];
    let end = end + 2;
    if !leads_to_hidden(inside, judge) {
        return (!typed && judge(inside) == Some(true)).then_some(end);
    }
    let name = inside.split(|c: char| !c.is_ascii_alphanumeric()).next();
    if !name.is_some_and(|name| name.eq_ignore_ascii_case("a")) {
        return Some(end);
    }
    // Without an end tag the link goes on to the end.
    let close = rest.as_bytes()[end..]
        .windows(4)
        .position(|w| w[..3].eq_ignore_ascii_case(b"</a") && !w[3].is_ascii_alphanumeric());
    Some(close.map_or(rest.len(), |n| {
        let close = end + n;
        rest[close..]
            .find('>')
            .map_or(rest.len(), |n| close + n + 1)
    }))
}

/// The attributes that hold an address; also `data-…-path` and the like.
fn holds_address(name: &str) -> bool {
    let last = name.rsplit([':', '-']).next().unwrap_or(name);
    let known = ["href", "src", "srcset", "cite", "poster", "action", "data"];
    known.contains(&last)
        || (name.starts_with("data-")
            && ["path", "page", "file", "link", "wikilink"].contains(&last))
}

/// Whether an address in the tag `inside` leads to a hidden page.
fn leads_to_hidden(inside: &str, judge: &dyn Fn(&str) -> Option<bool>) -> bool {
    let mut rest = inside;
    while let Some(equals) = rest.find('=') {
        let name = rest[..equals].split_whitespace().last().unwrap_or("");
        let name = name.to_ascii_lowercase();
        let value = rest[equals + 1..].trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (value, after) = match quote {
            Some(quote) => value[1..].split_once(quote).unwrap_or((&value[1..], "")),
            None => value.split_once(char::is_whitespace).unwrap_or((value, "")),
        };
        rest = after;
        if !holds_address(&name) {
            continue;
        }
        // Typographic quotes do not hold a value together.
        let broken =
            value.starts_with(['\u{201c}', '\u{201d}', '\u{201e}', '\u{2018}', '\u{2019}']);
        if broken || judge(value) != Some(false) {
            return true;
        }
        let several = name.ends_with("srcset")
            && value
                .split([',', ' '])
                .any(|part| judge(part) == Some(true));
        if several {
            return true;
        }
    }
    false
}
