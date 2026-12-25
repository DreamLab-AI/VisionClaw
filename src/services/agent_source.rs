//! Whether the sources that VisionClaw polls for its agents still answer.
//!
//! When a source stops answering, its last roster stays, with the ages it had. Whoever shows that
//! roster needs to know that it is old ([`silence`]).

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use crate::utils::time;

/// A source that has told nothing for this long does not answer, even if no request has failed
/// yet: a host that swallows packets keeps one waiting for minutes. Three polls of the slower source.
const PATIENCE_SECONDS: i64 = 45;
/// So many failures in a row do not wait for that. A single one, such as a 429, says little.
const FAILURES: u32 = 2;

/// What the polls of one source brought.
#[derive(Debug, Clone)]
pub struct SourceLog {
    began: DateTime<Utc>,
    last_answer: Option<DateTime<Utc>>,
    failures: u32,
}

impl SourceLog {
    pub fn new() -> Self {
        Self {
            began: time::now(),
            last_answer: None,
            failures: 0,
        }
    }

    pub fn answered(&mut self) {
        self.last_answer = Some(time::now());
        self.failures = 0;
    }

    pub fn failed(&mut self) {
        self.failures = self.failures.saturating_add(1);
    }

    /// Whether it answers at `now`, as far as the polls tell.
    pub fn answers(&self, now: DateTime<Utc>) -> bool {
        self.failures < FAILURES
            && now - self.last_answer.unwrap_or(self.began) <= Duration::seconds(PATIENCE_SECONDS)
    }
}

impl Default for SourceLog {
    fn default() -> Self {
        Self::new()
    }
}

/// Said with a roster while a source of it has stopped answering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSilence {
    /// When the silent source last answered (the oldest, if several).
    pub last_answer: DateTime<Utc>,
    /// No source that ever answered still does, so no polled agent is of now.
    pub every_source: bool,
}

/// The silence among `polled`, the sources that are configured; `None` when there is none. A source
/// that has never answered is not connected, not silent: no agent on the roster is its own. The
/// default configuration names an MCP address where nothing may listen.
pub fn silence(polled: &[SourceLog], now: DateTime<Utc>) -> Option<SourceSilence> {
    let (mut heard, mut silent) = (0, Vec::new());
    for source in polled {
        let Some(last_answer) = source.last_answer else {
            continue;
        };
        heard += 1;
        if !source.answers(now) {
            silent.push(last_answer);
        }
    }
    let every_source = silent.len() == heard;
    silent.into_iter().min().map(|last_answer| SourceSilence {
        last_answer,
        every_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_796_000_000 + seconds, 0).unwrap()
    }

    fn log(last_answer: Option<i64>, failures: u32) -> SourceLog {
        SourceLog {
            began: at(0),
            last_answer: last_answer.map(at),
            failures,
        }
    }

    #[test]
    fn sources_that_answer_are_no_silence() {
        assert_eq!(silence(&[], at(900)), None);
        assert_eq!(
            silence(&[log(Some(880), 0), log(Some(899), 0)], at(900)),
            None
        );
    }

    #[test]
    fn a_source_that_never_answered_is_not_silent_after_any_time() {
        for now in [1, 46, 900, 30 * 86_400] {
            for failures in [0, 1, 2, u32::MAX] {
                let never = log(None, failures);
                assert_eq!(silence(&[never.clone()], at(now)), None, "{now} {failures}");
                let other = log(Some(now), 0);
                assert_eq!(silence(&[other, never], at(now)), None, "{now} {failures}");
            }
        }
    }

    #[test]
    fn a_source_that_answered_and_stopped_is_silent_since_then() {
        for source in [log(Some(890), 2), log(Some(800), 0)] {
            let said = silence(&[source.clone()], at(900)).unwrap();
            assert_eq!(Some(said.last_answer), source.last_answer);
            assert!(said.every_source);
        }
    }

    #[test]
    fn one_failure_is_no_silence_until_patience_runs_out() {
        let source = log(Some(880), 1);
        assert_eq!(silence(&[source.clone()], at(925)), None);
        assert!(silence(&[source], at(926)).is_some());
    }

    #[test]
    fn a_silent_source_speaks_only_for_those_that_ever_answered() {
        let gone = || log(Some(300), 9);
        let said = |other: SourceLog| silence(&[other, gone()], at(900)).unwrap();
        assert_eq!(said(log(Some(899), 0)).last_answer, at(300));
        assert!(!said(log(Some(899), 0)).every_source);
        assert!(said(log(None, 9)).every_source);
    }

    #[test]
    fn an_answer_ends_the_silence() {
        let mut source = SourceLog::new();
        source.answered();
        source.failed();
        source.failed();
        assert!(silence(&[source.clone()], time::now()).is_some());
        source.answered();
        assert_eq!(silence(&[source], time::now()), None);
    }
}
