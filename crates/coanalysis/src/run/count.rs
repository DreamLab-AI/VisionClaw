//! Counts as they may be published (`PROTOCOL.md` section 15).

use std::fmt;

use serde::{Serialize, Serializer};

/// Smallest count printed as it is, 0 apart.
const SMALLEST: usize = 5;

/// A count of pages, pairs, items or units of the corpus. From 1 to 4 it is
/// printed as `<5`; 0 is printed, since a check that passes on zero must say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Count(usize);

impl Count {
    /// The count to publish.
    #[must_use]
    pub fn new(count: usize) -> Self {
        Self(count)
    }

    fn hidden(self) -> bool {
        (1..SMALLEST).contains(&self.0)
    }
}

impl fmt::Display for Count {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.hidden() {
            f.pad("<5")
        } else {
            self.0.fmt(f)
        }
    }
}

impl Serialize for Count {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.hidden() {
            serializer.serialize_str("<5")
        } else {
            serializer.serialize_u64(self.0 as u64)
        }
    }
}

/// Serialise a plain number as a [`Count`].
pub(crate) fn hide_small<S: Serializer>(count: &usize, serializer: S) -> Result<S::Ok, S::Error> {
    Count(*count).serialize(serializer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_counts_are_hidden() {
        let shown = [0, 1, 4, 5, 60].map(|n| Count::new(n).to_string());
        assert_eq!(shown, ["0", "<5", "<5", "5", "60"]);
        let json = serde_json::to_string(&[Count::new(3), Count::new(7)]).unwrap();
        assert_eq!(json, "[\"<5\",7]");
    }
}
