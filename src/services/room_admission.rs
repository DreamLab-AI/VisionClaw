//! Which key may enter which XR presence room: the configured, first implementation of the
//! [`RoomAdmission`] port (ADR-2157 decision 8). A later one can ask a forum zone or a NIP-29
//! group instead.
//!
//! A room is **public unless it is named in `PRESENCE_PRIVATE_ROOMS`**, so the demonstration
//! room works with no configuration at all. A private room admits only the keys listed for it
//! in the file `PRESENCE_ROOM_MEMBERS_FILE` names:
//!
//! ```json
//! { "urn:visionclaw:room:sha256-12-0123456789ab": ["did:nostr:<64 hex>"] }
//! ```
//!
//! The file is read at each entry to a private room and, for each member in one, once a second
//! (`presence_handler`), so a change needs no restart and a key taken off the list is put out. If
//! it is unset, unreadable or malformed, every private room refuses entry at once, and puts out
//! those inside if that lasts for five looks in a row; public rooms are unaffected. If
//! `PRESENCE_PRIVATE_ROOMS` itself has an entry that is not a room id, nobody can say which rooms
//! were meant to be private, so every room refuses until it is corrected.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use tracing::{error, warn};
use visionclaw_xr_presence::{
    ports::RoomAdmission, room::DEFAULT_MAX_MEMBERS, Did, RoomError, RoomId,
};

/// Comma-separated ids of the rooms that admit only their listed members.
pub const PRIVATE_ROOMS_ENV: &str = "PRESENCE_PRIVATE_ROOMS";
/// Path of the JSON file holding each private room's members.
pub const ROOM_MEMBERS_FILE_ENV: &str = "PRESENCE_ROOM_MEMBERS_FILE";
/// How many members one room holds. Default [`DEFAULT_MAX_MEMBERS`].
pub const MAX_MEMBERS_ENV: &str = "PRESENCE_MAX_MEMBERS_PER_ROOM";

/// Room id (lower case) to the public keys (lower-case hex) it admits.
type MemberLists = HashMap<String, HashSet<String>>;

/// The presence-room settings an operator controls.
#[derive(Debug, Clone)]
pub struct PresenceRoomSettings {
    /// Cap applied to every room, public or private.
    pub max_members_per_room: usize,
    /// The private rooms, or why the setting could not be understood.
    private_rooms: Result<HashSet<String>, String>,
    members_file: Option<PathBuf>,
}

impl PresenceRoomSettings {
    /// Read the three settings from the environment, reporting at once anything that will refuse
    /// entry later.
    pub fn from_env() -> Self {
        let var = |name| std::env::var(name).ok();
        let settings = Self::from_values(
            var(MAX_MEMBERS_ENV).as_deref(),
            var(PRIVATE_ROOMS_ENV).as_deref(),
            var(ROOM_MEMBERS_FILE_ENV).as_deref(),
        );
        settings.report();
        settings
    }

    /// As [`Self::from_env`], from values already in hand. Blank is the same as unset.
    pub fn from_values(
        max_members: Option<&str>,
        private_rooms: Option<&str>,
        members_file: Option<&str>,
    ) -> Self {
        let set = |v: Option<&str>| {
            v.map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        let max_members_per_room = match set(max_members) {
            None => DEFAULT_MAX_MEMBERS,
            Some(text) => match text.parse::<usize>() {
                Ok(n) if n > 0 => n,
                _ => {
                    warn!(
                        "{MAX_MEMBERS_ENV}={text:?} is not a positive number; using \
                         {DEFAULT_MAX_MEMBERS}"
                    );
                    DEFAULT_MAX_MEMBERS
                }
            },
        };
        let private_rooms = set(private_rooms)
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(room_key)
            .collect();
        Self {
            max_members_per_room,
            private_rooms,
            members_file: set(members_file).map(PathBuf::from),
        }
    }

    fn report(&self) {
        let private = match &self.private_rooms {
            Err(why) => {
                error!("{PRIVATE_ROOMS_ENV}: {why}; every XR room refuses entry until corrected");
                return;
            }
            Ok(rooms) => rooms,
        };
        if private.is_empty() && self.members_file.is_none() {
            return;
        }
        match self.load_members() {
            Err(why) => error!("{ROOM_MEMBERS_FILE_ENV}: {why}; private XR rooms refuse entry"),
            Ok(lists) => {
                for room in lists.keys().filter(|room| !private.contains(*room)) {
                    warn!(
                        "{room} has a member list but is not named in {PRIVATE_ROOMS_ENV}: it is \
                         public and its list is not used"
                    );
                }
            }
        }
    }

    fn load_members(&self) -> Result<MemberLists, String> {
        let path = self.members_file.as_deref().ok_or("not set")?;
        read_members(path).map_err(|why| format!("{}: {why}", path.display()))
    }
}

/// A room id in the form rooms are compared in. Its hex may arrive in either case.
fn room_key(id: &str) -> Result<String, String> {
    RoomId::parse(id)
        .map(|room| room.as_str().to_ascii_lowercase())
        .map_err(|e| e.to_string())
}

/// One bad entry fails the whole file: a mistyped key silently dropped would look like a
/// refusal nobody can explain.
fn read_members(path: &Path) -> Result<MemberLists, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let raw: HashMap<String, Vec<String>> =
        serde_json::from_str(&text).map_err(|e| e.to_string())?;
    raw.into_iter()
        .map(|(room, dids)| {
            let keys = dids
                .into_iter()
                .map(|did| {
                    Did::parse(did)
                        .map(|d| d.pubkey_hex().to_ascii_lowercase())
                        .map_err(|e| e.to_string())
                })
                .collect::<Result<_, _>>()?;
            Ok((room_key(&room)?, keys))
        })
        .collect()
}

/// [`RoomAdmission`] from [`PresenceRoomSettings`].
#[derive(Debug, Clone)]
pub struct ConfiguredRoomAdmission {
    settings: PresenceRoomSettings,
}

impl ConfiguredRoomAdmission {
    /// Admission under `settings`.
    pub fn new(settings: PresenceRoomSettings) -> Self {
        Self { settings }
    }
}

impl RoomAdmission for ConfiguredRoomAdmission {
    fn admit(&self, room: &RoomId, did: &Did) -> Result<(), RoomError> {
        let refuse = || RoomError::NotAdmitted {
            room: room.to_string(),
        };
        let key = room.as_str().to_ascii_lowercase();
        let private = self.settings.private_rooms.as_ref().map_err(|why| {
            error!(%room, "refusing entry: {PRIVATE_ROOMS_ENV}: {why}");
            refuse()
        })?;
        if !private.contains(&key) {
            return Ok(());
        }
        let lists = self.settings.load_members().map_err(|why| {
            error!(%room, "nobody may enter a private room: {ROOM_MEMBERS_FILE_ENV}: {why}");
            RoomError::AdmissionUnknown {
                room: room.to_string(),
            }
        })?;
        let member = lists
            .get(&key)
            .is_some_and(|keys| keys.contains(&did.pubkey_hex().to_ascii_lowercase()));
        if member {
            Ok(())
        } else {
            warn!(%room, %did, "refusing a key that is not on the private room's list");
            Err(refuse())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: &str = "urn:visionclaw:room:sha256-12-0123456789ab";
    const OTHER: &str = "urn:visionclaw:room:sha256-12-deadbeefcafe";

    fn did(byte: u8) -> Did {
        Did::parse(format!("did:nostr:{}", format!("{byte:02x}").repeat(32))).unwrap()
    }

    fn admits(settings: &PresenceRoomSettings, room: &str, did: &Did) -> bool {
        ConfiguredRoomAdmission::new(settings.clone())
            .admit(&RoomId::parse(room).unwrap(), did)
            .is_ok()
    }

    #[test]
    fn nothing_configured_is_public_with_the_default_cap() {
        for blank in [None, Some(""), Some("  ")] {
            let s = PresenceRoomSettings::from_values(blank, blank, blank);
            assert_eq!(s.max_members_per_room, 32);
            assert!(admits(&s, ROOM, &did(1)));
        }
    }

    #[test]
    fn a_nonsense_cap_falls_back_to_the_default_and_never_to_no_cap() {
        for (text, cap) in [("8", 8), ("0", 32), ("-1", 32), ("lots", 32)] {
            let s = PresenceRoomSettings::from_values(Some(text), None, None);
            assert_eq!(s.max_members_per_room, cap, "{text}");
        }
    }

    #[test]
    fn a_mistyped_private_room_refuses_everywhere_rather_than_opening_it() {
        let list = format!("{ROOM}, urn:visionclaw:room:board-room");
        let s = PresenceRoomSettings::from_values(None, Some(&list), None);
        assert!(!admits(&s, ROOM, &did(1)));
        assert!(!admits(&s, OTHER, &did(1)));
    }

    #[test]
    fn one_bad_entry_in_the_list_refuses_the_private_room() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rooms.json");
        let good = did(1).to_string();
        for (text, admitted) in [
            (format!(r#"{{"{ROOM}": ["{good}"]}}"#), true),
            (format!(r#"{{"{ROOM}": ["{good}", "npub1abc"]}}"#), false),
            (format!(r#"{{"{ROOM}": ["{good}"], "lobby": []}}"#), false),
            (format!(r#"{{"{OTHER}": ["{good}"]}}"#), false),
            ("[]".to_owned(), false),
        ] {
            std::fs::write(&path, &text).unwrap();
            let s = PresenceRoomSettings::from_values(None, Some(ROOM), path.to_str());
            assert_eq!(admits(&s, ROOM, &did(1)), admitted, "{text}");
            assert!(admits(&s, OTHER, &did(9)), "public room, {text}");
        }
    }
}
