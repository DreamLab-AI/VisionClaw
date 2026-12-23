//! Which key may enter which XR presence room: the configured, first implementation of the
//! [`RoomAdmission`] port (ADR-2157 decision 8). A later one can ask a forum zone or a NIP-29
//! group instead.
//!
//! Whoever is in a room sees the others' names, keys and head and hand movements, so no room is
//! open to a key nobody knows (ADR-2236):
//!
//! * A room named in `PRESENCE_PRIVATE_ROOMS` admits only the keys listed for it in the file
//!   `PRESENCE_ROOM_MEMBERS_FILE` names:
//!
//!   ```json
//!   { "urn:visionclaw:room:sha256-12-0123456789ab": ["did:nostr:<64 hex>"] }
//!   ```
//! * Every other room, the headset's default one included, admits only keys an administrator has
//!   given a role in the [`RoleStore`]. The role an unknown signer falls back to
//!   (`RBAC_DEFAULT_ROLE`) does not count: everybody has that one.
//! * `PRESENCE_ADMIT_ANY_KEY=1` opens those other rooms to any key, for a demonstration. It never
//!   opens a private room.
//!
//! The answer is looked up at each entry and, for each member inside, once a second
//! (`presence_handler`), so a change needs no restart, and a key that loses its place on the list
//! or its role is put out. A source that cannot be read refuses entry at once, and puts out those
//! inside if that lasts for five looks in a row. If `PRESENCE_PRIVATE_ROOMS` itself has an entry
//! that is not a room id, nobody can say which rooms were meant to be private, so every room
//! refuses until it is corrected.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tracing::{error, info, warn};
use visionclaw_xr_presence::{
    ports::{AdmissionFuture, RoomAdmission},
    room::DEFAULT_MAX_MEMBERS,
    Did, RoomError, RoomId,
};

use super::role_store::RoleStore;

/// Comma-separated ids of the rooms that admit only their listed members.
pub const PRIVATE_ROOMS_ENV: &str = "PRESENCE_PRIVATE_ROOMS";
/// Path of the JSON file holding each private room's members.
pub const ROOM_MEMBERS_FILE_ENV: &str = "PRESENCE_ROOM_MEMBERS_FILE";
/// How many members one room holds. Default [`DEFAULT_MAX_MEMBERS`].
pub const MAX_MEMBERS_ENV: &str = "PRESENCE_MAX_MEMBERS_PER_ROOM";
/// `1` or `true` lets any key into every room that is not private. Anything else does not.
pub const ADMIT_ANY_KEY_ENV: &str = "PRESENCE_ADMIT_ANY_KEY";

/// Room id (lower case) to the public keys (lower-case hex) it admits.
type MemberLists = HashMap<String, HashSet<String>>;

/// The presence-room settings an operator controls.
#[derive(Debug, Clone)]
pub struct PresenceRoomSettings {
    /// Cap applied to every room.
    pub max_members_per_room: usize,
    /// The private rooms, or why the setting could not be understood.
    private_rooms: Result<HashSet<String>, String>,
    members_file: Option<PathBuf>,
    /// Whether a room that is not private admits a key without a role.
    admit_any_key: bool,
}

impl PresenceRoomSettings {
    /// Read the settings from the environment, reporting at once anything that will refuse
    /// entry later.
    pub fn from_env() -> Self {
        let var = |name| std::env::var(name).ok();
        let settings = Self::from_values(
            var(MAX_MEMBERS_ENV).as_deref(),
            var(PRIVATE_ROOMS_ENV).as_deref(),
            var(ROOM_MEMBERS_FILE_ENV).as_deref(),
        )
        .admitting_any_key(var(ADMIT_ANY_KEY_ENV).as_deref());
        settings.report();
        settings
    }

    /// As [`Self::from_env`], from values already in hand. Blank is the same as unset. Rooms that
    /// are not private ask for a role; see [`Self::admitting_any_key`].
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
            admit_any_key: false,
        }
    }

    /// Apply a [`ADMIT_ANY_KEY_ENV`] value. Only `1` or `true` opens the rooms: a mistyped value
    /// must not.
    pub fn admitting_any_key(mut self, value: Option<&str>) -> Self {
        let value = value.map(str::trim).unwrap_or_default();
        self.admit_any_key = value == "1" || value.eq_ignore_ascii_case("true");
        let off = value.is_empty() || value == "0" || value.eq_ignore_ascii_case("false");
        if !self.admit_any_key && !off {
            error!("{ADMIT_ANY_KEY_ENV}={value:?} is not 1 or true: XR rooms still ask for a role");
        }
        self
    }

    fn report(&self) {
        if self.admit_any_key {
            warn!(
                "{ADMIT_ANY_KEY_ENV} is set: any key may enter an XR room that is not private, and \
                 see who is there and how they move"
            );
        } else {
            info!("XR rooms that are not private admit only keys with a stored role");
        }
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
                         not private and its list is not used"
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

/// [`RoomAdmission`] from [`PresenceRoomSettings`] and the role store.
#[derive(Clone)]
pub struct ConfiguredRoomAdmission {
    settings: PresenceRoomSettings,
    roles: Option<Arc<RoleStore>>,
}

impl ConfiguredRoomAdmission {
    /// Admission under `settings`. Without `roles` nobody is known, so a room that asks for a
    /// role refuses everyone.
    pub fn new(settings: PresenceRoomSettings, roles: Option<Arc<RoleStore>>) -> Self {
        Self { settings, roles }
    }

    /// A private room: only the keys on its list.
    fn on_the_list(&self, room: &RoomId, key: &str, did: &Did) -> Result<(), RoomError> {
        let lists = self.settings.load_members().map_err(|why| {
            error!(%room, "nobody may enter a private room: {ROOM_MEMBERS_FILE_ENV}: {why}");
            unknown(room)
        })?;
        let member = lists
            .get(key)
            .is_some_and(|keys| keys.contains(&did.pubkey_hex().to_ascii_lowercase()));
        if member {
            Ok(())
        } else {
            warn!(%room, %did, "refusing a key that is not on the private room's list");
            Err(refused(room))
        }
    }

    /// Any other room: only keys with a role of their own. [`RoleStore::get`], not
    /// `effective_role`, which gives every key at least the default.
    async fn holds_a_role(&self, room: &RoomId, did: &Did) -> Result<(), RoomError> {
        let Some(roles) = &self.roles else {
            error!(%room, "nobody may enter: there is no role store to ask");
            return Err(unknown(room));
        };
        match roles.get(did.pubkey_hex()).await {
            Ok(Some(_)) => Ok(()),
            Ok(None) => {
                warn!(%room, %did, "refusing a key that has no role on this server");
                Err(refused(room))
            }
            Err(why) => {
                error!(%room, %did, "refusing a key whose role cannot be read: {why}");
                Err(unknown(room))
            }
        }
    }
}

fn refused(room: &RoomId) -> RoomError {
    RoomError::NotAdmitted {
        room: room.to_string(),
    }
}

fn unknown(room: &RoomId) -> RoomError {
    RoomError::AdmissionUnknown {
        room: room.to_string(),
    }
}

impl RoomAdmission for ConfiguredRoomAdmission {
    fn admit<'a>(&'a self, room: &'a RoomId, did: &'a Did) -> AdmissionFuture<'a> {
        Box::pin(async move {
            let key = room.as_str().to_ascii_lowercase();
            let private = self.settings.private_rooms.as_ref().map_err(|why| {
                error!(%room, "refusing entry: {PRIVATE_ROOMS_ENV}: {why}");
                refused(room)
            })?;
            if private.contains(&key) {
                self.on_the_list(room, &key, did)
            } else if self.settings.admit_any_key {
                Ok(())
            } else {
                self.holds_a_role(room, did).await
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::rbac::UserRole;

    const ROOM: &str = "urn:visionclaw:room:sha256-12-0123456789ab";
    const OTHER: &str = "urn:visionclaw:room:sha256-12-deadbeefcafe";

    fn did(byte: u8) -> Did {
        Did::parse(format!("did:nostr:{}", format!("{byte:02x}").repeat(32))).unwrap()
    }

    async fn no_roles() -> Arc<RoleStore> {
        let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
        Arc::new(RoleStore::new(Arc::new(conn)).await.unwrap())
    }

    async fn admits(settings: &PresenceRoomSettings, room: &str, did: &Did) -> bool {
        ConfiguredRoomAdmission::new(settings.clone(), Some(no_roles().await))
            .admit(&RoomId::parse(room).unwrap(), did)
            .await
            .is_ok()
    }

    #[tokio::test]
    async fn nothing_configured_admits_only_a_key_with_a_role_of_its_own() {
        for blank in [None, Some(""), Some("  ")] {
            let s = PresenceRoomSettings::from_values(blank, blank, blank).admitting_any_key(blank);
            assert_eq!(s.max_members_per_room, 32);
            let roles = no_roles().await;
            let admission = ConfiguredRoomAdmission::new(s, Some(roles.clone()));
            let room = RoomId::parse(OTHER).unwrap();
            let (viewer, stranger) = (did(1), did(2));
            roles
                .set(viewer.pubkey_hex(), UserRole::Viewer, None)
                .await
                .unwrap();
            assert_eq!(admission.admit(&room, &viewer).await, Ok(()));
            assert_eq!(admission.admit(&room, &stranger).await, Err(refused(&room)));
        }
    }

    /// `RBAC_DEFAULT_ROLE=editor` gives every signer a role to act with, not one of its own.
    #[tokio::test]
    async fn the_default_role_of_an_unknown_signer_opens_no_room() {
        let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
        let roles = RoleStore::new_with_default(Arc::new(conn), UserRole::Editor)
            .await
            .unwrap();
        let s = PresenceRoomSettings::from_values(None, None, None);
        let admission = ConfiguredRoomAdmission::new(s, Some(Arc::new(roles)));
        let room = RoomId::parse(OTHER).unwrap();
        assert_eq!(admission.admit(&room, &did(1)).await, Err(refused(&room)));
    }

    #[tokio::test]
    async fn without_a_role_store_nobody_enters() {
        let s = PresenceRoomSettings::from_values(None, None, None);
        let room = RoomId::parse(OTHER).unwrap();
        assert_eq!(
            ConfiguredRoomAdmission::new(s, None)
                .admit(&room, &did(1))
                .await,
            Err(unknown(&room))
        );
    }

    /// A role that cannot be read is not a role: nobody enters on it, and the caller is told
    /// that it is unknown, so that a member inside is not put out for one failed look.
    #[tokio::test]
    async fn a_role_store_that_errors_admits_nobody() {
        let conn = Arc::new(tokio_rusqlite::Connection::open_in_memory().await.unwrap());
        let roles = Arc::new(RoleStore::new(conn.clone()).await.unwrap());
        let viewer = did(1);
        roles
            .set(viewer.pubkey_hex(), UserRole::Viewer, None)
            .await
            .unwrap();
        let s = PresenceRoomSettings::from_values(None, None, None);
        let admission = ConfiguredRoomAdmission::new(s, Some(roles));
        let room = RoomId::parse(OTHER).unwrap();
        assert_eq!(admission.admit(&room, &viewer).await, Ok(()));
        conn.call(|c| c.execute("DROP TABLE user_roles", []))
            .await
            .unwrap();
        assert_eq!(admission.admit(&room, &viewer).await, Err(unknown(&room)));
    }

    #[tokio::test]
    async fn only_a_plain_yes_opens_the_rooms_and_never_a_private_one() {
        for (text, open) in [
            ("1", true),
            (" TRUE ", true),
            ("0", false),
            ("false", false),
            ("yes", false),
            ("2", false),
        ] {
            let s = PresenceRoomSettings::from_values(None, Some(ROOM), None)
                .admitting_any_key(Some(text));
            assert_eq!(admits(&s, OTHER, &did(1)).await, open, "{text}");
            assert!(!admits(&s, ROOM, &did(1)).await, "private, {text}");
        }
    }

    #[test]
    fn a_nonsense_cap_falls_back_to_the_default_and_never_to_no_cap() {
        for (text, cap) in [("8", 8), ("0", 32), ("-1", 32), ("lots", 32)] {
            let s = PresenceRoomSettings::from_values(Some(text), None, None);
            assert_eq!(s.max_members_per_room, cap, "{text}");
        }
    }

    #[tokio::test]
    async fn a_mistyped_private_room_refuses_everywhere_rather_than_opening_it() {
        let list = format!("{ROOM}, urn:visionclaw:room:board-room");
        let s =
            PresenceRoomSettings::from_values(None, Some(&list), None).admitting_any_key(Some("1"));
        assert!(!admits(&s, ROOM, &did(1)).await);
        assert!(!admits(&s, OTHER, &did(1)).await);
    }

    #[tokio::test]
    async fn one_bad_entry_in_the_list_refuses_the_private_room() {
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
            let s = PresenceRoomSettings::from_values(None, Some(ROOM), path.to_str())
                .admitting_any_key(Some("1"));
            assert_eq!(admits(&s, ROOM, &did(1)).await, admitted, "{text}");
            assert!(admits(&s, OTHER, &did(9)).await, "open room, {text}");
        }
    }
}
