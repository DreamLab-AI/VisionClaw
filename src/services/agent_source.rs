//! Whether the sources that VisionClaw polls for its agents still answer.
//!
//! When a source stops answering, its last roster stays, with the ages it had. Whoever shows that
//! roster needs to know that it is old ([`silence`]), and an empty one that nobody told us so.

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use crate::utils::time;

/// A source that has told nothing for this long is silent, even if no request has failed yet: a
/// host that swallows packets keeps one waiting for minutes. Three polls of the slower source.
const PATIENCE_SECONDS: i64 = 45;

/// What the polls of one source brought.
#[derive(Debug, Clone)]
pub struct SourceLog {
    began: DateTime<Utc>,
    last_answer: Option<DateTime<Utc>>,
    failed: bool,
}

impl SourceLog {
    pub fn new() -> Self {
        Self {
            began: time::now(),
            last_answer: None,
            failed: false,
        }
    }

    pub fn answered(&mut self) {
        self.last_answer = Some(time::now());
        self.failed = false;
    }

    pub fn failed(&mut self) {
        self.failed = true;
    }

    fn is_silent(&self, now: DateTime<Utc>) -> bool {
        self.failed
            || now - self.last_answer.unwrap_or(self.began) > Duration::seconds(PATIENCE_SECONDS)
    }
}

impl Default for SourceLog {
    fn default() -> Self {
        Self::new()
    }
}

/// Said with a roster while a source of it does not answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSilence {
    /// When the silent source last answered (the oldest, if several); null when none ever did.
    pub last_answer: Option<DateTime<Utc>>,
    /// No source answers, so no polled agent is of now.
    pub every_source: bool,
}

/// The silence among `polled`, the sources that are configured. `None` when all of them answer.
pub fn silence(polled: &[SourceLog], now: DateTime<Utc>) -> Option<SourceSilence> {
    let silent: Vec<&SourceLog> = polled.iter().filter(|s| s.is_silent(now)).collect();
    (!silent.is_empty()).then(|| SourceSilence {
        last_answer: silent.iter().filter_map(|s| s.last_answer).min(),
        every_source: silent.len() == polled.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_796_000_000 + seconds, 0).unwrap()
    }

    fn log(last_answer: Option<i64>, failed: bool) -> SourceLog {
        SourceLog {
            began: at(0),
            last_answer: last_answer.map(at),
            failed,
        }
    }

    #[test]
    fn sources_that_answer_and_none_at_all_are_no_silence() {
        assert_eq!(silence(&[], at(900)), None);
        assert_eq!(silence(&[log(None, false)], at(10)), None, "not asked yet");
        let both = [log(Some(880), false), log(Some(899), false)];
        assert_eq!(silence(&both, at(900)), None);
    }

    #[test]
    fn a_source_that_fails_or_keeps_us_waiting_is_silent_since_its_last_answer() {
        for source in [log(Some(890), true), log(Some(800), false)] {
            let said = silence(&[source.clone()], at(900)).unwrap();
            assert_eq!(
                (said.last_answer, said.every_source),
                (source.last_answer, true)
            );
        }
        for source in [log(None, true), log(None, false)] {
            let said = serde_json::to_value(silence(&[source], at(900))).unwrap();
            let want = serde_json::json!({ "lastAnswer": null, "everySource": true });
            assert_eq!(said, want);
        }
    }

    #[test]
    fn one_silent_source_of_two_does_not_speak_for_the_other() {
        let said = silence(&[log(Some(899), false), log(Some(300), true)], at(900)).unwrap();
        assert_eq!(
            (said.last_answer, said.every_source),
            (Some(at(300)), false)
        );
    }

    #[test]
    fn an_answer_ends_the_silence() {
        let mut source = SourceLog::new();
        source.failed();
        assert!(silence(&[source.clone()], time::now()).is_some());
        source.answered();
        assert_eq!(silence(&[source], time::now()), None);
    }
}
