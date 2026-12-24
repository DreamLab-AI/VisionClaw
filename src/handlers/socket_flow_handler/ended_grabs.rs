//! Grabs that ended while the hand was still closed (ADR-2169 item 13).
//!
//! The server lets go of a page that is hidden or removed, of one that has not moved for a while,
//! and of everything when the caller loses the role. The client may go on sending the number it
//! grabbed, which can be another page's by then. So the number keeps its meaning until the hand
//! opens (`nodeDragEnd`) or grabs again (`nodeDragStart`).

/// Two hands are all an honest client has. A client that never opens them forgets its oldest.
const REMEMBERED: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Ended {
    /// The number the client used.
    asked: u32,
    /// The page it meant, if known.
    page: Option<String>,
    /// The client was told that it may not go on.
    refused: bool,
}

/// What is left of a grab, for a message that would go on with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Remains {
    /// Refused and said so: the rest of it is dropped without a word.
    Refused,
    /// It can go on, with this page and no other.
    Paused(Option<String>),
}

/// The ended grabs of one connection.
#[derive(Debug, Default)]
pub(crate) struct EndedGrabs(Vec<Ended>);

impl EndedGrabs {
    fn find(&self, asked: u32, page: Option<&str>) -> Option<usize> {
        self.0
            .iter()
            .position(|ended| match (page, ended.page.as_deref()) {
                (Some(page), Some(meant)) => page == meant,
                _ => ended.asked == asked,
            })
    }

    pub(crate) fn remains(&self, asked: u32, page: Option<&str>) -> Option<Remains> {
        let ended = &self.0[self.find(asked, page)?];
        Some(match ended.refused {
            true => Remains::Refused,
            false => Remains::Paused(ended.page.clone()),
        })
    }

    pub(crate) fn add(&mut self, asked: u32, page: Option<String>, refused: bool) {
        self.forget(asked, page.as_deref());
        if self.0.len() == REMEMBERED {
            self.0.remove(0);
        }
        self.0.push(Ended {
            asked,
            page,
            refused,
        });
    }

    /// The hand opened or grabs anew, so the number means what it means now.
    pub(crate) fn forget(&mut self, asked: u32, page: Option<&str>) {
        self.0.retain(|ended| {
            ended.asked != asked && (page.is_none() || ended.page.as_deref() != page)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(asked: u32, page: Option<&str>) -> EndedGrabs {
        let mut grabs = EndedGrabs::default();
        grabs.add(asked, page.map(String::from), true);
        grabs
    }

    #[test]
    fn a_refused_grab_stays_refused_until_the_hand_opens_or_grabs_again() {
        let mut grabs = refused(40, Some("a"));
        for _ in 0..3 {
            assert_eq!(grabs.remains(40, None), Some(Remains::Refused));
        }
        // A client that names the page may have its new number already.
        assert_eq!(grabs.remains(3, Some("a")), Some(Remains::Refused));
        grabs.forget(40, None);
        assert_eq!(grabs.remains(40, None), None);
    }

    #[test]
    fn the_other_hand_and_another_page_are_not_touched() {
        let mut grabs = refused(40, Some("a"));
        assert_eq!(grabs.remains(41, None), None);
        assert_eq!(grabs.remains(40, Some("c")), None);
        grabs.add(41, None, true);
        grabs.forget(41, Some("c"));
        assert_eq!(grabs.remains(40, None), Some(Remains::Refused));
        assert_eq!(grabs.remains(41, None), None);
    }

    #[test]
    fn a_paused_grab_knows_its_page() {
        let mut grabs = EndedGrabs::default();
        grabs.add(40, Some("a".into()), false);
        let paused = Remains::Paused(Some("a".into()));
        assert_eq!(grabs.remains(40, None), Some(paused));
    }

    #[test]
    fn the_oldest_is_forgotten_first() {
        let mut grabs = EndedGrabs::default();
        for asked in 0..=REMEMBERED as u32 {
            grabs.add(asked, None, true);
        }
        assert_eq!(grabs.0.len(), REMEMBERED);
        assert_eq!(grabs.remains(0, None), None);
        assert_eq!(grabs.remains(1, None), Some(Remains::Refused));
    }
}
