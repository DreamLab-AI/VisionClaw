//! Markdown rendering of the public counts, generated from the same value as
//! the JSON so the two cannot differ.

use std::fmt::Write as _;

use serde_json::Value;

fn flatten(prefix: &str, value: &Value, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, v) in map {
                let name = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&name, v, out);
            }
        }
        Value::Object(_) => out.push((prefix.to_owned(), "none".into())),
        Value::String(s) => out.push((prefix.to_owned(), s.clone())),
        Value::Array(items) => {
            let list: Vec<String> = items.iter().map(Value::to_string).collect();
            out.push((prefix.to_owned(), list.join(", ")));
        }
        other => out.push((prefix.to_owned(), other.to_string())),
    }
}

/// One section per top-level key, each a two-column table.
#[must_use]
pub fn markdown(public: &Value) -> String {
    let mut text = String::from(
        "# Corpus census\n\nCounts only. This report describes one corpus snapshot and claims no discovery.\n",
    );
    for (section, value) in public.as_object().into_iter().flatten() {
        let mut rows = Vec::new();
        flatten("", value, &mut rows);
        let _ = write!(text, "\n## {section}\n\n| Figure | Value |\n|---|---|\n");
        for (name, v) in rows {
            let name = if name.is_empty() { section } else { &name };
            let _ = writeln!(text, "| {name} | {v} |");
        }
    }
    text
}
