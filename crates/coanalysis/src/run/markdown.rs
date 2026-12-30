//! The public report as Markdown, from the same value as the JSON.

use std::collections::BTreeMap;
use std::fmt::{Display, Write as _};

use super::public::{LeakReport, SampleReport};
use super::{Count, Outcome, Public};
use crate::footing;
use crate::leaks::GapPlant;
use crate::linksonly::{Against, Shuffled};
use crate::scores::{Estimate, Meaning, Results, Subset};
use crate::shuffle::Mixing;
use crate::stats::{AgainstShuffle, Interval, Recovery};

/// The protocol, for the limits of its section 8.
const PROTOCOL: &str = include_str!("../../PROTOCOL-debian.md");

/// Section 8 as registered, without its heading.
fn limits() -> &'static str {
    let after = PROTOCOL.split_once("\n## 8. Limits and exposure\n");
    let section = after.and_then(|(_, rest)| rest.split_once("\n## "));
    section.map_or("", |(limits, _)| limits.trim())
}

/// A figure to four decimals. Labels are decided on unrounded ends.
fn figure(x: f64) -> String {
    let text = format!("{x:.4}");
    if text == "-0.0000" {
        "0.0000".into()
    } else {
        text
    }
}

fn interval(i: &Interval) -> String {
    format!("[{}, {}]", figure(i.lower), figure(i.upper))
}

fn estimate(e: &Estimate) -> String {
    format!("{} {}", figure(e.value), interval(&e.interval))
}

fn maybe(e: Option<&Estimate>) -> String {
    e.map_or_else(|| "–".to_owned(), estimate)
}

fn yes(passed: bool) -> &'static str {
    if passed {
        "yes"
    } else {
        "**no**"
    }
}

fn table(out: &mut String, head: &[&str], rows: impl IntoIterator<Item = Vec<String>>) {
    let _ = writeln!(out, "\n| {} |", head.join(" | "));
    let _ = writeln!(out, "|{}", "---|".repeat(head.len()));
    for row in rows {
        let _ = writeln!(out, "| {} |", row.join(" | "));
    }
}

fn counts<K: Display>(out: &mut String, what: &str, counts: &BTreeMap<K, Count>) {
    if counts.is_empty() {
        let _ = writeln!(out, "\n{what}: none.");
        return;
    }
    let rows = counts
        .iter()
        .map(|(k, c)| vec![k.to_string(), c.to_string()]);
    table(out, &[what, "Count"], rows);
}

fn recovery(label: Recovery) -> &'static str {
    match label {
        Recovery::Recovers => "recovers",
        Recovery::Fails => "fails",
        Recovery::Undecided => "undecided",
    }
}

fn against(label: Option<AgainstShuffle>) -> &'static str {
    match label {
        None => "–",
        Some(AgainstShuffle::Exceeds) => "exceeds what the shuffle keeps",
        Some(AgainstShuffle::ExceedsByLessThanUseful) => "exceeds, but by less than useful",
        Some(AgainstShuffle::Vanishes) => "**vanishes**",
        Some(AgainstShuffle::NotShown) => "not shown",
    }
}

fn sample(out: &mut String, s: &SampleReport) {
    out.push_str("\n## Sample (sections 4 and 5)\n");
    let rows = [
        ("Pages", s.pages),
        ("Linked pairs", s.linked_pairs),
        ("Eligible linked pairs", s.eligible),
        ("Matched", s.matched),
        ("Tried and unmatched", s.unmatched),
        ("Reserved, never tried", s.reserved),
        ("Items on the page with most", s.most_items_on_a_page),
        (
            "Matched linked pairs derivable by the wide rule",
            s.flagged[0],
        ),
        ("Unlinked pairs derivable by the wide rule", s.flagged[1]),
        ("Domain roots that are no public page", s.roots_not_found),
    ];
    table(
        out,
        &["Figure", "Count"],
        rows.map(|(what, count)| vec![what.into(), count.to_string()]),
    );
    counts(out, "Linked pairs excluded, by first reason", &s.excluded);
    counts(out, "Rejected draws, by reason", &s.rejected_draws);
    let _ = writeln!(out, "\nMost draws a matched pair took: {}.", s.most_draws);
    out.push_str("\nA pair counts once under each of its relations.\n");
    let rows = s.relations.iter().map(|(key, [all, eligible, matched])| {
        let unmatched = s
            .unmatched_by_relation
            .get(key)
            .copied()
            .unwrap_or_default();
        let shown = [all, eligible, matched, &unmatched].map(ToString::to_string);
        [vec![key.clone()], shown.to_vec()].concat()
    });
    table(
        out,
        &["Relation", "All linked", "Eligible", "Matched", "Unmatched"],
        rows,
    );
    let ends = "Ends of unmatched pairs, by";
    counts(
        out,
        &format!("{ends} domain (1 has the most pages)"),
        &s.unmatched_by_domain,
    );
    counts(
        out,
        &format!("{ends} removal blocks"),
        &s.unmatched_by_blocks,
    );
    counts(
        out,
        &format!("{ends} floor(log2 degree)"),
        &s.unmatched_by_degree_band,
    );
}

fn leaks(out: &mut String, l: &LeakReport) {
    out.push_str("\n## Leak checks (section 7)\n");
    let gap = &l.gap_classifier;
    let names = &l.name_search;
    let hits: Vec<String> = names.hits.iter().map(|(k, c)| format!("{k} {c}")).collect();
    let gap_result = match (&gap.auc, &gap.error) {
        (Some(auc), _) => format!(
            "AUC {}, 95%; the upper end must be below {}",
            estimate(auc),
            gap.limit
        ),
        (None, error) => format!("no result: {}", error.as_deref().unwrap_or("unknown")),
    };
    table(
        out,
        &["Check", "Result", "Passed"],
        [
            vec![
                "7.1 exact balance".into(),
                format!(
                    "{} mismatches in {} matched pairs",
                    l.balance.mismatches, l.balance.pairs
                ),
                yes(l.balance.passes).into(),
            ],
            vec![
                "7.2 gap classifier".into(),
                gap_result,
                yes(gap.passes).into(),
            ],
            vec![
                "7.3 remaining names".into(),
                format!(
                    "hits: {}; items that NM still finds: {}",
                    hits.join(", "),
                    names.still_naming
                ),
                yes(names.passes).into(),
            ],
        ],
    );
    let _ = writeln!(
        out,
        "\nLower-case and mixed-case forms of names matched with case: {} (counted, no failure). \
         Pages whose title has a plural that section 3 does not count as the name: {}.",
        names.other_case, names.plurals_not_undone
    );
    out.push_str("\nPlants by item (7.4), over all seeds:\n");
    let rows = l.plants_by_item.iter().map(|p| {
        let [planted, caught] = p.counts;
        let must = match (p.must, planted == Count::default()) {
            (true, false) => "every one",
            (true, true) => "none could be planted",
            (false, _) => "reported: a known blind spot",
        };
        vec![
            p.plant.clone(),
            p.wanted.to_string(),
            planted.to_string(),
            caught.to_string(),
            must.into(),
        ]
    });
    table(
        out,
        &[
            "Plant",
            "Items asked for",
            "Planted",
            "Caught",
            "Must be caught",
        ],
        rows,
    );
    out.push_str("\nPlants in the gaps (7.4):\n");
    let range = |r: Option<[f64; 2]>| {
        r.map_or_else(
            || "–".into(),
            |[low, high]| format!("{} to {}", figure(low), figure(high)),
        )
    };
    let rows = l.plants_in_gaps.iter().map(|p| {
        vec![
            p.plant.name().into(),
            format!("{}%", p.percent),
            p.real_percent.map_or_else(
                || Count::new(p.planted).to_string(),
                |real| format!("{} ({real:.1}%)", Count::new(p.planted)),
            ),
            range(p.auc),
            range(p.upper),
            format!("{} of {}", p.caught, p.seeds),
            match (p.plant, p.percent) {
                (GapPlant::Number, _) => "reported: 7.1 decides",
                (_, 20 | 40) => "in 19 of 20 seeds",
                _ => "reported",
            }
            .into(),
        ]
    });
    table(
        out,
        &[
            "Plant",
            "Strength",
            "Planted",
            "AUC over seeds",
            "Upper end over seeds",
            "Caught",
            "Must be caught",
        ],
        rows,
    );
    out.push_str(
        "\n*Place* and *words* decide on the synthetic vault, not on the registered collection \
         (`PROTOCOL-debian.md` section 4 (8)).\n",
    );
    if !l.failures.is_empty() {
        let names: Vec<String> = l.failures.iter().map(|f| format!("{f:?}")).collect();
        let _ = writeln!(out, "\n**Failed:** {}.", names.join(", "));
    }
}

fn subset_cells(subset: Option<&Subset>) -> Vec<String> {
    let gains = ["SN", "KW", "TS", "EM"].map(|m| maybe(subset.and_then(|s| s.gain.get(m))));
    let nl = maybe(subset.and_then(|s| s.auc.get("NL")));
    [vec![nl], gains.to_vec()].concat()
}

fn results(out: &mut String, report: &Public, r: &Results, trace: bool) {
    let _ = writeln!(
        out,
        "\n## Q1: hidden links\n\nIntervals at 99%; δ = {}. Ends are not rounded \
         before they are compared.",
        report.delta
    );
    let rows = r.primary.iter().map(|p| {
        let mut marks = Vec::new();
        if p.leftover_wording {
            marks.push("may rest on leftover wording");
        }
        if p.templates {
            marks.push("may rest on templates");
        }
        if trace && p.method == "SN" {
            marks.push("a trace of how the corpus was made");
        }
        if r.tool_dependent.contains(&p.method) {
            marks.push("tool-dependent");
        }
        vec![
            p.method.into(),
            figure(p.auc),
            estimate(&p.gain),
            estimate(&p.above_chance),
            format!("**{}**", recovery(p.label)),
            maybe(p.gain_no_text_lost.as_ref()),
            maybe(p.gain_no_templates.as_ref()),
            if marks.is_empty() {
                "none".into()
            } else {
                marks.join("; ")
            },
        ]
    });
    table(
        out,
        &[
            "Method",
            "A",
            "Gain over NL",
            "A − 0.5",
            "Label",
            "Gain, no text lost",
            "Gain, no templates",
            "Marks",
        ],
        rows,
    );
    let _ = writeln!(
        out,
        "\nLeft as *recovers* or *undecided* after the marks: {}.",
        if r.left(trace).is_empty() {
            "none".into()
        } else {
            r.left(trace).join(", ")
        }
    );
    let (over, label) = &r.meaning_over_text;
    let _ = writeln!(
        out,
        "\n**Embeddings against text similarity,** A of EM − A of TS, 99%: {}: **{}**.",
        estimate(over),
        match label {
            Meaning::UsefullyBetter => "usefully better",
            Meaning::Better => "better",
            Meaning::Worse => "worse",
            Meaning::NoClearDifference => "no clear difference",
        }
    );
    let _ = writeln!(
        out,
        "\nNM scored 0 for every item after hiding, as it must, and has no recovery result. \
         Replicates drawn again: {}.",
        r.redrawn
    );

    out.push_str("\n## Secondary results\n\nNo decision rests on these. Intervals at 95%.\n");
    let row = |(m, e): (&&str, &Estimate)| vec![(*m).to_owned(), estimate(e)];
    table(out, &["Method", "A at L3"], r.auc.iter().map(row));
    let rows = r.between.iter();
    let rows = rows.map(|(m, over, e)| vec![format!("{m} − {over}"), estimate(e)]);
    table(out, &["Gain between methods", "Value"], rows);

    out.push_str("\n### Subsets\n\nNo results are given for fewer than 5 matches.\n");
    let rows = report.subsets.iter().map(|s| {
        let head = vec![s.subset.clone(), s.matches.to_string()];
        [head, subset_cells(s.results.as_ref())].concat()
    });
    table(
        out,
        &[
            "Subset", "Matches", "A of NL", "Gain SN", "Gain KW", "Gain TS", "Gain EM",
        ],
        rows,
    );

    out.push_str("\n### Part of the text left out\n");
    let rows = r.partly.iter().map(|p| {
        let head = vec![p.without.to_owned()];
        let over = vec![estimate(&p.meaning_over_text)];
        [head, subset_cells(Some(&p.results)), over].concat()
    });
    table(
        out,
        &[
            "Without",
            "A of NL",
            "Gain SN",
            "Gain KW",
            "Gain TS",
            "Gain EM",
            "EM − TS",
        ],
        rows,
    );

    out.push_str("\n### Levels of leak control (section 7.5)\n\nOnly L3 decides anything.\n");
    let rows = ["NL", "SN", "NM", "KW", "TS", "EM"].map(|m| {
        let levels = r.levels.iter().map(|level| maybe(level.get(m)));
        let last = r
            .auc
            .get(m)
            .map_or_else(|| "0 for every item".to_owned(), estimate);
        std::iter::once(m.to_owned())
            .chain(levels)
            .chain([last])
            .collect()
    });
    table(out, &["Method", "L0", "L1", "L2", "L3"], rows);

    out.push_str(
        "\n### Top of the list (section 10)\n\nShare of linked pairs in the top K. Half the pool \
         is linked, so 0.5 is chance and these are not discovery rates.\n",
    );
    let rows = r.top.iter().map(|t| {
        let few = || "<5 pairs".to_owned();
        let others = [50, 200, 500].map(|k| {
            let share = t.others.get(&k);
            share.map_or("–".into(), |x| x.map_or_else(few, figure))
        });
        let share = t.share.as_ref().map_or_else(few, estimate);
        let head = vec![t.method.into(), share, maybe(t.gain.as_ref())];
        [head, others.to_vec()].concat()
    });
    table(
        out,
        &[
            "Method",
            "K = 100",
            "Gain over NL",
            "K = 50",
            "K = 200",
            "K = 500",
        ],
        rows,
    );

    out.push_str(
        "\n### Whole tools held out (section 11)\n\nThe ten largest tools of at least 100 pages, most pages first. \
         Under 500 matches a tool has no part in the mark.\n",
    );
    let rows = r.held_out.iter().zip(1..).map(|(tool, n)| {
        let gains = ["SN", "KW", "TS", "EM"].map(|m| maybe(tool.gain.get(m)));
        let head = vec![
            n.to_string(),
            tool.pages.to_string(),
            tool.matches.to_string(),
        ];
        [head, gains.to_vec()].concat()
    });
    table(
        out,
        &[
            "Tool", "Pages", "Matches", "Gain SN", "Gain KW", "Gain TS", "Gain EM",
        ],
        rows,
    );
}

fn prerequisites(out: &mut String, r: &footing::Report) {
    let label = match r.label {
        footing::Label::Holds => "holds",
        footing::Label::DoesNotHold => "does not hold",
        footing::Label::Undecided => "undecided",
    };
    let _ = writeln!(
        out,
        "\n## Q2: unnamed prerequisites\n\n**Label: {label}.** {} distinct hidden packages. The interval \
         used is the wider span of two bootstraps, 95%.",
        r.hidden_packages
    );
    let share = |x: f64| format!("{:.1}%", 100.0 * x);
    let rows = std::iter::once(&r.main)
        .chain(&r.controls)
        .chain([&r.fewer_candidates])
        .map(|c| {
            let mut row = vec![c.what.to_owned(), c.cases.to_string()];
            row.extend(footing::METHODS.map(|m| share(c.first_three[m])));
            row.push(estimate(&c.difference));
            row.push(share(c.first["footing"]));
            row.push(share(c.first_ten["footing"]));
            row
        });
    table(
        out,
        &[
            "Left out",
            "Cases",
            "Shared neighbours",
            "Most needed",
            "Most needed in the section",
            "Footing",
            "Footing − best simple",
            "Footing, first place",
            "Footing, first ten",
        ],
        rows,
    );
    let rows = std::iter::once(&r.main)
        .chain(&r.controls)
        .chain([&r.fewer_candidates]);
    let rows = rows.map(|c| {
        vec![
            c.what.to_owned(),
            interval(&c.by_case),
            interval(&c.by_package),
        ]
    });
    table(
        out,
        &["Left out", "Resampling cases", "Resampling hidden packages"],
        rows,
    );
}

fn shuffles(out: &mut String, s: &Shuffled) {
    out.push_str("\n## Shuffles (section 8)\n");
    table(
        out,
        &["Shuffle", "Class", "Kept exactly, besides whole records"],
        [
            ["S1", "One class", "Each page's number of neighbours"],
            [
                "S2",
                "Domain",
                "Each page's number of neighbours in each domain",
            ],
            [
                "S3",
                "Tool",
                "Each page's number of neighbours stamped by each tool",
            ],
            ["S4", "Domain and tool", "Both jointly; descriptive"],
        ]
        .map(|row| row.map(str::to_owned).to_vec()),
    );
    out.push_str("\nNot kept: each page's count per relation.\n\nMixing, means over chains:\n");
    let rows = s.shuffles.iter().flat_map(|one| {
        one.trace.iter().map(|(steps, [original, tool, accepted])| {
            vec![
                one.shuffle.to_owned(),
                steps.to_string(),
                figure(*original),
                figure(*tool),
                figure(*accepted),
            ]
        })
    });
    table(
        out,
        &[
            "Shuffle",
            "Steps per edge",
            "Original pairs",
            "Pairs with one tool",
            "Steps accepted",
        ],
        rows,
    );
    let rows = s.shuffles.iter().flat_map(|one| {
        one.tests.iter().flat_map(|test| {
            test.statistics.iter().map(|x| {
                vec![
                    one.shuffle.to_owned(),
                    format!("{} and {}", test.compared[0], test.compared[1]),
                    format!("{:?}", x.statistic),
                    format!("{:.6}", x.earlier_mean),
                    format!("{:.6}", x.later_mean),
                    format!("{:.6}", x.later_deviation),
                    yes(x.passes).into(),
                ]
            })
        })
    });
    table(
        out,
        &[
            "Shuffle",
            "Steps compared",
            "Statistic",
            "Earlier mean",
            "Later mean",
            "Deviation",
            "Agree",
        ],
        rows,
    );
    for one in s.shuffles.iter().filter(|s| s.mixing == Mixing::NotMixed) {
        let _ = writeln!(
            out,
            "\n**{} did not mix, even at 200 steps per edge: it gets no label and gives no mark.**",
            one.shuffle
        );
    }
    let _ = writeln!(
        out,
        "\nΓ, all links: {} linked pairs ({} eligible ones replaced by this run's, {} dropped), {} \
         without an unlinked pair. Γ, eligible links: {} linked pairs, {} without an unlinked pair.",
        s.all.pairs, s.replaced, s.dropped, s.all.unmatched, s.eligible.pairs, s.eligible.unmatched
    );
    out.push_str(
        "\nΔ is A on Γ less its mean over 200 chains. Intervals at 98.33% for S1 to S3 and 95% for \
         S4. NL is never labelled.\n",
    );
    let row = |shuffle: &str, version: &str, method: &str, c: &crate::shuffle::Comparison| {
        vec![
            shuffle.to_owned(),
            version.to_owned(),
            method.to_owned(),
            figure(c.real),
            format!(
                "{} ({})",
                figure(c.shuffled_mean),
                figure(c.shuffled_deviation)
            ),
            format!(
                "{} to {}",
                figure(c.shuffled_range[0]),
                figure(c.shuffled_range[1])
            ),
            format!("{} {}", figure(c.difference), interval(&c.interval)),
            figure(c.rank),
            against(c.label).into(),
        ]
    };
    let rows = s.shuffles.iter().flat_map(|one| {
        let versions: [(&str, &Against); 2] =
            [("all links", &one.all), ("eligible links", &one.eligible)];
        versions.into_iter().flat_map(move |(version, a)| {
            [
                row(one.shuffle, version, "SN", &a.sn),
                row(one.shuffle, version, "NL", &a.nl),
            ]
        })
    });
    table(
        out,
        &[
            "Shuffle",
            "Version",
            "Method",
            "A on Γ",
            "Shuffled mean (deviation)",
            "Range",
            "Δ",
            "Rank",
            "Label",
        ],
        rows,
    );
    let _ = writeln!(
        out,
        "\nThe mark \"a trace of how the corpus was made\" is decided by {}: {}. Version *eligible \
         links*: {}.",
        s.trace_decided_by,
        if s.trace { "marked" } else { "not marked" },
        s.eligible_note
    );
    let u = &s.unbalanced;
    let _ = writeln!(
        out,
        "\n### Unbalanced links (section 8.4)\n\n{} linked pairs against {} unlinked pairs drawn \
         from all page pairs, 95%: A of NL {}, A of SN {}, difference {}.",
        u.linked,
        u.unlinked,
        estimate(&u.nl),
        estimate(&u.sn),
        estimate(&u.difference)
    );
}

/// The whole report.
#[must_use]
pub fn markdown(report: &Public) -> String {
    let mut out = String::from(
        "# Hidden links and unnamed prerequisites in Debian: `coanalysis-debian-1`\n\n",
    );
    if report.rehearsal {
        out.push_str("**A rehearsal on a synthetic vault. It says nothing of the corpus.**\n\n");
    }
    out.push_str(match report.outcome {
        Outcome::Complete => {
            "This run hides recorded links and asks whether simple methods find them again. It \
             measures recovery, not discovery.\n"
        }
        Outcome::ChecksFailed => "**A leak check failed. Nothing was scored.**\n",
        Outcome::SampleTooSmall => "**Too few pairs were matched. Nothing was scored.**\n",
    });
    out.push_str(
        "\nRules: `PROTOCOL-debian.md`, and `PROTOCOL.md` for what it does not change. Counts of 1 to 4 are printed as <5. Figures \
         that would give such a count away are held back.\n",
    );
    let freeze = &report.freeze;
    table(
        &mut out,
        &["Freeze", "Value"],
        [
            ("Freeze digest", report.freeze_digest.as_str()),
            ("Code and protocol", &freeze.code),
            ("Toolchain", &freeze.toolchain),
            ("Snapshot", &freeze.snapshot),
        ]
        .map(|(what, value)| vec![what.into(), format!("`{value}`")]),
    );
    let [replicates, seeds, chains] = report.repetitions;
    let _ = writeln!(
        out,
        "\nBootstrap replicates {replicates}, seeds per plant {seeds}, chains per shuffle {chains}."
    );
    if let (Some(texts), Some(vectors)) = (&report.texts_embedded, &report.vectors) {
        let _ = writeln!(
            out,
            "\nTexts embedded: {texts}; SHA-256 of their vectors `{vectors}`."
        );
    }
    if let Some(r) = &report.results {
        let trace = report.shuffles.as_ref().is_some_and(|s| s.trace);
        results(&mut out, report, r, trace);
    }
    if let Some(r) = &report.prerequisites {
        prerequisites(&mut out, r);
    } else if let Some(cases) = &report.prerequisite_cases {
        let _ = writeln!(
            out,
            "\n## Q2: unnamed prerequisites\n\nNot scored: {cases} cases."
        );
    }
    if let Some(s) = &report.shuffles {
        shuffles(&mut out, s);
    }
    if let Some(l) = &report.leaks {
        leaks(&mut out, l);
    }
    if let Some(rows) = &report.content {
        out.push_str(
            "\n### The *content* plant (7.4), synthetic vaults only\n\nA known blind spot of both \
             checks: three content words of the other page after a gap, without its name.\n",
        );
        let rows = rows.iter().map(|r| {
            vec![
                format!("{}%", r.percent),
                Count::new(r.planted).to_string(),
                figure(r.change_kw),
                figure(r.change_ts),
                format!("{} of {}", r.gap_check_caught, r.seeds),
                format!("{:.1}", r.names_found),
            ]
        });
        table(
            &mut out,
            &[
                "Of linked items with a gap",
                "Planted",
                "Change in A of KW",
                "Change in A of TS",
                "Gap check reached its limit",
                "Items where a name was found, mean",
            ],
            rows,
        );
    }
    out.push_str(
        "\n## Balance of linked and unlinked pairs\n\nMeans per item over its two ends.\n",
    );
    let rows = report.balance.iter().map(|b| {
        vec![
            b.what.into(),
            b.means[0].map_or("held back".into(), figure),
            b.means[1].map_or("held back".into(), figure),
            b.standardised_difference.map_or("–".into(), figure),
        ]
    });
    table(
        &mut out,
        &["Figure", "Linked", "Unlinked", "Standardised difference"],
        rows,
    );
    sample(&mut out, &report.sample);
    let _ = write!(
        out,
        "\n## Limits (`PROTOCOL-debian.md` section 8)\n\n{}\n",
        limits()
    );
    out.push_str("\n## Private files\n");
    let files = report.private_files.iter();
    let files = files.map(|(name, sha)| vec![format!("`{name}`"), format!("`{sha}`")]);
    table(&mut out, &["File", "SHA-256"], files);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_those_of_the_protocol() {
        assert!(limits().starts_with("- Software packages"));
        assert!(limits().ends_with("allows for it)."));
    }

    #[test]
    fn zero_has_no_sign() {
        assert_eq!(figure(-0.000_01), "0.0000");
        assert_eq!(figure(-0.05), "-0.0500");
    }
}
