//! Which person asks about candidates, and may they (ADR-2281, points 2 to 4).
//!
//! Every candidate route asks here first, so the order of the checks cannot differ between them:
//!
//! 1. The request is signed (NIP-98), by the person's own key or a session key bound to it
//!    (ADR-2205). Development identities and legacy session tokens prove no key and do not count.
//! 2. The key of a paired headset stands for the human it is paired with.
//! 3. That person has a **stored** role of Editor or above. The default role and the power-user
//!    list do not count, because everybody has the one and the other is no role.
//! 4. The key is not known to be another thing than a person: this server's own, or one that the
//!    corpus roster has as an organisation or an instrument. An agent's key that the roster does
//!    not know and that was given an Editor role cannot be told from a person's.
//!
//! Whoever fails one of these gets the reply of a path that does not exist.
//!
//! What the key of a headset may do is less than what its person may (ADR-2233): it says which
//! device asks and not that the person has agreed. It reads and gives verdicts. Erasing and the
//! routes of administrators need the person's own key, or a session key bound to it.

use std::sync::Arc;

use actix_web::http::header::AUTHORIZATION;
use actix_web::{web, HttpRequest};
use vault_core::roster::{PrincipalKind, Roster};
use visionclaw_candidate::PublicKey;

use crate::middleware::auth::get_authenticated_user;
use crate::models::rbac::UserRole;
use crate::services::corpus_source::CorpusSource;
use crate::services::headset_signer::HeadsetSigner;
use crate::services::nostr_service::NostrService;
use crate::services::role_store::RoleStore;
use crate::utils::auth::nip98_request_url;

/// A person who may use the candidate routes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Caller {
    /// Their own key, also when a headset or a session key signed.
    pub person: PublicKey,
    /// Their stored role: Editor or above.
    pub role: UserRole,
    /// The key of a paired headset signed, and not their own or a session key bound to it.
    pub by_headset: bool,
}

/// Why nobody is let in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NoCaller {
    /// Not signed, or not a person with the role. The caller is not told which.
    NotFound,
    /// Roles, pairings or the roster cannot be read, so nobody can tell.
    Unreadable,
}

/// Where people, headsets and roles are looked up.
pub(super) struct CallerCheck {
    pub roles: Option<Arc<RoleStore>>,
    pub headsets: Option<Arc<HeadsetSigner>>,
    pub corpus: Arc<dyn CorpusSource>,
    pub server_key: Option<String>,
}

impl CallerCheck {
    /// Whom `signer` stands for: the human that a headset is paired with, or else itself.
    pub async fn person_of(&self, signer: &PublicKey) -> Result<PublicKey, NoCaller> {
        let headsets = self.headsets.as_ref().ok_or(NoCaller::Unreadable)?;
        let paired = headsets.store.human_of(signer.as_str()).await;
        match paired.map_err(|_| NoCaller::Unreadable)? {
            Some(human) => key(&human).ok_or(NoCaller::Unreadable),
            None => Ok(signer.clone()),
        }
    }

    /// The person behind the key that signed.
    pub async fn caller(&self, signer: PublicKey) -> Result<Caller, NoCaller> {
        let caller = self.by_role(signer).await?;
        let roster = self.roster().await?;
        if is_a_person(&caller.person, roster.as_ref()) {
            Ok(caller)
        } else {
            Err(NoCaller::NotFound)
        }
    }

    /// The same before the roster is asked, which is in a file of the corpus. Whoever is refused
    /// here is refused there.
    pub async fn by_role(&self, signer: PublicKey) -> Result<Caller, NoCaller> {
        let person = self.person_of(&signer).await?;
        // A key that is paired with itself is the person's own.
        let by_headset = person != signer;
        let roles = self.roles.as_ref().ok_or(NoCaller::Unreadable)?;
        let role = roles.get(person.as_str()).await;
        let role = role
            .map_err(|_| NoCaller::Unreadable)?
            .filter(|role| role.satisfies(UserRole::Editor))
            .ok_or(NoCaller::NotFound)?;
        if self.server_key.as_deref().and_then(key).as_ref() == Some(&person) {
            return Err(NoCaller::NotFound);
        }
        Ok(Caller {
            person,
            role,
            by_headset,
        })
    }

    /// The corpus roster as it is now, for [`is_a_person`].
    pub async fn roster(&self) -> Result<Option<Roster>, NoCaller> {
        let roster = self.corpus.roster().await;
        roster.map_err(|_| NoCaller::Unreadable)
    }
}

/// Whether nothing on `roster` says that `key` is another thing than a person.
pub(super) fn is_a_person(key: &PublicKey, roster: Option<&Roster>) -> bool {
    let known = roster.and_then(|r| r.resolve_did(&Roster::did_of_hex(key.as_str())));
    known.is_none_or(|known| known.kind == PrincipalKind::Human)
}

/// The `Authorization` header, if it is a NIP-98 one.
pub(super) fn nip98_header(req: &HttpRequest) -> Option<&str> {
    let header = req.headers().get(AUTHORIZATION)?.to_str().ok()?;
    header.starts_with("Nostr ").then_some(header)
}

fn key(hex: &str) -> Option<PublicKey> {
    PublicKey::new(hex.trim().to_ascii_lowercase()).ok()
}

/// Whose signature is on `req`; for a session key, the person it is bound to.
pub(super) async fn signer(req: &HttpRequest) -> Result<PublicKey, NoCaller> {
    let header = nip98_header(req).ok_or(NoCaller::NotFound)?;
    // The gate has checked it already, unless it lets reads through unsigned or runs with the
    // development bypass, whose identity is no key. A signature can be checked only once.
    if let Some(checked) = get_authenticated_user(req).and_then(|user| key(&user.pubkey)) {
        return Ok(checked);
    }
    let nostr = req.app_data::<web::Data<NostrService>>();
    let nostr = nostr.ok_or(NoCaller::Unreadable)?;
    let url = nip98_request_url(req);
    let verified = nostr.verify_nip98_identity(header, &url, req.method().as_str(), None);
    let verified = verified.await.map_err(|_| NoCaller::NotFound)?;
    key(&verified.user.pubkey).ok_or(NoCaller::NotFound)
}
