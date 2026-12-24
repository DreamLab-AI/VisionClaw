//! Hexagonal port traits — transport-agnostic abstractions injected by each
//! consumer (server uses Nostr + Actix bus, client uses gdext + tokio channels,
//! tests use mocks).

use std::future::Future;
use std::pin::Pin;

use crate::error::{RoomError, SignInError};
use crate::types::{Did, RoomId};

/// The value of `sign_in` in a server's `challenge`: the answer is a NIP-98 event with the tags
/// [`CHALLENGE_TAG`] and [`ROOM_TAG`] (ADR-2264). A challenge without it is from a server that
/// takes a signature naming neither server nor room, which no client may give.
pub const SIGN_IN_NIP98: &str = "nip98";
/// The tag that names the server's challenge, as in NIP-42.
pub const CHALLENGE_TAG: &str = "challenge";
/// The tag that names the room to enter.
pub const ROOM_TAG: &str = "room";

/// A client's answer to the challenge, beside what the server knows that it must name. Nothing in
/// it but `event` comes from the client's proof.
#[derive(Debug, Clone, Copy)]
pub struct RoomSignIn<'a> {
    /// The signed NIP-98 event, in base64.
    pub event: &'a str,
    /// The `http(s)` URL of this socket at the server's own address.
    pub address: &'a str,
    pub room: &'a RoomId,
    /// The challenge sent on this connection.
    pub challenge: &'a str,
}

pub trait IdentityVerifier: Send + Sync {
    /// Who signed `sign_in`, if it was made for this address, this room and this challenge, now,
    /// and has not been used.
    fn verify_sign_in(&self, sign_in: &RoomSignIn<'_>) -> Result<Did, SignInError>;
}

/// What [`RoomAdmission::admit`] resolves to, once the source of truth has been read.
pub type AdmissionFuture<'a> = Pin<Box<dyn Future<Output = Result<(), RoomError>> + Send + 'a>>;

/// Decides whether an identity may enter a room (ADR-2157 decision 8).
///
/// Asked at each entry, with the identity the server **verified**, before the room is created or
/// joined, and again while the member is inside. An implementation that cannot reach its source
/// of truth must refuse: `Ok` means "known to be allowed", never "not known to be forbidden".
pub trait RoomAdmission: Send + Sync {
    /// `Ok(())` admits `did` to `room`; otherwise [`RoomError::NotAdmitted`], or
    /// [`RoomError::AdmissionUnknown`] if the source of truth cannot be read.
    fn admit<'a>(&'a self, room: &'a RoomId, did: &'a Did) -> AdmissionFuture<'a>;
}

pub trait Broadcaster: Send + Sync {
    fn broadcast(&self, room: &RoomId, frame: &[u8]);
}

#[cfg(test)]
pub mod test_doubles {
    use super::*;
    use std::sync::Mutex;

    pub struct MockIdentityVerifier {
        pub answer: Result<Did, SignInError>,
    }

    impl IdentityVerifier for MockIdentityVerifier {
        fn verify_sign_in(&self, _: &RoomSignIn<'_>) -> Result<Did, SignInError> {
            self.answer.clone()
        }
    }

    pub struct ChannelBroadcaster {
        pub frames: Mutex<Vec<(String, Vec<u8>)>>,
    }

    impl ChannelBroadcaster {
        pub fn new() -> Self {
            Self {
                frames: Mutex::new(Vec::new()),
            }
        }
    }

    impl Default for ChannelBroadcaster {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Broadcaster for ChannelBroadcaster {
        fn broadcast(&self, room: &RoomId, frame: &[u8]) {
            self.frames
                .lock()
                .expect("test mutex poisoned")
                .push((room.as_str().to_owned(), frame.to_vec()));
        }
    }
}
