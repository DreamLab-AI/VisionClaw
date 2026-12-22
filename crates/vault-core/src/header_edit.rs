//! Edits of a page's header as text: the `status` value and the end of the
//! `verified` list, and nothing else.
//!
//! What a human signs is a diff of the page's bytes, so what `vault apply`
//! writes must be those bytes. Re-rendering a header through a YAML writer
//! changes values the diff never showed (`1.10` becomes `1.1`, `0x1F` becomes
//! `31`, comments, quoting, anchors and line endings are lost), so this module
//! never renders a page. It finds the one place to edit through
//! `ontomark-parse`'s source spans, replaces or inserts text there, and then
//! proves the result before returning it: every other header entry has the
//! same source text and value, in the same order, and the body is the same
//! bytes.
//!
//! A header that cannot be edited that way is refused with [`EditRefused`],
//! which says why: no header at all, YAML `ontomark-parse` does not patch
//! (anchors, aliases, tags, several documents) or cannot read (duplicate
//! keys), a `status` that is not a one-line value, a `verified` that is not a
//! block list.
//!
//! One spelling every YAML reader takes and `ontomark-parse` does not is read
//! here all the same ([`document`]): a tab between a key's colon and its value.
//! The tab stays in the page.
//!
//! ```
//! use vault_core::header_edit::{append_verified, set_status};
//! use vault_core::okf::{Actor, Stamp, Status};
//!
//! let page = "---\nversion: 1.10 # keep\r\nstatus: 'draft' # why\n---\nbody\n";
//! let stable = set_status(page, Status::Stable).unwrap();
//! assert_eq!(stable, page.replace("draft", "stable"));
//!
//! let by: Actor = "process:vault/1.0".parse().unwrap();
//! let page = "---\ncode: 0x1F\n---\nbody\n";
//! let stamped = append_verified(page, &[Stamp::new(by, "2026-12-20T10:00:00Z")]).unwrap();
//! assert_eq!(
//!     stamped,
//!     "---\ncode: 0x1F\nverified:\n- by: process:vault/1.0\n  at: 2026-12-20T10:00:00Z\n---\nbody\n"
//! );
//! ```

use indexmap::IndexMap;
use ontomark_parse::{
    emit_entry, BlockStyle, Document, Entry, Frontmatter, FrontmatterState, Patch, Value,
};

use crate::okf::{Stamp, Status};

/// Why a header cannot be edited as text. The message is a clause that
/// completes "the page's header cannot be edited without changing more than
/// was signed: ...".
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct EditRefused(pub String);

fn refuse<T>(why: impl Into<String>) -> Result<T, EditRefused> {
    Err(EditRefused(why.into()))
}

/// `text` parsed, with a tab after a key's colon read as the space it stands
/// for when that is all that keeps the header from being read. Every span in
/// the result indexes `text` too, and every value is the one the page has.
#[must_use]
pub fn document(text: &str) -> Document {
    let doc = Document::parse(text);
    spaced(&doc).map_or(doc, Document::parse)
}

/// `doc`'s source with the tabs after its keys' colons as spaces, when `doc`
/// is unreadable, the result is not, and both say the same.
fn spaced(doc: &Document) -> Option<String> {
    let fm = doc.frontmatter()?;
    if !matches!(fm.state, FrontmatterState::Malformed(_)) {
        return None;
    }
    let source = doc.source();
    let header = fm.content.slice(source);
    let mut out = String::with_capacity(header.len());
    for line in header.split_inclusive('\n') {
        let colon = line
            .match_indices(':')
            .map(|(i, _)| i + 1)
            .find(|&i| line[i..].starts_with([' ', '\t']));
        let (key, rest) = line.split_at(colon.unwrap_or(line.len()));
        let value = rest.trim_start_matches([' ', '\t']);
        out.push_str(key);
        out.extend(std::iter::repeat_n(' ', rest.len() - value.len()));
        out.push_str(value);
    }
    let read = |yaml: &str| serde_yaml::from_str::<serde_yaml::Value>(yaml).ok();
    if out == header || read(header).is_none() || read(header) != read(&out) {
        return None;
    }
    let text = format!(
        "{}{out}{}",
        &source[..fm.content.start],
        &source[fm.content.end..]
    );
    Document::parse(text.as_str())
        .frontmatter()
        .is_some_and(Frontmatter::is_parsed)
        .then_some(text)
}

/// `edited` came from `read` ([`document`]'s source for `text`, the same
/// length) by one replacement: make that replacement in `text` itself.
fn carry_over(text: &str, read: &str, edited: String) -> String {
    if text == read {
        return edited;
    }
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| -> usize {
        a.zip(b)
            .take_while(|(x, y)| x == y)
            .map(|(x, _)| x.len_utf8())
            .sum()
    };
    let head = same(&mut read.chars(), &mut edited.chars());
    let tail = same(
        &mut read[head..].chars().rev(),
        &mut edited[head..].chars().rev(),
    );
    format!(
        "{}{}{}",
        &text[..head],
        &edited[head..edited.len() - tail],
        &text[text.len() - tail..]
    )
}

/// The parsed header, when its bytes can be edited in place.
fn header(doc: &Document) -> Result<&Frontmatter, EditRefused> {
    let Some(fm) = doc.frontmatter() else {
        let first = doc.source().trim_start_matches('\u{feff}').lines().next();
        return refuse(match first {
            Some(l) if l != "---" && l.trim_end() == "---" => {
                "the opening `---` has a space or tab after it, so every reader of the vault takes the page to have \
                 no header; remove it first"
            }
            _ => "the page has no header (`---` block) to hold `status` and `verified`",
        });
    };
    match &fm.state {
        FrontmatterState::Parsed => Ok(fm),
        FrontmatterState::Unsupported(why) => refuse(format!(
            "the header uses YAML that cannot be edited in place ({why}); write it out plainly first"
        )),
        FrontmatterState::Malformed(why) => refuse(format!("the header is not readable YAML ({why})")),
    }
}

/// `text` with its `status` set to `status`: the value alone is replaced
/// (quotes and a trailing comment stay), or a `status:` line is added at the
/// end of the header when there is none. Unchanged when it is already so.
///
/// # Errors
/// [`EditRefused`] when that cannot be done without touching anything else.
pub fn set_status(text: &str, status: Status) -> Result<String, EditRefused> {
    let doc = document(text);
    status_set(&doc, status).map(|edited| carry_over(text, doc.source(), edited))
}

fn status_set(doc: &Document, status: Status) -> Result<String, EditRefused> {
    let text = doc.source();
    let fm = header(doc)?;
    let wanted = Value::string(status.as_str());
    let edited = match fm.get("status") {
        Some(entry) if entry.value == wanted => return Ok(text.to_owned()),
        Some(entry) => {
            let (start, end) = value_token(text, entry)?;
            let gap = if text[..start].ends_with(':') {
                " "
            } else {
                ""
            };
            format!("{}{gap}{}{}", &text[..start], status.as_str(), &text[end..])
        }
        None => insert_entry(doc, "status", wanted.clone())?,
    };
    prove(doc, &edited, "status", &wanted)?;
    Ok(edited)
}

/// The byte range of the value of an entry whose value is on its own line,
/// inside any quotes; empty, directly after the colon, when there is none.
fn value_token(text: &str, entry: &Entry) -> Result<(usize, usize), EditRefused> {
    let odd = || {
        EditRefused(format!(
            "`{}` is not written as one plain value on one line",
            entry.key
        ))
    };
    // Only comments and blank lines may follow the value's own line.
    let (line, rest) = entry
        .raw(text)
        .split_once('\n')
        .unwrap_or((entry.raw(text), ""));
    if rest
        .lines()
        .any(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
    {
        return Err(odd());
    }
    let line_end = entry.span.start + line.len();
    let after_key = &text[entry.key_span.end..line_end];
    let colon = after_key
        .find(':')
        .filter(|i| after_key[..*i].trim().is_empty())
        .ok_or_else(odd)?;
    let at = entry.key_span.end + colon + 1;
    let rest = &text[at..line_end];
    let value = rest.trim_start_matches([' ', '\t']);
    let start = at + (rest.len() - value.len());
    if value.trim().is_empty() || value.starts_with('#') {
        return Ok((at, at));
    }
    if let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let len = value[1..].find(quote).ok_or_else(odd)?;
        return Ok((start + 1, start + 1 + len));
    }
    let end = value
        .find(" #")
        .or_else(|| value.find("\t#"))
        .unwrap_or(value.len());
    Ok((start, start + value[..end].trim_end().len()))
}

/// `text` with `stamps` added at the end of its `verified` list, in the
/// list's own indentation; the stamps already there keep their bytes. A
/// `verified` list is added at the end of the header when there is none.
///
/// # Errors
/// [`EditRefused`] when that cannot be done without touching anything else,
/// such as a `verified` written as a flow list or as a single mapping.
pub fn append_verified(text: &str, stamps: &[Stamp]) -> Result<String, EditRefused> {
    if stamps.is_empty() {
        return Ok(text.to_owned());
    }
    let doc = document(text);
    verified_with(&doc, stamps).map(|edited| carry_over(text, doc.source(), edited))
}

fn verified_with(doc: &Document, stamps: &[Stamp]) -> Result<String, EditRefused> {
    let text = doc.source();
    let fm = header(doc)?;
    let added: Vec<Value> = stamps.iter().map(stamp_value).collect::<Result<_, _>>()?;
    let Some(entry) = fm.get("verified") else {
        let wanted = Value::Seq(added);
        let edited = insert_entry(doc, "verified", wanted.clone())?;
        prove(doc, &edited, "verified", &wanted)?;
        return Ok(edited);
    };
    let (edited, wanted) = match &entry.value {
        Value::Seq(old) if !old.is_empty() => {
            let indent = item_indent(text, entry)?;
            let at = entry.span.end;
            let items = items_text(&added, &indent, fm.style.crlf)?;
            let wanted = old.iter().cloned().chain(added).collect();
            (
                format!("{}{items}{}", &text[..at], &text[at..]),
                Value::Seq(wanted),
            )
        }
        // Empty: the items go under the key, whose comments stay.
        Value::Null | Value::Seq(_) => {
            let (_, end) = value_token(text, entry)?;
            let colon = text[..end].rfind(':').map_or(end, |i| i + 1);
            let below = text[end..].find('\n').map_or(text.len(), |i| end + i + 1);
            let items = items_text(&added, "", fm.style.crlf)?;
            (
                format!(
                    "{}{}{items}{}",
                    &text[..colon],
                    &text[end..below],
                    &text[below..]
                ),
                Value::Seq(added),
            )
        }
        _ => {
            return refuse("`verified` is not a list; write it as a block list (`- by: ...`) first")
        }
    };
    prove(doc, &edited, "verified", &wanted)?;
    Ok(edited)
}

/// Whether a governed apply could write `text`: its `status` can be set to
/// `status` and a stamp added to its `verified`. `vault propose` asks before a
/// human is asked to sign a change that could then not be written.
///
/// # Errors
/// [`EditRefused`], as the apply would give it.
pub fn check_editable(text: &str, status: Status) -> Result<(), EditRefused> {
    let sample = Stamp::new(
        crate::okf::Actor::Did("0".repeat(64)),
        "2000-01-01T00:00:00Z",
    );
    append_verified(&set_status(text, status)?, &[sample]).map(drop)
}

/// The spaces before `-` in a block list; a flow list is refused.
fn item_indent(text: &str, entry: &Entry) -> Result<String, EditRefused> {
    let flow = || {
        EditRefused(
            "`verified` is not a block list; write one stamp per `- by: ...` item first".to_owned(),
        )
    };
    let first = entry.items.first().ok_or_else(flow)?;
    let start = text[..first.start].rfind('\n').map_or(0, |i| i + 1);
    let line = text[start..entry.span.end]
        .lines()
        .next()
        .unwrap_or_default();
    let item = line.trim_start_matches(' ');
    if start <= entry.key_span.start || !(item == "-" || item.starts_with("- ")) {
        return Err(flow());
    }
    let indent = &line[..line.len() - item.len()];
    Ok(indent.to_owned())
}

/// `values` as block-list items, one item after another, written by
/// `ontomark-parse`'s emitter (which proves each reads back as itself).
fn items_text(values: &[Value], indent: &str, crlf: bool) -> Result<String, EditRefused> {
    let block = emit_entry(
        "verified",
        &Value::Seq(values.to_vec()),
        &BlockStyle::default(),
    )
    .map_err(|e| EditRefused(e.to_string()))?;
    let items = block.strip_prefix("verified:\n").unwrap_or(&block);
    let eol = if crlf { "\r\n" } else { "\n" };
    Ok(items.lines().map(|l| format!("{indent}{l}{eol}")).collect())
}

/// `doc` with a new entry at the end of its header.
fn insert_entry(doc: &Document, key: &str, value: Value) -> Result<String, EditRefused> {
    doc.apply(&Patch::new(doc.digest()).set(key, value))
        .map(|a| a.document.into_source())
        .map_err(|e| EditRefused(e.to_string()))
}

fn stamp_value(stamp: &Stamp) -> Result<Value, EditRefused> {
    let mut map = IndexMap::new();
    map.insert("by".to_owned(), Value::string(stamp.by.as_string()));
    map.insert("at".to_owned(), Value::string(stamp.at.clone()));
    for (key, value) in &stamp.extensions {
        let Some(value) = value.as_str() else {
            return refuse(format!("the stamp's `{key}` is not text"));
        };
        map.insert(key.clone(), Value::string(value));
    }
    Ok(Value::Map(map))
}

/// Prove that `edited` is `before` with `key` holding `wanted` and nothing
/// else changed: the fences, the body, and every other entry's text.
fn prove(before: &Document, edited: &str, key: &str, wanted: &Value) -> Result<(), EditRefused> {
    let failed = |what: &str| EditRefused(format!("editing `{key}` in place would {what}"));
    let after = Document::parse(edited);
    let (old, new) = (header(before)?, header(&after)?);
    if after.value(key) != Some(wanted) {
        return Err(failed("not give it the intended value"));
    }
    if before.body() != after.body()
        || old.open_fence.slice(before.source()) != new.open_fence.slice(edited)
        || old.close_fence.slice(before.source()) != new.close_fence.slice(edited)
    {
        return Err(failed("change the body"));
    }
    let others = |fm: &Frontmatter, src: &str| -> Vec<(String, Value)> {
        fm.entries
            .iter()
            .filter(|e| e.key != key)
            .map(|e| (e.raw(src).to_owned(), e.value.clone()))
            .collect()
    };
    let gaps =
        |fm: &Frontmatter, src: &str| -> String { fm.gaps.iter().map(|g| g.slice(src)).collect() };
    if others(old, before.source()) != others(new, edited)
        || gaps(old, before.source()) != gaps(new, edited)
    {
        return Err(failed("change another part of the header"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp() -> Stamp {
        Stamp::new("process:vault/1.0".parse().unwrap(), "2026-12-20T10:00:00Z")
    }

    const ITEM: &str = "- by: process:vault/1.0\n  at: 2026-12-20T10:00:00Z\n";

    #[test]
    fn a_status_changes_only_its_value() {
        for (before, after) in [
            ("status: draft", "status: stable"),
            ("status:   draft   # why", "status:   stable   # why"),
            ("status: \"draft\"  ", "status: \"stable\"  "),
            ("'status' : 'draft'", "'status' : 'stable'"),
            ("status:", "status: stable"),
            ("status: # none", "status: stable # none"),
            ("status: ~", "status: stable"),
            ("status: in review", "status: stable"),
            ("status: draft\n  # why", "status: stable\n  # why"),
        ] {
            for eol in ["\n", "\r\n"] {
                let page = |s: &str| {
                    format!("---{eol}v: 1.10{eol}{s}{eol}# c{eol}w: 0x1F{eol}---{eol}body{eol}")
                };
                assert_eq!(
                    set_status(&page(before), Status::Stable).unwrap(),
                    page(after),
                    "{before:?}"
                );
            }
        }
        let bare = "---\nv: 1.10\n---\nbody";
        assert_eq!(
            set_status(bare, Status::Deprecated).unwrap(),
            "---\nv: 1.10\nstatus: deprecated\n---\nbody"
        );
        let same = "---\nstatus: stable # x\n---\n";
        assert_eq!(set_status(same, Status::Stable).unwrap(), same);
    }

    #[test]
    fn a_stamp_is_added_after_the_stamps_already_there() {
        let old = "---\nverified:\n  # first\n  - by: human:x   # c\n    at: 2026-01-01\n# after\nv: 1.10\n---\nbody\n";
        let indented = ITEM.replace("- by", "  - by").replace("  at", "    at");
        assert_eq!(
            append_verified(old, &[stamp()]).unwrap(),
            old.replace("at: 2026-01-01\n", &format!("at: 2026-01-01\n{indented}"))
        );
        let flush = "---\r\nverified:\r\n- by: human:x\r\n  at: 2026-01-01\r\n---\r\n";
        assert_eq!(
            append_verified(flush, &[stamp()]).unwrap(),
            format!(
                "---\r\nverified:\r\n- by: human:x\r\n  at: 2026-01-01\r\n{}---\r\n",
                ITEM.replace('\n', "\r\n")
            )
        );
        for (empty, key) in [
            ("verified:\n", "verified:\n"),
            ("verified: []\n", "verified:\n"),
            ("verified: null\n", "verified:\n"),
            ("verified: [ ] # none yet\n", "verified: # none yet\n"),
        ] {
            let page = format!("---\nv: 1.10\n{empty}  # a note\nw: 0x1F\n---\n");
            let expected = page.replace(empty, &format!("{key}{ITEM}"));
            assert_eq!(append_verified(&page, &[stamp()]).unwrap(), expected);
        }
    }

    /// A tab after a key's colon stays where it is; a tab inside a value is
    /// never taken for one.
    #[test]
    fn a_tab_after_a_colon_is_read_and_kept() {
        for (before, after) in [
            (
                "a:\t1.10\nstatus: draft\nb: x\n",
                "a:\t1.10\nstatus: stable\nb: x\n",
            ),
            (
                "a: 1\nstatus:\tdraft\nb: \t'é'\n",
                "a: 1\nstatus:\tstable\nb: \t'é'\n",
            ),
            (
                "a:\t1\nc: |\n  k:\tv\n",
                "a:\t1\nc: |\n  k:\tv\nstatus: stable\n",
            ),
        ] {
            let page = |h: &str| format!("---\n{h}---\nbody:\tx\n");
            let yaml: Result<serde_yaml::Value, _> = serde_yaml::from_str(before);
            assert!(
                yaml.is_ok(),
                "the vault's loader reads {before:?}: {yaml:?}"
            );
            match set_status(&page(before), Status::Stable) {
                Ok(edited) => {
                    assert_eq!(edited, page(after));
                    let stamped = append_verified(&edited, &[stamp()]).unwrap();
                    assert_eq!(stamped, page(&format!("{after}verified:\n{ITEM}")));
                }
                // A block scalar whose text would read otherwise.
                Err(e) => assert!(before.contains("|"), "{before:?}: {e}"),
            }
        }
    }

    #[test]
    fn a_header_that_cannot_be_edited_in_place_is_refused_with_a_reason() {
        for (page, says) in [
            ("no header\n", "no header"),
            ("--- \nstatus: draft\n---\n", "after it"),
            ("---\na: &x 1\nb: *x\nstatus: draft\n---\n", "anchor"),
            ("---\nstatus: draft\nstatus: draft\n---\n", "duplicate"),
            ("---\nstatus: >\n  draft\n---\n", "one line"),
            ("---\nstatus: draft\n  still\n---\n", "one line"),
        ] {
            let why = set_status(page, Status::Stable).unwrap_err().to_string();
            assert!(why.contains(says), "{page:?}: {why}");
        }
        for page in [
            "---\nverified: [{by: human:x, at: '2026'}]\n---\n",
            "---\nverified:\n  by: human:x\n  at: '2026'\n---\n",
        ] {
            let why = append_verified(page, &[stamp()]).unwrap_err().to_string();
            assert!(why.contains("list"), "{page:?}: {why}");
        }
    }
}
