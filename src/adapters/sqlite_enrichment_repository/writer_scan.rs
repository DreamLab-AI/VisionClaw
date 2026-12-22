//! The single-writer rule of the case tables, enforced by scanning the
//! repository's sources, as whole statements
//! and in every language used here.
//!
//! No source outside `lifecycle.rs` may insert into, update, delete from or
//! replace into the case, decision, supersession, supersession-inbox or
//! transition tables, nor create a trigger or view over them. The scan:
//!
//! * covers `src/`, `tests/`, `scripts/`, `crates/` and `migrations/`, in
//!   Rust, Python, SQL, shell and JavaScript/TypeScript sources (an
//!   earlier version read only `*.rs` under `src/` and `tests/`, so the probe in
//!   `scripts/activation/adr-2110-check.py` wrote the live tables unseen);
//! * matches whole statements, not lines: whitespace (newlines included),
//!   Rust `\` line continuations and adjacent string-literal joins are
//!   normalised first, so a verb on one line and its table on the next is
//!   still seen;
//! * recognises schema-qualified (`main.enrichment_proposals`) and quoted
//!   (`"…"`, `` `…` ``, `[…]`) table names.

use std::path::{Path, PathBuf};

/// The tables only `lifecycle.rs` writes.
const CASE_TABLES: [&str; 5] = [
    "enrichment_proposals",
    "enrichment_decisions",
    "enrichment_supersessions",
    "enrichment_supersession_inbox",
    "enrichment_case_transitions",
];

const SCANNED_EXTENSIONS: [&str; 9] = ["rs", "py", "sql", "sh", "js", "ts", "mjs", "cjs", "bash"];
const SKIPPED_DIRECTORIES: [&str; 5] = ["target", "node_modules", ".git", "dist", "ptx"];

fn statement_pattern() -> regex::Regex {
    let tables = CASE_TABLES.join("|");
    // An optional schema qualifier, then the table, either possibly quoted.
    let name = r#"(?:["`\[]?\w+["`\]]?\s*\.\s*)?["`\[]?"#;
    regex::Regex::new(&format!(
        r"(?i)\b(?:insert(?:\s+or\s+\w+)?\s+into|replace\s+into|update(?:\s+or\s+\w+)?|delete\s+from|create\s+(?:temp\w*\s+)?(?:trigger|view)\b[^;]*?\b(?:on|from|join))\s+{name}(?:{tables})\b"
    ))
    .expect("the scan pattern compiles")
}

/// Normalise source text so a statement split over lines or literals reads
/// as one: `\`-newline continuations removed, adjacent string literals
/// joined (`"a" "b"`, `"a" + "b"`, `'a' 'b'`), every run of whitespace one
/// space. Returns the normalised text and, for each of its bytes, the line
/// of the original it came from.
fn normalise(text: &str) -> (String, Vec<usize>) {
    let joins = regex::Regex::new(r#"\\\r?\n|"\s*\+?\s*"|'\s*\+?\s*'"#).unwrap();
    let mut out = String::with_capacity(text.len());
    let mut lines = Vec::with_capacity(text.len());
    let mut line = 1usize;
    let mut last = 0usize;
    let push = |s: &str, out: &mut String, lines: &mut Vec<usize>, line: &mut usize| {
        let mut space = out.ends_with(' ');
        for c in s.chars() {
            if c.is_whitespace() {
                if c == '\n' {
                    *line += 1;
                }
                if !space {
                    out.push(' ');
                    lines.push(*line);
                    space = true;
                }
            } else {
                out.push(c);
                lines.extend(std::iter::repeat(*line).take(c.len_utf8()));
                space = false;
            }
        }
    };
    for m in joins.find_iter(text) {
        push(&text[last..m.start()], &mut out, &mut lines, &mut line);
        line += text[m.start()..m.end()].matches('\n').count();
        last = m.end();
    }
    push(&text[last..], &mut out, &mut lines, &mut line);
    (out, lines)
}

/// Every write to a case table in `text`: `(line, statement excerpt)`.
fn writes_in(text: &str) -> Vec<(usize, String)> {
    let (flat, lines) = normalise(text);
    statement_pattern()
        .find_iter(&flat)
        .map(|m| {
            let end = flat[m.end()..]
                .find(';')
                .map_or(flat.len(), |i| m.end() + i)
                .min(m.end() + 80);
            (
                lines.get(m.start()).copied().unwrap_or(0),
                flat[m.start()..end].to_string(),
            )
        })
        .collect()
}

fn sources(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack: Vec<PathBuf> = ["src", "tests", "scripts", "crates", "migrations"]
        .iter()
        .map(|d| root.join(d))
        .collect();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !SKIPPED_DIRECTORIES.contains(&name.as_str()) {
                    stack.push(p);
                }
            } else if p
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| SCANNED_EXTENSIONS.contains(&x))
            {
                found.push(p);
            }
        }
    }
    found
}

/// The single writer: no source outside the lifecycle module writes the
/// case tables (this file holds the pattern's own test samples).
#[test]
fn no_source_outside_the_lifecycle_module_writes_the_case_tables() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let allowed = [
        root.join("src/adapters/sqlite_enrichment_repository/lifecycle.rs"),
        root.join("src/adapters/sqlite_enrichment_repository/writer_scan.rs"),
    ];
    let files = sources(root);
    assert!(
        files.iter().any(|p| p.starts_with(root.join("scripts")))
            && files.iter().any(|p| p.starts_with(root.join("crates"))),
        "the scan no longer reaches scripts/ and crates/"
    );
    let mut offenders = Vec::new();
    for p in files.iter().filter(|p| !allowed.contains(p)) {
        let Ok(text) = std::fs::read_to_string(p) else {
            continue;
        };
        for (line, stmt) in writes_in(&text) {
            offenders.push(format!(
                "{}:{line}: {stmt}",
                p.strip_prefix(root).unwrap_or(p).display()
            ));
        }
    }
    assert!(
        offenders.is_empty(),
        "writes to the case tables outside the state machine:\n{}",
        offenders.join("\n")
    );
}

/// The pattern sees what the line-by-line scan before it missed, and
/// nothing that only reads or names a table.
#[test]
fn the_scan_matches_whole_statements_qualified_and_quoted_names_and_triggers() {
    let caught = [
        "c.execute(\"UPDATE\n        enrichment_proposals SET status = 'x'\")",
        "tx.execute(\"DELETE \\\n   FROM enrichment_decisions WHERE 1\")",
        "con.execute(\"INSERT INTO \" \"enrichment_proposals (case_id) VALUES (?)\")",
        "sql = 'INSERT INTO ' + 'enrichment_case_transitions VALUES (1)'",
        "UPDATE main.enrichment_supersessions SET effect = 'x';",
        "DELETE FROM \"enrichment_supersession_inbox\";",
        "INSERT OR REPLACE INTO `enrichment_decisions` VALUES (1);",
        "REPLACE INTO [enrichment_proposals] VALUES (1);",
        "update or ignore \"main\".\"enrichment_proposals\" set status = 1",
        "CREATE TRIGGER t AFTER INSERT ON enrichment_decisions BEGIN SELECT 1; END;",
        "CREATE TEMP VIEW v AS SELECT * FROM enrichment_proposals;",
    ];
    for sample in caught {
        assert_eq!(writes_in(sample).len(), 1, "missed: {sample}");
    }
    let ignored = [
        "SELECT status FROM enrichment_proposals WHERE case_id = ?1",
        "INSERT OR IGNORE INTO schema_migrations (id) VALUES ('0003_enrichment_proposals');",
        "CREATE TABLE IF NOT EXISTS enrichment_proposals (case_id TEXT PRIMARY KEY);",
        "ALTER TABLE enrichment_decisions ADD COLUMN forum_forward TEXT",
        "UPDATE acsp_decision_cursor SET event_id = ?1",
        "// the lifecycle module updates the enrichment_proposals rows",
    ];
    for sample in ignored {
        assert!(writes_in(sample).is_empty(), "false positive: {sample}");
    }
    // The line reported is where the statement starts.
    assert_eq!(
        writes_in("a\nb\nUPDATE\nenrichment_proposals SET x = 1")[0].0,
        3
    );
}
