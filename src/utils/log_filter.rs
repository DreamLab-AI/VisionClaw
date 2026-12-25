//! What the log leaves out, whatever `RUST_LOG` says of everything.

use tracing::level_filters::LevelFilter;
use tracing::{Level, Metadata};
use tracing_subscriber::filter::{filter_fn, FilterFn};

/// Crates that log every message they pass on in full, from debug down: the words of a task
/// for an agent, decisions and what the relay sends.
const REPEAT_MESSAGES: [&str; 2] = ["nostr_relay_pool", "tungstenite"];

/// Whether `target` is `of` or a module in it.
fn is_in(target: &str, of: &str) -> bool {
    target
        .strip_prefix(of)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
}

/// Keeps the debug and trace lines of [`REPEAT_MESSAGES`] out of the log, except of those that
/// `rust_log` names. A level for everything, such as `RUST_LOG=trace`, names none. It only
/// takes lines away, so it goes beside the filter that `RUST_LOG` makes.
pub fn without_messages(rust_log: &str) -> FilterFn<impl Fn(&Metadata<'_>) -> bool> {
    let named = |of: &str| {
        rust_log.split(',').any(|directive| {
            let target = directive.split(['=', '[']).next().unwrap_or_default();
            is_in(target.trim(), of)
        })
    };
    let quiet: Vec<&str> = REPEAT_MESSAGES
        .into_iter()
        .filter(|of| !named(of))
        .collect();
    filter_fn(move |line| {
        *line.level() <= Level::INFO || !quiet.iter().any(|of| is_in(line.target(), of))
    })
    .with_max_level_hint(LevelFilter::TRACE)
}
