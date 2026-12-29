//! Who is in a room and what each of them points at (ADR-2260): the text frames that let people
//! at a desk and people in headsets see each other.
//!
//! These are additions to the room's JSON events. Poses (opcode 0x43), the sign-in and the older
//! events are unchanged, and a headset that does not know these frames ignores them.
//!
//! Node ids are graph-wide wire ids without their type flags. A node's label is never carried: a
//! receiver looks it up in the graph it was itself sent.

use serde::{Deserialize, Deserializer, Serialize};

/// Low 26 bits of a wire id; the rest are type flags.
pub const NODE_ID_MASK: u32 = 0x03FF_FFFF;
/// Type flag of an agent. Agents have ids of their own, which without the flag would name some
/// other node of the graph.
const AGENT_FLAG: u32 = 0x8000_0000;
/// A person has two hands.
pub const MAX_HELD: usize = 2;
/// Longest name passed on, in characters. The headset cuts name labels at the same length.
pub const MAX_NAME_CHARS: usize = 24;
/// How far from the graph's origin a head may be reported, in graph units. A graph is a few
/// hundred across.
pub const MAX_HEAD_COORDINATE: f32 = 20_000.0;
/// What the identifier of a co-analysis question begins with (`docs/IDENTIFIER-taxonomy.md`).
const QUESTION_PREFIX: &str = "urn:visionclaw:candidate:sha256-12-";
/// Hex digits after [`QUESTION_PREFIX`].
const QUESTION_DIGITS: usize = 12;

/// Where somebody is looking at the graph from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    Desk,
    Headset,
}

/// One person in the room, as one receiver may see them.
///
/// A selection or an open question the receiver may not see is left out entirely, so it looks the
/// same as none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Participant {
    pub did: String,
    /// The name they gave, or empty. It is their own claim; the key in `did` is what was proved.
    #[serde(default)]
    pub name: String,
    pub surface: Surface,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<u32>,
    /// The co-analysis question this person shows the room that they have open (ADR-2282, point 7),
    /// by its identifier. What it asks is not here, nor whether they have given a verdict: a
    /// receiver asks the server, with its own key.
    #[serde(
        default,
        deserialize_with = "question_or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub candidate: Option<String>,
}

/// Where a headset user's head is, in the graph's own coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadPosition {
    pub did: String,
    pub position: [f32; 3],
}

/// What a member says about themselves. Each one replaces the last.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParticipantState {
    #[serde(default)]
    pub selected: Option<u32>,
    #[serde(default)]
    pub held: Vec<u32>,
    /// Headsets only, in the graph's own coordinates.
    #[serde(default)]
    pub head: Option<[f32; 3]>,
    /// The question they want the room to know they have open, by its identifier. Left out unless
    /// they asked for that, so that a room of an older server is sent what it always was.
    #[serde(
        default,
        deserialize_with = "question_or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub candidate: Option<String>,
}

/// Whether `id` has the form of a question's identifier.
#[must_use]
pub fn is_question_id(id: &str) -> bool {
    id.strip_prefix(QUESTION_PREFIX).is_some_and(|digits| {
        digits.len() == QUESTION_DIGITS
            && digits
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// An identifier, or none for whatever else stands there: a form of it that this version does not
/// know must not cost the person their selection too.
fn question_or_none<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Said {
        Text(String),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Said::deserialize(from)? {
        Said::Text(id) if is_question_id(&id) => Some(id),
        Said::Text(_) | Said::Other(_) => None,
    })
}

fn graph_node(id: u32) -> Option<u32> {
    (id & AGENT_FLAG == 0).then_some(id & NODE_ID_MASK)
}

impl ParticipantState {
    /// This state as the room keeps it: ids without flags, no more held nodes than hands, no head
    /// that is not a place, and no question whose identifier is not one.
    pub fn checked(self) -> Self {
        let mut held: Vec<u32> = Vec::with_capacity(MAX_HELD);
        for id in self.held.into_iter().filter_map(graph_node) {
            if held.len() < MAX_HELD && !held.contains(&id) {
                held.push(id);
            }
        }
        Self {
            selected: self.selected.and_then(graph_node),
            held,
            head: self.head.filter(|p| {
                p.iter()
                    .all(|c| c.is_finite() && c.abs() <= MAX_HEAD_COORDINATE)
            }),
            candidate: self.candidate.filter(|id| is_question_id(id)),
        }
    }

    /// Every node this state names.
    pub fn nodes(&self) -> impl Iterator<Item = u32> + '_ {
        self.selected.iter().chain(&self.held).copied()
    }
}

/// What the room sends a headset besides its older events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RoomParticipants {
    /// Everybody else in the room now; it replaces the last list.
    ///
    /// The first one tells the headset that the room understands [`HeadsetSays`]. Without it the
    /// headset must stay silent: a room of an older server closes on a text it does not expect.
    Participants { participants: Vec<Participant> },
}

/// What a headset may say once it has been sent [`RoomParticipants`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HeadsetSays {
    ParticipantState(ParticipantState),
}

/// Characters that draw nothing, or reorder or hide what is around them. The two joiners and the
/// variation selectors are not here: emoji are spelt with them.
fn unseen(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}'
        | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
}

/// Whether `c` puts no mark of its own on the screen, so a name made only of such is no name.
fn blank(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{200C}' | '\u{200D}' | '\u{FE00}'..='\u{FE0F}')
}

/// A self-declared name made fit to show beside others: one line, no characters that reorder or
/// hide text, at most [`MAX_NAME_CHARS`] long. Empty if nothing that can be seen is left.
pub fn clean_name(raw: &str) -> String {
    let text: String = raw
        .chars()
        .filter(|c| !unseen(*c))
        .map(|c| match c {
            // The blank Braille cell looks like a space and is not one.
            '\u{2028}' | '\u{2029}' | '\u{2800}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().all(blank) {
        return String::new();
    }
    if text.chars().count() <= MAX_NAME_CHARS {
        return text;
    }
    let cut: String = text.chars().take(MAX_NAME_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_keeps_two_hands_and_drops_type_flags_agents_and_impossible_heads() {
        let state = ParticipantState {
            selected: Some(0x4000_0007),
            held: vec![0x4000_0007, 7, 8, 9],
            head: Some([f32::NAN, 0.0, 0.0]),
            candidate: Some("urn:visionclaw:candidate:sha256-12-not-an-id".into()),
        }
        .checked();
        assert_eq!(state.candidate, None);
        assert_eq!(state.selected, Some(7));
        assert_eq!(state.held, [7, 8]);
        assert_eq!(state.head, None);
        let agent = ParticipantState {
            selected: Some(0x8000_0007),
            held: vec![0x8000_0007],
            ..Default::default()
        };
        assert_eq!(agent.checked(), ParticipantState::default());
        let far = ParticipantState {
            head: Some([0.0, 1.0e9, 0.0]),
            ..Default::default()
        };
        assert_eq!(far.checked().head, None);
        let near = ParticipantState {
            head: Some([1.0, 2.0, 3.0]),
            ..Default::default()
        };
        assert_eq!(near.checked().head, Some([1.0, 2.0, 3.0]));
    }

    #[test]
    fn a_name_is_one_short_line_that_cannot_reorder_its_neighbours() {
        assert_eq!(clean_name("  Ada\n\tLovelace "), "Ada Lovelace");
        assert_eq!(clean_name("Ada\u{202E}ecilA\u{2028}x"), "AdaecilA x");
        assert_eq!(clean_name("\u{200B}\n"), "");
        let long = clean_name(&"x".repeat(200));
        assert_eq!(long.chars().count(), MAX_NAME_CHARS);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_name_cannot_be_invisible_or_carry_what_cannot_be_seen() {
        // Fillers, a soft hyphen, tag characters and a blank braille cell draw nothing.
        for unseen in [
            "\u{3164}",
            "\u{2800}\u{2800}",
            "\u{200D}\u{200C}",
            "\u{115F}\u{FFA0}",
            "\u{FE0F}\u{034F}",
            "\u{E0041}\u{E0042}",
        ] {
            assert_eq!(clean_name(unseen), "", "{unseen:?}");
        }
        assert_eq!(clean_name("A\u{00AD}d\u{E0061}a\u{206E}\u{180E}"), "Ada");
        // What joins one emoji to another, or picks its colour form, stays.
        let family = "\u{1F469}\u{200D}\u{1F4BB} \u{2764}\u{FE0F}";
        assert_eq!(clean_name(family), family);
    }

    #[test]
    fn a_participant_without_a_visible_selection_has_no_such_field() {
        let frame = RoomParticipants::Participants {
            participants: vec![Participant {
                did: "did:nostr:aa".into(),
                name: "Ada".into(),
                surface: Surface::Desk,
                selected: None,
                held: Vec::new(),
                candidate: None,
            }],
        };
        assert_eq!(
            serde_json::to_string(&frame).unwrap(),
            r#"{"type":"participants","participants":[{"did":"did:nostr:aa","name":"Ada","surface":"desk"}]}"#
        );
    }

    #[test]
    fn what_a_headset_says_is_read_with_fields_missing_or_added() {
        let say = |text: &str| serde_json::from_str::<HeadsetSays>(text);
        assert_eq!(
            say(r#"{"type":"participant_state"}"#).unwrap(),
            HeadsetSays::ParticipantState(ParticipantState::default())
        );
        let HeadsetSays::ParticipantState(state) =
            say(r#"{"type":"participant_state","selected":4,"held":[4],"head":[1,2,3],"later":1}"#)
                .unwrap();
        assert_eq!(state.selected, Some(4));
        assert_eq!(state.head, Some([1.0, 2.0, 3.0]));
        assert!(say(r#"{"type":"auth"}"#).is_err());
    }
}
