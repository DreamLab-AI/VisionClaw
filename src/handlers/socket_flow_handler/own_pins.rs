//! Who pinned which page, so that everybody can take off their own pin (ADR-2252 point 13).
//!
//! A pin stays on its page when the page is hidden. Whoever set it no longer sees the page and
//! could not name it to the server any more. They may still unpin it, and get the same answer
//! whether the page is hidden or gone. Kept in memory, as the engine keeps the pins.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Debug, Default)]
pub struct OwnPins(
    /// By page: each person who pinned it, with the number they used.
    Mutex<HashMap<String, HashMap<String, u32>>>,
);

impl OwnPins {
    fn pins(&self) -> MutexGuard<'_, HashMap<String, HashMap<String, u32>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn pinned(&self, person: &str, page: &str, asked: u32) {
        let mut pins = self.pins();
        let people = pins.entry(page.to_string()).or_default();
        people.insert(person.to_string(), asked);
    }

    /// The pin is off, whoever had set it.
    pub(crate) fn unpinned(&self, page: &str) {
        self.pins().remove(page);
    }

    /// The page that `person` pinned and means now, by its name or by the number they used.
    pub(crate) fn meant(&self, person: &str, asked: u32, page: Option<&str>) -> Option<String> {
        let pins = self.pins();
        let own = |page: &&String| pins[*page].contains_key(person);
        match page {
            Some(page) => pins.get_key_value(page).map(|(page, _)| page).filter(own),
            None => pins
                .iter()
                .find(|(_, people)| people.get(person) == Some(&asked))
                .map(|(page, _)| page),
        }
        .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_finds_their_own_pins_and_nobody_elses() {
        let pins = OwnPins::default();
        pins.pinned("ann", "a", 5);
        pins.pinned("bob", "b", 5);
        for page in [Some("a"), None] {
            assert_eq!(pins.meant("ann", 5, page).as_deref(), Some("a"));
        }
        assert_eq!(pins.meant("ann", 5, Some("b")), None);
        assert_eq!(pins.meant("ann", 6, None), None);
        assert_eq!(pins.meant("eve", 5, None), None);
        pins.unpinned("a");
        assert_eq!(pins.meant("ann", 5, Some("a")), None);
        assert_eq!(pins.meant("bob", 5, None).as_deref(), Some("b"));
    }
}
