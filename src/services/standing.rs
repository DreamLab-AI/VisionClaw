//! Tells open sockets that somebody's standing may have changed.
//!
//! A socket is admitted once and then checked while it is open
//! (`socket_flow_handler::ws_upgrade`). Whatever can end a caller's standing,
//! a role change, a revoked session key or a logout, calls [`changed`] once it
//! is in force, and every watched socket checks its caller again at once.
//!
//! The signal stays within this process, which is the only one
//! (`utils::sole_process`).

use once_cell::sync::Lazy;
use tokio::sync::watch;

static CHANGES: Lazy<watch::Sender<()>> = Lazy::new(|| watch::Sender::new(()));

/// Somebody's role, session key or session has changed.
pub fn changed() {
    CHANGES.send_replace(());
}

/// Resolves on each later [`changed`]; several in a row may count as one.
pub(crate) fn subscribe() -> watch::Receiver<()> {
    CHANGES.subscribe()
}
