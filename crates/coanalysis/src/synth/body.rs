//! Bodies: who names whom, and the files themselves.
//!
//! Every planted naming sits where its removal block (section 3) holds nothing
//! else that names a page: a bullet or table row whose next line is a bullet,
//! a table row or nothing, or a prose line whose next sentence is neutral.

use std::fmt::Write as _;
use std::io;

use rand::seq::SliceRandom;
use rand::Rng;

use super::graph::{stream, Plan};
use super::lexicon::{capital, FILLER, ORDINARY};
use super::{Form, Mention, Placement, Spec};
use crate::seeds::{ChaCha20Rng, Seeds};

pub(super) fn mentions(spec: &Spec, plan: &Plan, seeds: &Seeds, purpose: &str) -> Vec<Mention> {
    let naming = spec.naming;
    let rng = &mut seeds.indexed(purpose, stream::MENTIONS);
    let follow = &mut seeds.indexed(purpose, stream::FOLLOW_ON);
    let mut carried = vec![0; plan.pages.len()];
    let mut mentions = Vec::new();
    // Links come sorted: visit them shuffled, so no page's cap favours a
    // partner for sorting early.
    let mut order: Vec<usize> = (0..plan.links.len()).collect();
    order.shuffle(rng);
    for link in order.into_iter().map(|i| &plan.links[i]) {
        let (a, b) = (link.a, link.b);
        if plan.pages[a].truth.root || plan.pages[b].truth.root || link.relation == "same-as" {
            continue;
        }
        if rng.gen::<f64>() >= naming.share {
            continue;
        }
        // The page with fewer links names; a hub cannot name all its partners.
        let tie = rng.gen::<bool>();
        let a_first = (plan.pages[a].degree, tie) < (plan.pages[b].degree, !tie);
        let ends = if a_first {
            [(a, b), (b, a)]
        } else {
            [(b, a), (a, b)]
        };
        let mut wanted = if rng.gen::<f64>() < naming.both_ends {
            2
        } else {
            1
        };
        for (from, to) in ends {
            if wanted == 0 || carried[from] >= naming.per_page {
                continue;
            }
            wanted -= 1;
            carried[from] += 1;
            let named = &plan.pages[to].truth;
            let x = rng.gen::<f64>();
            let form = if !named.aliases.is_empty() && x < 0.3 {
                Form::Alias
            } else if named.abbreviation.is_some() && x > 0.8 {
                Form::Abbreviation
            } else {
                match rng.gen_range(0..10u32) {
                    0..=4 => Form::Title,
                    5..=7 => Form::Wikilink,
                    _ => Form::SlugWikilink,
                }
            };
            let follow_on = naming
                .follow_on
                .is_some_and(|f| follow.gen::<f64>() < f.share);
            mentions.push(Mention {
                from,
                to,
                form,
                follow_on,
            });
        }
    }
    mentions.sort_unstable_by_key(|m| (m.from, m.to));
    mentions
}

fn choose<'a, T: AsRef<str>>(rng: &mut ChaCha20Rng, words: &'a [T]) -> &'a str {
    words[rng.gen_range(0..words.len() as u32) as usize].as_ref()
}

/// The words one page draws from.
struct Voice<'a> {
    common: &'a [String],
    topic: &'a [String],
    topic_share: f64,
}

impl Voice<'_> {
    fn content<'a>(&'a self, rng: &mut ChaCha20Rng) -> &'a str {
        let x = rng.gen::<f64>();
        if x < self.topic_share {
            return choose(rng, self.topic);
        }
        if x > 0.96 {
            return choose(rng, ORDINARY);
        }
        // Log-uniform ranks: frequency falls off as one over the rank.
        let rank = (self.common.len() as f64).powf(rng.gen::<f64>()) as usize;
        &self.common[rank.saturating_sub(1).min(self.common.len() - 1)]
    }

    /// `length` words, the last a content word, so that no sentence ends in a
    /// word section 3 reads as an abbreviation.
    fn words(&self, rng: &mut ChaCha20Rng, length: u32) -> Vec<String> {
        (0..length)
            .map(|i| {
                if i + 1 < length && rng.gen::<f64>() < 0.4 {
                    choose(rng, FILLER).to_owned()
                } else {
                    self.content(rng).to_owned()
                }
            })
            .collect()
    }

    fn sentence(&self, rng: &mut ChaCha20Rng, shortest: u32, longest: u32) -> String {
        let length = rng.gen_range(shortest..=longest);
        let words = self.words(rng, length).join(" ");
        format!("{}.", capital(&words))
    }
}

/// A block of the body: its lines and how many units they are.
struct Block {
    text: String,
    units: usize,
}

/// Unnamed blocks of a body, `units` units in all.
fn prose(voice: &Voice<'_>, rng: &mut ChaCha20Rng, units: usize) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut left = units;
    while left > 0 {
        let kind = rng.gen_range(0..100u32);
        let block = if kind < 16 && left > 2 {
            let words = [voice.content(rng), voice.content(rng)].join(" ");
            Block {
                text: format!("## {}\n", capital(&words)),
                units: 1,
            }
        } else if kind < 40 && left > 1 {
            let n = left.min(rng.gen_range(2..=4));
            let text = (0..n)
                .map(|_| format!("- {}\n", voice.sentence(rng, 8, 16)))
                .collect();
            Block { text, units: n }
        } else if kind < 43 && left >= 4 {
            let rows = left.min(5) - 2;
            let mut text = format!(
                "| {} | {} |\n|---|---|\n",
                capital(voice.content(rng)),
                capital(voice.content(rng))
            );
            for _ in 0..rows {
                let cells = (voice.words(rng, 5).join(" "), voice.words(rng, 7).join(" "));
                let _ = writeln!(text, "| {} | {} |", cells.0, cells.1);
            }
            Block {
                text,
                units: rows + 2,
            }
        } else if kind < 45 {
            let code = voice.words(rng, 6).join(" ");
            let more = voice.words(rng, 6).join(" ");
            Block {
                text: format!("```\n{code}\n{more}\n```\n"),
                units: 1,
            }
        } else {
            let n = left.min(rng.gen_range(1..=3));
            let sentences: Vec<String> = (0..n).map(|_| voice.sentence(rng, 11, 23)).collect();
            Block {
                text: sentences.join(" ") + "\n",
                units: n,
            }
        };
        left -= block.units.min(left);
        blocks.push(block);
    }
    blocks
}

/// The words that name `mention.to`. A table row cannot hold `|`.
fn name_of(plan: &Plan, mention: &Mention, in_table: bool) -> String {
    let named = &plan.pages[mention.to].truth;
    match mention.form {
        Form::Title => named.title.clone(),
        Form::Alias => named.aliases.first().unwrap_or(&named.title).clone(),
        Form::Abbreviation => named.abbreviation.as_ref().unwrap_or(&named.title).clone(),
        Form::Wikilink => format!("[[{}]]", named.title),
        Form::SlugWikilink if in_table => named.title.clone(),
        Form::SlugWikilink => format!("[[{}|{}]]", named.slug, named.title),
    }
}

/// Three content words of the named page, in a sentence without its name.
fn follow_on(plan: &Plan, voice: &Voice<'_>, rng: &mut ChaCha20Rng, to: usize) -> String {
    let named = &plan.pages[to];
    let mut own: Vec<&String> = named.own.iter().collect();
    own.shuffle(rng);
    format!(
        "The {} {} {} and {} {}.",
        named.head,
        choose(rng, FILLER),
        own[0],
        own[1],
        voice.content(rng)
    )
}

/// The namings of one body: scattered prose lines, and a closing section.
fn naming_blocks(
    spec: &Spec,
    plan: &Plan,
    voice: &Voice<'_>,
    rng: &mut ChaCha20Rng,
    mentions: &[Mention],
) -> (Vec<Block>, Option<Block>) {
    let mut scattered = Vec::new();
    let (mut bullets, mut rows) = (Vec::new(), Vec::new());
    for mention in mentions {
        let style = if mention.follow_on {
            99
        } else {
            rng.gen_range(0..100u32)
        };
        let name = name_of(plan, mention, (70..75).contains(&style));
        let (before, after) = (voice.words(rng, 7).join(" "), voice.content(rng));
        if style < 70 {
            bullets.push(format!("- The {before} of {name} for the {after}.\n"));
        } else if style < 75 {
            rows.push(format!("| {name} | {before} {after} |\n"));
        } else {
            let naming = format!("The {before} of {name} for the {after}.");
            let neutral = voice.sentence(rng, 10, 18);
            let placement = spec
                .naming
                .follow_on
                .filter(|_| mention.follow_on)
                .map(|f| f.placement);
            let (text, units) = match placement {
                None => (format!("{naming} {neutral}\n"), 2),
                Some(Placement::InBlock) => (
                    format!("{naming} {}\n", follow_on(plan, voice, rng, mention.to)),
                    2,
                ),
                Some(Placement::AfterBlock) => (
                    format!(
                        "{naming} {neutral} {}\n",
                        follow_on(plan, voice, rng, mention.to)
                    ),
                    3,
                ),
            };
            scattered.push(Block { text, units });
        }
    }
    let listed = bullets.len() + rows.len();
    let closing = (listed > 0).then(|| {
        let mut text = format!("## {}\n", capital(voice.content(rng)));
        let mut units = 1 + listed;
        text.extend(bullets);
        if !rows.is_empty() {
            let _ = write!(
                text,
                "| {} | {} |\n|---|---|\n",
                capital(voice.content(rng)),
                capital(voice.content(rng))
            );
            units += 2;
            text.extend(rows);
        }
        Block { text, units }
    });
    (scattered, closing)
}

/// The first line: the page's own title, and its abbreviation in brackets.
fn opening(plan: &Plan, voice: &Voice<'_>, rng: &mut ChaCha20Rng, p: usize) -> String {
    let page = &plan.pages[p].truth;
    let bracket = page
        .abbreviation
        .as_ref()
        .map_or_else(String::new, |a| format!(" ({a})"));
    let rest = voice.words(rng, 9).join(" ");
    format!("{}{bracket} is a {rest}.\n", page.title)
}

/// Frontmatter of page `p`.
fn header(plan: &Plan, p: usize) -> String {
    let page = &plan.pages[p];
    let truth = &page.truth;
    let mut out = format!(
        "---\ntype: Class\ntitle: {}\nresource: urn:ngm:class:{}\nslug: {}\npublic: true\ndomain: {}\n",
        truth.title,
        vault_core::slug::slugify(&truth.title),
        truth.slug,
        truth.domain,
    );
    if let Some(via) = &plan.tools[page.tool_class] {
        let _ = write!(out, "generated:\n  by: process:synth/1\n  via: {via}\n");
    }
    if !truth.aliases.is_empty() {
        out.push_str("aliases:\n");
        for alias in &truth.aliases {
            let _ = writeln!(out, "- {alias}");
        }
    }
    if page.curated && !page.relations.is_empty() {
        let mut targets: Vec<usize> = page.relations.values().flatten().copied().collect();
        targets.sort_unstable();
        targets.dedup();
        out.push_str("links:\n");
        // Three in five of them, as a curated list is never complete.
        for (i, &t) in targets.iter().enumerate() {
            if i % 5 < 3 {
                let target = &plan.pages[t].truth;
                let _ = writeln!(out, "- '[[{}|{}]]'", target.slug, target.title);
            }
        }
    }
    for (key, targets) in &page.relations {
        let _ = writeln!(out, "{key}:");
        for &t in targets {
            let _ = writeln!(out, "- '[[{}]]'", plan.pages[t].truth.title);
        }
    }
    out.push_str("---\n");
    out
}

/// One body template per tool: the blocks every page of the tool shares.
fn templates(plan: &Plan, seeds: &Seeds, purpose: &str) -> Vec<String> {
    let rng = &mut seeds.indexed(purpose, stream::TEMPLATES);
    // A copy of the lexicon, so that no template word repeats a name.
    let mut lexicon = plan.lexicon.clone();
    (0..plan.tools.len())
        .map(|_| {
            let words = lexicon.words(rng, 60);
            let voice = Voice {
                common: &plan.common,
                topic: &words,
                topic_share: 0.8,
            };
            prose(&voice, rng, 16)
                .into_iter()
                .map(|b| b.text + "\n")
                .collect()
        })
        .collect()
}

/// A template with `noise` of its words swapped for common ones. Markup and
/// filler stay, as do capitals.
fn fill(template: &str, common: &[String], rng: &mut ChaCha20Rng, noise: f64) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while !rest.is_empty() {
        let start = rest
            .find(|c: char| c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let word = &rest[..end];
        rest = &rest[end..];
        let lower = word.to_ascii_lowercase();
        if word.is_empty() || FILLER.contains(&lower.as_str()) || rng.gen::<f64>() >= noise {
            out.push_str(word);
        } else if word.starts_with(|c: char| c.is_ascii_uppercase()) {
            out.push_str(&capital(choose(rng, common)));
        } else {
            out.push_str(choose(rng, common));
        }
    }
    out
}

/// Render every page and hand `(title, file text)` to `emit`.
pub(super) fn pages(
    spec: &Spec,
    plan: &Plan,
    mentions: &[Mention],
    seeds: &Seeds,
    purpose: &str,
    mut emit: impl FnMut(&str, &str) -> io::Result<()>,
) -> io::Result<()> {
    let templates = if spec.words.template {
        templates(plan, seeds, purpose)
    } else {
        Vec::new()
    };
    let mut from = 0;
    for (p, page) in plan.pages.iter().enumerate() {
        let rng = &mut seeds.indexed(purpose, stream::BODY + p as u64);
        let count = mentions[from..].partition_point(|m| m.from == p);
        let own = &mentions[from..from + count];
        from += count;
        if let Some(text) = &page.planted_text {
            emit(&page.truth.title, &format!("{}\n{text}", header(plan, p)))?;
            continue;
        }
        let voice = Voice {
            common: &plan.common,
            topic: &plan.topics[page.truth.topic],
            topic_share: spec.words.topic_share,
        };
        let mut text = header(plan, p);
        text.push('\n');
        text.push_str(&opening(plan, &voice, rng, p));
        text.push('\n');
        let (scattered, closing) = naming_blocks(spec, plan, &voice, rng, own);
        if let Some(template) = templates.get(page.tool_class) {
            text.push_str(&fill(
                template,
                &plan.common,
                rng,
                spec.words.template_noise,
            ));
            for block in scattered {
                text.push_str(&block.text);
                text.push('\n');
            }
        } else {
            // Log-normal body lengths, median 17 units with the opening line
            // and the line of the page's own words.
            let (u, v): (f64, f64) = (1.0 - rng.gen::<f64>(), rng.gen());
            let normal = (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos();
            let length = (15.0 * (0.35 * normal).exp()).round().clamp(5.0, 60.0) as usize;
            let named: usize = scattered
                .iter()
                .chain(closing.iter())
                .map(|b| b.units)
                .sum();
            let mut blocks = prose(&voice, rng, length.saturating_sub(named).max(3));
            // Each of the page's own words appears at least once.
            let own_words: Vec<&str> = page.own.iter().map(String::as_str).collect();
            let at = rng.gen_range(0..=blocks.len() as u32) as usize;
            blocks.insert(
                at,
                Block {
                    text: format!(
                        "The {} of the {} and {} in {} {}.\n",
                        own_words[0], own_words[1], own_words[2], own_words[3], own_words[4]
                    ),
                    units: 1,
                },
            );
            for block in scattered {
                let at = rng.gen_range(0..=blocks.len() as u32) as usize;
                blocks.insert(at, block);
            }
            for block in blocks {
                text.push_str(&block.text);
                text.push('\n');
            }
        }
        if let Some(block) = closing {
            text.push_str(&block.text);
        }
        emit(&page.truth.title, &text)?;
    }
    Ok(())
}
