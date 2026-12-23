//! Persisted pubkey → role store for multi-user RBAC (ADR-142).
//!
//! Backs [`crate::models::rbac::UserRole`] with a dedicated `user_roles` SQLite
//! table. The table lives in the same database file as settings (it shares the
//! already-open [`tokio_rusqlite::Connection`]) but is a **separate, isolated
//! table** — deliberately *not* the user-writable `settings` owner layer — so a
//! user cannot escalate their own role through any settings-write endpoint.
//!
//! Identity is the NIP-98-verified pubkey (the user's DID), canonicalised to
//! lowercase hex by [`canonicalise_pubkey`] on **every** path (get/set/remove/
//! bootstrap/lookup) so a mixed-case input always resolves the same row. A
//! process-global handle ([`global_role_store`]) lets `verify_access` resolve
//! roles without threading a new parameter through every call site; it is
//! installed once at startup from `main.rs`.

use std::sync::Arc;

use log::{error, info, warn};
use once_cell::sync::OnceCell;
use rusqlite::{OptionalExtension, TransactionBehavior};
use tokio_rusqlite::Connection;

use crate::models::rbac::UserRole;

/// Environment variable naming the bootstrap Owner pubkey (hex). When set, the
/// pubkey is granted `Owner` on store initialisation if it has no explicit row.
pub const RBAC_OWNER_PUBKEY_ENV: &str = "RBAC_OWNER_PUBKEY";

/// Escape hatch permitting startup with no Owner assigned (legacy single-user
/// deployments where the `POWER_USER_PUBKEYS` → Admin fallback is the intended
/// reality). Without it, [`RoleStore::has_owner`] returning false is a
/// fail-closed startup error (see `main.rs`).
pub const RBAC_ALLOW_OWNERLESS_ENV: &str = "RBAC_ALLOW_OWNERLESS";

/// Role granted to an authenticated pubkey with no explicit assignment.
/// Accepted values: `viewer` (the default when unset or empty: unknown signers
/// read only until an Admin grants a role) and `editor` (an explicit opt-in
/// that lets every signer write the graph, declared by the demo-open and
/// single-tenant profiles). Any other value fails closed to `viewer` with an error
/// log — a typo must never widen access.
pub const RBAC_DEFAULT_ROLE_ENV: &str = "RBAC_DEFAULT_ROLE";

/// Column DDL shared by the initial `CREATE TABLE` and the legacy-migration
/// rebuild. `CHECK`-constrained: `role` is confined to the canonical lattice and
/// `pubkey` to a 64-char lowercase-hex string.
const TABLE_COLUMNS: &str = r#"(
    pubkey      TEXT PRIMARY KEY NOT NULL
                CHECK (length(pubkey) = 64 AND pubkey NOT GLOB '*[^0-9a-f]*'),
    role        TEXT NOT NULL
                CHECK (role IN ('owner','admin','editor','viewer')),
    assigned_by TEXT,
    updated_at  INTEGER NOT NULL DEFAULT (strftime('%s','now'))
)"#;

/// DDL for the append-only role-change audit table. Created idempotently by
/// [`RoleStore::new`] (this store's own scheme: inline DDL guarded by
/// `IF NOT EXISTS`, as for `user_roles`; it has no `migrations/` file).
///
/// `old_role` / `new_role` are the *explicit assignment* before and after;
/// `NULL` means "no explicit assignment" (the pubkey resolves to its ambient
/// default). A revoke therefore records `new_role = NULL`. `actor` is the
/// authenticated caller's pubkey (or a `system` label for non-HTTP changes).
/// A row is written only when `old_role != new_role`.
const AUDIT_TABLE_DDL: &str = r#"CREATE TABLE IF NOT EXISTS role_audit (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    actor     TEXT NOT NULL,
    target    TEXT NOT NULL,
    old_role  TEXT CHECK (old_role IS NULL OR old_role IN ('owner','admin','editor','viewer')),
    new_role  TEXT CHECK (new_role IS NULL OR new_role IN ('owner','admin','editor','viewer')),
    at        INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);
CREATE INDEX IF NOT EXISTS idx_role_audit_target ON role_audit (target, id);"#;

/// DDL for the append-only record of writes to shared facts made with no
/// signed decision. Created idempotently by [`RoleStore::new`] beside
/// `role_audit`, in the same database and by the same inline scheme.
///
/// Three write surfaces change shared facts without a human-signed kind-31403:
/// `POST /api/ingest/writeback`, `POST /api/decisions/record` and the mutating
/// `/api/ontology/*` routes with `/api/ontology/derived`. Whether they should be
/// gated is the owner's decision; until it is made, every successful write
/// through them leaves one row here (see
/// [`crate::middleware::unsigned_write_audit`]). `signed_decision` is the
/// event id of a verified decision the write cited; it is `NULL` for every row
/// today, because none of these routes takes one.
const UNSIGNED_WRITE_AUDIT_DDL: &str = r#"CREATE TABLE IF NOT EXISTS unsigned_write_audit (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    actor           TEXT NOT NULL,
    surface         TEXT NOT NULL,
    method          TEXT NOT NULL,
    path            TEXT NOT NULL,
    status          INTEGER NOT NULL,
    body_sha256     TEXT NOT NULL,
    body_bytes      INTEGER NOT NULL,
    signed_decision TEXT,
    at              INTEGER NOT NULL DEFAULT (strftime('%s','now'))
);"#;

/// One successful write to a shared fact made with no signed decision.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct UnsignedWrite {
    /// Pubkey of the authenticated caller, or `unauthenticated` when no
    /// identity reached the request (never the case on these surfaces today).
    pub actor: String,
    /// Which write surface: `ingest-writeback`, `decisions-record`,
    /// `ontology`, `ontology-derived` or `corpus-reload`.
    pub surface: String,
    /// HTTP method.
    pub method: String,
    /// Path and query string as requested (it names the class, axiom or case).
    pub path: String,
    /// HTTP status of the successful response.
    pub status: u16,
    /// Lowercase hex SHA-256 of the request body the handler read.
    pub body_sha256: String,
    /// Bytes of request body the handler read.
    pub body_bytes: u64,
    /// The verified signed decision the write cited; `None` on every route
    /// recorded today.
    pub signed_decision: Option<String>,
}

/// A stored [`UnsignedWrite`] with its id and time.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct UnsignedWriteRecord {
    /// Monotonic record id.
    pub id: i64,
    /// The write; its fields sit beside `id` and `at` on the wire.
    #[serde(flatten)]
    pub write: UnsignedWrite,
    /// Unix seconds.
    pub at: i64,
}

/// One recorded role change.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RoleAuditRecord {
    /// Monotonic record id.
    pub id: i64,
    /// Pubkey (or system label) that made the change.
    pub actor: String,
    /// Pubkey whose role changed.
    pub target: String,
    /// Explicit role before the change (`None` = unassigned).
    pub old_role: Option<UserRole>,
    /// Explicit role after the change (`None` = assignment removed).
    pub new_role: Option<UserRole>,
    /// Unix seconds.
    pub at: i64,
}

/// Errors from role storage. An unparseable stored role is a *hard error*
/// (`InvalidRole`) — never silently coerced to a default that could grant
/// elevated access.
#[derive(Debug, thiserror::Error)]
pub enum RoleStoreError {
    #[error("role store database error: {0}")]
    Db(#[from] tokio_rusqlite::Error),
    #[error("invalid stored role '{role}' for pubkey {pubkey}")]
    InvalidRole { pubkey: String, role: String },
    #[error("invalid pubkey (must be 64 hex chars): {0}")]
    InvalidPubkey(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("refused: this would remove the last Owner")]
    LastOwner,
    /// ADR-2010: the caller's authority changed between admission and commit.
    ///
    /// The handler resolves the caller's role when the request is admitted, but
    /// the mutation commits later. If a concurrent demotion lands in between,
    /// the request was admitted under authority the caller no longer holds. The
    /// transaction re-reads the caller's role and refuses rather than committing
    /// on the stale value; the client must re-authenticate and retry.
    #[error(
        "refused: caller authority changed during the request \
(admitted as {admission}, now {current}) — re-authenticate and retry"
    )]
    CallerAuthorityChanged {
        admission: UserRole,
        current: UserRole,
    },
}

/// The caller's identity and admission-time authority for a role mutation.
///
/// ADR-2010: passing the resolved `UserRole` alone made the mutation
/// transaction consume authority read *before* the transaction opened. Carrying
/// the pubkey and the power-user flag lets the transaction re-resolve the
/// caller's effective role against the same snapshot it reads the target from,
/// so a concurrent demotion cannot be raced past the lattice check.
#[derive(Debug, Clone)]
pub struct CallerAuthority {
    /// The caller's canonicalised pubkey.
    pub pubkey: String,
    /// Whether the caller is a legacy `POWER_USER_PUBKEYS` member. This is
    /// process configuration rather than stored state, so it is resolved once
    /// by the handler and carried in.
    pub is_power_user: bool,
    /// The effective role the request was admitted under. Retained so a
    /// mid-request change is *reported* rather than silently absorbed.
    pub admission_role: UserRole,
}

impl CallerAuthority {
    /// Build a caller authority from the values the handler already has.
    pub fn new(pubkey: &str, is_power_user: bool, admission_role: UserRole) -> Self {
        Self {
            pubkey: canonicalise_pubkey(pubkey),
            is_power_user,
            admission_role,
        }
    }
}

/// What a successful removal actually did to the target's access.
///
/// ADR-2010: "revoke" is a misnomer for this operation. Deleting the explicit
/// row does not deny the target — it drops them back to whatever the ambient
/// rules grant: `Admin` if they are a legacy power user, otherwise the
/// configured unassigned-signer default (`Viewer` unless overridden). Under an
/// `editor` default, for a target sitting at `Viewer`, removal *raises* their
/// authority. Callers get
/// the post-removal effective role and an explicit statement of whether access
/// was actually reduced, so an operator is never told "revoked" when the user
/// still holds write access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct RemovalOutcome {
    /// Was there an explicit row to remove?
    pub had_explicit_role: bool,
    /// The role the target held before removal, if any.
    pub previous_role: Option<UserRole>,
    /// The effective role the target holds now that the row is gone.
    pub effective_after: UserRole,
    /// True only when the target's effective authority actually decreased.
    /// False means the removal was a no-op or an *increase* — it did not
    /// revoke anything.
    pub authority_reduced: bool,
}

impl RemovalOutcome {
    /// The explicit assignment needed to genuinely deny a target that removal
    /// would not reduce: assign `Viewer`, do not remove the row.
    pub fn revocation_requires_explicit_viewer(&self) -> bool {
        !self.authority_reduced && self.effective_after > UserRole::Viewer
    }
}

/// Canonicalise a pubkey for storage AND lookup: trim + lowercase. This is the
/// **single** function every path uses so mixed-case input hits the same row.
/// It does *not* validate length/charset — that is [`validate_pubkey`], applied
/// only on writes (a lookup of an arbitrary pubkey must not error).
pub fn canonicalise_pubkey(pubkey: &str) -> String {
    pubkey.trim().to_ascii_lowercase()
}

/// Canonicalise and validate a pubkey to canonical 64-char lowercase hex.
fn validate_pubkey(pubkey: &str) -> Result<String, RoleStoreError> {
    let p = canonicalise_pubkey(pubkey);
    if p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(p)
    } else {
        Err(RoleStoreError::InvalidPubkey(pubkey.to_string()))
    }
}

/// A single persisted role assignment, as returned by [`RoleStore::list`].
#[derive(Debug, Clone, serde::Serialize)]
pub struct RoleAssignment {
    pub pubkey: String,
    pub role: UserRole,
    pub assigned_by: Option<String>,
    pub updated_at: i64,
}

/// SQLite-backed store mapping pubkeys to [`UserRole`]s.
pub struct RoleStore {
    conn: Arc<Connection>,
    /// Role for authenticated-but-unassigned pubkeys, resolved once at
    /// construction from [`RBAC_DEFAULT_ROLE_ENV`]. See
    /// [`resolve_default_role`] for the parse/fail-closed rules.
    default_role: UserRole,
}

/// Parse an [`RBAC_DEFAULT_ROLE_ENV`] value into the unassigned-signer
/// default role.
///
/// - `None` (unset) / explicitly empty `""` → `Viewer`, the least-privileged
///   reading role ([`UserRole::default_authenticated`]); empty ≡ unset because
///   compose interpolation produces it
/// - `editor` → `Editor`; `viewer` → `Viewer` (case-insensitive, trimmed)
/// - anything else present — including whitespace-only — → **fail closed** to
///   `Viewer` with an error log. `admin` and `owner` are deliberately rejected
///   here too: an env var must never be able to mass-grant elevated access.
fn parse_default_role(value: Option<&str>) -> UserRole {
    match value {
        None => UserRole::default_authenticated(),
        Some("") => UserRole::default_authenticated(),
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "editor" => UserRole::Editor,
            "viewer" => UserRole::Viewer,
            other => {
                error!(
                    "RBAC: {RBAC_DEFAULT_ROLE_ENV}='{other}' is not one of \
                     'editor'|'viewer'; failing closed to Viewer"
                );
                UserRole::Viewer
            }
        },
    }
}

/// Read and parse [`RBAC_DEFAULT_ROLE_ENV`] from the process environment.
/// A present-but-non-UTF-8 value is a *present invalid* value and fails closed
/// to `Viewer`; it is never treated as an explicit `editor`.
fn resolve_default_role() -> UserRole {
    let value = std::env::var(RBAC_DEFAULT_ROLE_ENV);
    let raw = match &value {
        Ok(v) => Some(Ok(v.as_str())),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => Some(Err(())),
    };
    let (role, line) = default_role_and_source(raw);
    info!("{line}");
    role
}

/// The unassigned-signer default role for a raw [`RBAC_DEFAULT_ROLE_ENV`]
/// value (`None` unset, `Some(Err(()))` not UTF-8), and the one start-up line
/// that states the effective role and where it came from. Compose sets the
/// variable from its own default, other deployments usually leave it unset,
/// so the line is what tells an operator which posture is in force.
pub fn default_role_and_source(raw: Option<Result<&str, ()>>) -> (UserRole, String) {
    match raw {
        None => (
            parse_default_role(None),
            format!(
                "RBAC: unassigned-signer default role is viewer (code default: \
                 {RBAC_DEFAULT_ROLE_ENV} is unset)"
            ),
        ),
        Some(Err(())) => {
            error!(
                "RBAC: {RBAC_DEFAULT_ROLE_ENV} is set but not valid UTF-8; \
                 failing closed to Viewer"
            );
            (
                UserRole::Viewer,
                format!(
                    "RBAC: unassigned-signer default role is viewer (failed closed: \
                     {RBAC_DEFAULT_ROLE_ENV} is not valid UTF-8)"
                ),
            )
        }
        Some(Ok(v)) if v.is_empty() => (
            parse_default_role(Some(v)),
            format!(
                "RBAC: unassigned-signer default role is viewer (code default: \
                 {RBAC_DEFAULT_ROLE_ENV} is empty)"
            ),
        ),
        Some(Ok(v)) => {
            let role = parse_default_role(Some(v));
            let recognised = matches!(v.trim().to_ascii_lowercase().as_str(), "editor" | "viewer");
            let source = if recognised {
                format!("from {RBAC_DEFAULT_ROLE_ENV}={}", v.trim())
            } else {
                format!(
                    "failed closed: {RBAC_DEFAULT_ROLE_ENV}='{}' is not editor or viewer",
                    v.trim()
                )
            };
            (
                role,
                format!(
                    "RBAC: unassigned-signer default role is {} ({source})",
                    role.as_str()
                ),
            )
        }
    }
}

impl RoleStore {
    /// Construct over an already-open connection, ensuring the `user_roles`
    /// table exists **and carries the `CHECK` constraints** — migrating a legacy
    /// (pre-constraint) table by rebuild if necessary.
    pub async fn new(conn: Arc<Connection>) -> Result<Self, tokio_rusqlite::Error> {
        let (migrated, kept, total) = conn
            .call(|c| -> rusqlite::Result<_> {
                // One write transaction over look-then-create: a second
                // process starting on the same file waits, then finds the
                // tables made.
                let tx = write_tx(c)?;
                tx.execute_batch(AUDIT_TABLE_DDL)?;
                tx.execute_batch(UNSIGNED_WRITE_AUDIT_DDL)?;
                let existing_sql: Option<String> = tx
                    .query_row(
                        "SELECT sql FROM sqlite_master WHERE type='table' AND name='user_roles'",
                        [],
                        |r| r.get(0),
                    )
                    .optional()?;

                let outcome = match existing_sql {
                    // Fresh database — create the constrained table.
                    None => {
                        tx.execute_batch(&format!("CREATE TABLE user_roles {TABLE_COLUMNS};"))?;
                        (false, 0i64, 0i64)
                    }
                    // Already constrained — nothing to do.
                    Some(sql) if sql.contains("CHECK") => (false, 0i64, 0i64),
                    // Legacy unconstrained table — rebuild, validating
                    // existing rows (invalid ones are dropped and the
                    // user reverts to the default role — fail closed).
                    Some(_) => {
                        let total: i64 =
                            tx.query_row("SELECT COUNT(*) FROM user_roles", [], |r| r.get(0))?;
                        tx.execute_batch(&format!("CREATE TABLE user_roles_new {TABLE_COLUMNS};"))?;
                        let kept = tx.execute(
                            "INSERT INTO user_roles_new (pubkey, role, assigned_by, updated_at)
                             SELECT lower(pubkey), lower(role), assigned_by, updated_at
                             FROM user_roles
                             WHERE lower(role) IN ('owner','admin','editor','viewer')
                               AND length(pubkey) = 64
                               AND lower(pubkey) NOT GLOB '*[^0-9a-f]*'",
                            [],
                        )? as i64;
                        tx.execute_batch(
                            "DROP TABLE user_roles;
                             ALTER TABLE user_roles_new RENAME TO user_roles;",
                        )?;
                        (true, kept, total)
                    }
                };
                tx.commit()?;
                Ok(outcome)
            })
            .await?;

        if migrated {
            if kept < total {
                warn!(
                    "RBAC: migrated legacy user_roles table to constrained schema; \
                     kept {kept}/{total} rows ({} invalid dropped, reverting to default)",
                    total - kept
                );
            } else {
                info!("RBAC: migrated legacy user_roles table to constrained schema ({kept} rows)");
            }
        }
        let default_role = resolve_default_role();
        Ok(Self { conn, default_role })
    }

    /// Construct with an explicitly supplied unassigned-signer default,
    /// bypassing [`RBAC_DEFAULT_ROLE_ENV`].
    ///
    /// The environment variable is the deployment-time control; this is the
    /// programmatic one, for embedders that configure the posture in code and
    /// for exercising the ADR-2010 removal semantics under both defaults
    /// (removal restores the default, so the default decides whether removing
    /// an assignment reduces authority or raises it).
    pub async fn new_with_default(
        conn: Arc<Connection>,
        default_role: UserRole,
    ) -> Result<Self, tokio_rusqlite::Error> {
        let mut store = Self::new(conn).await?;
        store.default_role = default_role;
        Ok(store)
    }

    /// The role an authenticated-but-unassigned pubkey resolves to, as
    /// configured by [`RBAC_DEFAULT_ROLE_ENV`] at construction.
    pub fn configured_default(&self) -> UserRole {
        self.default_role
    }

    /// Resolve the explicit role for `pubkey`, or `None` if unassigned. A row
    /// whose stored role does not parse is a hard [`RoleStoreError::InvalidRole`].
    pub async fn get(&self, pubkey: &str) -> Result<Option<UserRole>, RoleStoreError> {
        let key = canonicalise_pubkey(pubkey);
        let key_for_err = key.clone();
        let raw: Option<String> = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached("SELECT role FROM user_roles WHERE pubkey = ?1")?;
                let mut rows = stmt.query([key])?;
                match rows.next()? {
                    Some(row) => Ok(Some(row.get::<_, String>(0)?)),
                    None => Ok(None),
                }
            })
            .await?;
        match raw {
            None => Ok(None),
            Some(s) => UserRole::parse(&s)
                .map(Some)
                .ok_or(RoleStoreError::InvalidRole {
                    pubkey: key_for_err,
                    role: s,
                }),
        }
    }

    /// Resolve the *effective* role for an authenticated user.
    ///
    /// Precedence: explicit assignment → `Admin` for legacy power users → else
    /// the configured unassigned-signer default ([`RBAC_DEFAULT_ROLE_ENV`],
    /// `Viewer` unless overridden). **Fails closed** to `Viewer` on any error
    /// (including an invalid stored role) — never up to Admin/power-user.
    pub async fn effective_role(&self, pubkey: &str, is_power_user: bool) -> UserRole {
        match self.get(pubkey).await {
            Ok(Some(role)) => role,
            Ok(None) => {
                if is_power_user {
                    UserRole::Admin
                } else {
                    self.default_role
                }
            }
            Err(e) => {
                error!("RBAC: role lookup failed for {pubkey}: {e}; failing closed to Viewer");
                UserRole::Viewer
            }
        }
    }

    /// Upsert `pubkey`'s role. `pubkey` is validated to canonical 64-hex.
    pub async fn set(
        &self,
        pubkey: &str,
        role: UserRole,
        assigned_by: Option<&str>,
    ) -> Result<UserRole, RoleStoreError> {
        let key = validate_pubkey(pubkey)?;
        let role_str = role.as_str().to_string();
        let assigned_by = assigned_by.map(canonicalise_pubkey);
        let actor = assigned_by.clone().unwrap_or_else(|| "system".to_string());
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                let tx = write_tx(c)?;
                let old = read_role(&tx, &key)?.into_option();
                tx.execute(
                    "INSERT INTO user_roles (pubkey, role, assigned_by, updated_at)
                     VALUES (?1, ?2, ?3, strftime('%s','now'))
                     ON CONFLICT(pubkey) DO UPDATE SET
                        role = excluded.role,
                        assigned_by = excluded.assigned_by,
                        updated_at = excluded.updated_at",
                    rusqlite::params![key, role_str, assigned_by],
                )?;
                record_audit(&tx, &actor, &key, old, Some(role))?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        super::standing::changed();
        Ok(role)
    }

    /// Assign `new_role` to `target`, enforcing the full authorization lattice
    /// **and** the last-Owner invariant **atomically** in one transaction
    /// (Codex round-2): the current-role read, the `can_assign` checks, the
    /// last-Owner count, and the write cannot interleave with a concurrent
    /// mutation.
    pub async fn assign_checked(
        &self,
        target: &str,
        new_role: UserRole,
        caller: &CallerAuthority,
    ) -> Result<UserRole, RoleStoreError> {
        let key = validate_pubkey(target)?;
        let assigned_by = caller.pubkey.clone();
        let new_str = new_role.as_str().to_string();
        let caller = caller.clone();
        let default_role = self.default_role;

        let outcome: TxOutcome = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let tx = write_tx(c)?;

                // ADR-2010: re-resolve the CALLER's authority inside the same
                // transaction that reads the target, so a concurrent demotion
                // cannot be raced past the lattice check below.
                let current = resolve_caller_role_in_tx(&tx, &caller, default_role)?;
                let caller_role = match effective_mutation_authority(caller.admission_role, current)
                {
                    Ok(role) => role,
                    Err(outcome) => return Ok(outcome),
                };
                let caller = caller_role;

                let existing = read_role(&tx, &key)?;
                if let ExistingRole::Invalid(role) = existing {
                    return Ok(TxOutcome::InvalidExisting { pubkey: key, role });
                }
                let existing = existing.into_option();

                // Authorization: caller must be able to assign the NEW role, and
                // (if the target already holds one) their CURRENT role too.
                if !caller.can_assign(new_role) {
                    return Ok(TxOutcome::Forbidden(format!(
                        "{caller} may not assign role {new_role}"
                    )));
                }
                if let Some(ex) = existing {
                    if !caller.can_assign(ex) {
                        return Ok(TxOutcome::Forbidden(format!(
                            "{caller} may not modify a user currently holding {ex}"
                        )));
                    }
                }

                // Last-Owner invariant: demoting the sole Owner is refused.
                if existing == Some(UserRole::Owner) && new_role != UserRole::Owner {
                    let owners: i64 = tx.query_row(
                        "SELECT COUNT(*) FROM user_roles WHERE role = 'owner'",
                        [],
                        |r| r.get(0),
                    )?;
                    if owners <= 1 {
                        return Ok(TxOutcome::LastOwner);
                    }
                }

                tx.execute(
                    "INSERT INTO user_roles (pubkey, role, assigned_by, updated_at)
                     VALUES (?1, ?2, ?3, strftime('%s','now'))
                     ON CONFLICT(pubkey) DO UPDATE SET
                        role = excluded.role,
                        assigned_by = excluded.assigned_by,
                        updated_at = excluded.updated_at",
                    rusqlite::params![key, new_str, assigned_by],
                )?;
                record_audit(&tx, &assigned_by, &key, existing, Some(new_role))?;
                tx.commit()?;
                Ok(TxOutcome::Ok)
            })
            .await?;

        super::standing::changed();
        outcome.into_result(new_role)
    }

    /// Remove an explicit assignment, enforcing `can_assign` on the current role
    /// and the last-Owner invariant, atomically.
    ///
    /// ADR-2010 — **removal is not revocation.** Deleting the row drops the
    /// target to their ambient authority: `Admin` if they are a legacy power
    /// user, otherwise the configured unassigned-signer default. The returned
    /// [`RemovalOutcome`] states the post-removal effective role and whether
    /// authority actually fell, so an operator is never told "revoked" when the
    /// user still holds write access. To genuinely deny a target, assign
    /// `Viewer` explicitly — see
    /// [`RemovalOutcome::revocation_requires_explicit_viewer`].
    ///
    /// `target_is_power_user` is process configuration the store cannot read,
    /// so the caller supplies it; it decides the post-removal effective role.
    pub async fn remove_checked(
        &self,
        target: &str,
        target_is_power_user: bool,
        caller: &CallerAuthority,
    ) -> Result<RemovalOutcome, RoleStoreError> {
        let key = canonicalise_pubkey(target);
        let actor = caller.pubkey.clone();
        let caller = caller.clone();
        let default_role = self.default_role;

        let outcome: TxRemoval = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let tx = write_tx(c)?;

                // ADR-2010: caller authority is re-read inside the transaction.
                let current = resolve_caller_role_in_tx(&tx, &caller, default_role)?;
                let caller_role = match effective_mutation_authority(caller.admission_role, current)
                {
                    Ok(role) => role,
                    Err(outcome) => return Ok(TxRemoval::Other(outcome)),
                };
                let caller = caller_role;

                let existing = read_role(&tx, &key)?;
                if let ExistingRole::Invalid(role) = existing {
                    return Ok(TxRemoval::Other(TxOutcome::InvalidExisting {
                        pubkey: key,
                        role,
                    }));
                }
                let existing = existing.into_option();
                let Some(ex) = existing else {
                    // Nothing to remove — a no-op, not a revocation.
                    return Ok(TxRemoval::Removed {
                        previous_role: None,
                    });
                };
                if !caller.can_assign(ex) {
                    return Ok(TxRemoval::Other(TxOutcome::Forbidden(format!(
                        "{caller} may not remove the assignment of a user currently holding {ex}"
                    ))));
                }
                if ex == UserRole::Owner {
                    let owners: i64 = tx.query_row(
                        "SELECT COUNT(*) FROM user_roles WHERE role = 'owner'",
                        [],
                        |r| r.get(0),
                    )?;
                    if owners <= 1 {
                        return Ok(TxRemoval::Other(TxOutcome::LastOwner));
                    }
                }
                tx.execute("DELETE FROM user_roles WHERE pubkey = ?1", [&key])?;
                record_audit(&tx, &actor, &key, Some(ex), None)?;
                tx.commit()?;
                Ok(TxRemoval::Removed {
                    previous_role: Some(ex),
                })
            })
            .await?;

        super::standing::changed();
        let previous_role = match outcome {
            TxRemoval::Removed { previous_role } => previous_role,
            TxRemoval::Other(other) => {
                return Err(other.into_result(UserRole::Viewer).unwrap_err())
            }
        };

        let effective_after = if target_is_power_user {
            UserRole::Admin
        } else {
            self.default_role
        };
        Ok(RemovalOutcome {
            had_explicit_role: previous_role.is_some(),
            previous_role,
            effective_after,
            authority_reduced: previous_role.is_some_and(|prev| effective_after < prev),
        })
    }

    /// Audit records for `target`, oldest first. A retried revoke or an
    /// assignment that leaves the role unchanged writes no record (nothing
    /// changed), so these records chain: each `old_role` equals the previous
    /// record's `new_role`.
    pub async fn audit_for(&self, target: &str) -> Result<Vec<RoleAuditRecord>, RoleStoreError> {
        let key = canonicalise_pubkey(target);
        let rows = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare(
                    "SELECT id, actor, target, old_role, new_role, at
                     FROM role_audit WHERE target = ?1 ORDER BY id",
                )?;
                let rows = stmt.query_map([key], audit_record)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await?;
        Ok(rows)
    }

    /// One page of role changes, newest first: at most `limit` records, only
    /// those older than record `before` when given, only `target`'s when given.
    /// The records that follow are those before the last one returned.
    ///
    /// # Errors
    /// [`RoleStoreError::InvalidPubkey`] when `target` is not a 64-hex pubkey.
    pub async fn audit_page(
        &self,
        target: Option<&str>,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<RoleAuditRecord>, RoleStoreError> {
        let target = target.map(validate_pubkey).transpose()?;
        let rows = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT id, actor, target, old_role, new_role, at
                     FROM role_audit
                     WHERE (?1 IS NULL OR target = ?1) AND (?2 IS NULL OR id < ?2)
                     ORDER BY id DESC LIMIT ?3",
                )?;
                let rows =
                    stmt.query_map(rusqlite::params![target, before, limit], audit_record)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await?;
        Ok(rows)
    }

    /// Append one [`UnsignedWrite`] to the audit table.
    pub async fn record_unsigned_write(&self, write: UnsignedWrite) -> Result<(), RoleStoreError> {
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                c.execute(
                    "INSERT INTO unsigned_write_audit
                     (actor, surface, method, path, status, body_sha256, body_bytes, signed_decision)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    rusqlite::params![
                        write.actor,
                        write.surface,
                        write.method,
                        write.path,
                        write.status,
                        write.body_sha256,
                        write.body_bytes as i64,
                        write.signed_decision,
                    ],
                )?;
                Ok(())
            })
            .await?;
        Ok(())
    }

    /// One page of recorded [`UnsignedWrite`]s, newest first: at most `limit`,
    /// only those older than record `before` when given. The records that
    /// follow are those before the last one returned.
    pub async fn unsigned_writes(
        &self,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<UnsignedWriteRecord>, RoleStoreError> {
        let rows = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT id, actor, surface, method, path, status, body_sha256, body_bytes,
                            signed_decision, at
                     FROM unsigned_write_audit
                     WHERE ?1 IS NULL OR id < ?1
                     ORDER BY id DESC LIMIT ?2",
                )?;
                let rows = stmt
                    .query_map(rusqlite::params![before, limit], |r| {
                        Ok(UnsignedWriteRecord {
                            id: r.get(0)?,
                            write: UnsignedWrite {
                                actor: r.get(1)?,
                                surface: r.get(2)?,
                                method: r.get(3)?,
                                path: r.get(4)?,
                                status: r.get(5)?,
                                body_sha256: r.get(6)?,
                                body_bytes: r.get::<_, i64>(7)? as u64,
                                signed_decision: r.get(8)?,
                            },
                            at: r.get(9)?,
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .await?;
        Ok(rows)
    }

    /// Whether any pubkey currently holds `Owner`. Used by the startup lockout
    /// guard.
    pub async fn has_owner(&self) -> Result<bool, RoleStoreError> {
        let exists: i64 = self
            .conn
            .call(|c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM user_roles WHERE role = 'owner')",
                )?;
                let mut rows = stmt.query([])?;
                match rows.next()? {
                    Some(row) => Ok(row.get::<_, i64>(0)?),
                    None => Ok(0),
                }
            })
            .await?;
        Ok(exists != 0)
    }

    /// List every explicit assignment, most-recently-updated first.
    pub async fn list(&self) -> Result<Vec<RoleAssignment>, RoleStoreError> {
        let rows = self
            .conn
            .call(|c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare_cached(
                    "SELECT pubkey, role, assigned_by, updated_at
                     FROM user_roles ORDER BY updated_at DESC",
                )?;
                let mapped = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })?;
                let mut out = Vec::new();
                for r in mapped {
                    out.push(r?);
                }
                Ok(out)
            })
            .await?;

        let mut assignments = Vec::with_capacity(rows.len());
        for (pubkey, role, assigned_by, updated_at) in rows {
            let role = UserRole::parse(&role).ok_or_else(|| RoleStoreError::InvalidRole {
                pubkey: pubkey.clone(),
                role,
            })?;
            assignments.push(RoleAssignment {
                pubkey,
                role,
                assigned_by,
                updated_at,
            });
        }
        Ok(assignments)
    }

    /// Give `key` (canonical hex) `role` only if it has no explicit role, with
    /// its audit record, in one transaction; `true` when it did. A role another
    /// process assigned first stands.
    async fn assign_if_unassigned(
        &self,
        key: &str,
        role: UserRole,
        assigned_by: &'static str,
    ) -> Result<bool, RoleStoreError> {
        let target = key.to_string();
        let existing = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let tx = write_tx(c)?;
                let existing = read_role(&tx, &target)?;
                if matches!(existing, ExistingRole::None) {
                    tx.execute(
                        "INSERT INTO user_roles (pubkey, role, assigned_by, updated_at)
                         VALUES (?1, ?2, ?3, strftime('%s','now'))",
                        rusqlite::params![target, role.as_str(), assigned_by],
                    )?;
                    record_audit(&tx, assigned_by, &target, None, Some(role))?;
                    tx.commit()?;
                }
                Ok(existing)
            })
            .await?;
        match existing {
            ExistingRole::None => Ok(true),
            ExistingRole::Some(_) => Ok(false),
            ExistingRole::Invalid(role) => Err(RoleStoreError::InvalidRole {
                pubkey: key.to_string(),
                role,
            }),
        }
    }

    /// Grant `Owner` to the pubkey named by [`RBAC_OWNER_PUBKEY_ENV`] if it has
    /// no explicit role yet. Idempotent; a no-op when the env var is unset.
    pub async fn bootstrap_owner_from_env(&self) -> Result<(), RoleStoreError> {
        let Ok(owner) = std::env::var(RBAC_OWNER_PUBKEY_ENV) else {
            return Ok(());
        };
        if owner.trim().is_empty() {
            return Ok(());
        }
        match validate_pubkey(&owner) {
            Ok(key) => {
                if self
                    .assign_if_unassigned(&key, UserRole::Owner, "bootstrap:env")
                    .await?
                {
                    info!("RBAC: bootstrapped Owner role for {key} from {RBAC_OWNER_PUBKEY_ENV}");
                }
                Ok(())
            }
            Err(_) => {
                warn!(
                    "RBAC: {RBAC_OWNER_PUBKEY_ENV} is not a valid 64-hex pubkey ('{owner}'); skipping Owner bootstrap"
                );
                Ok(())
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Transaction helpers
// ---------------------------------------------------------------------------

/// Open a transaction that will write, taking SQLite's write lock at once.
///
/// Another process may hold the same file open (a second server, or a
/// deployment overlapping its predecessor). A deferred transaction that reads
/// and then writes fails at once with `SQLITE_BUSY` when another process
/// commits in between, whatever the busy timeout, because its snapshot is
/// stale. Taking the lock first makes the second writer wait for the first (up
/// to the connection's busy timeout) and read what it committed.
fn write_tx(c: &mut rusqlite::Connection) -> rusqlite::Result<rusqlite::Transaction<'_>> {
    c.transaction_with_behavior(TransactionBehavior::Immediate)
}

/// Read one `role_audit` row selected as `id, actor, target, old_role,
/// new_role, at`. The table's `CHECK` admits only the four role names and NULL.
fn audit_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<RoleAuditRecord> {
    let role = |i: usize| -> rusqlite::Result<Option<UserRole>> {
        Ok(row
            .get::<_, Option<String>>(i)?
            .as_deref()
            .and_then(UserRole::parse))
    };
    Ok(RoleAuditRecord {
        id: row.get(0)?,
        actor: row.get(1)?,
        target: row.get(2)?,
        old_role: role(3)?,
        new_role: role(4)?,
        at: row.get(5)?,
    })
}

/// Append a role-change record inside the caller's open transaction, so the
/// role update and its audit row commit or roll back together. No row is
/// written when the role is unchanged (`old == new`).
fn record_audit(
    tx: &rusqlite::Transaction<'_>,
    actor: &str,
    target: &str,
    old: Option<UserRole>,
    new: Option<UserRole>,
) -> rusqlite::Result<()> {
    if old == new {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO role_audit (actor, target, old_role, new_role, at)
         VALUES (?1, ?2, ?3, ?4, strftime('%s','now'))",
        rusqlite::params![
            actor,
            target,
            old.map(|r| r.as_str()),
            new.map(|r| r.as_str())
        ],
    )?;
    Ok(())
}

/// The current role of a target row as read inside a transaction.
enum ExistingRole {
    None,
    Some(UserRole),
    Invalid(String),
}

impl ExistingRole {
    fn into_option(self) -> Option<UserRole> {
        match self {
            ExistingRole::Some(r) => Some(r),
            _ => None,
        }
    }
}

/// Read a target's role within a transaction, classifying an unparseable stored
/// value as `Invalid` (a hard error surfaced to the caller).
fn read_role(tx: &rusqlite::Transaction<'_>, pubkey: &str) -> rusqlite::Result<ExistingRole> {
    let raw: Option<String> = tx
        .query_row(
            "SELECT role FROM user_roles WHERE pubkey = ?1",
            [pubkey],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match raw {
        None => ExistingRole::None,
        Some(s) => match UserRole::parse(&s) {
            Some(r) => ExistingRole::Some(r),
            None => ExistingRole::Invalid(s),
        },
    })
}

/// Resolve the caller's effective role from *inside* an open transaction
/// (ADR-2010).
///
/// Applies exactly the precedence [`RoleStore::effective_role`] uses — explicit
/// assignment, then `Admin` for a legacy power user, then the configured
/// unassigned default — but against the transaction's snapshot, so the value
/// cannot be stale by the time the write commits. An unparseable stored role
/// fails closed to `Viewer`, matching the async path: a corrupt row must never
/// widen the caller's authority.
fn resolve_caller_role_in_tx(
    tx: &rusqlite::Transaction<'_>,
    caller: &CallerAuthority,
    default_role: UserRole,
) -> rusqlite::Result<UserRole> {
    Ok(match read_role(tx, &caller.pubkey)? {
        ExistingRole::Some(role) => role,
        ExistingRole::Invalid(role) => {
            error!(
                "RBAC: caller {} has invalid stored role '{role}'; failing closed to Viewer",
                caller.pubkey
            );
            UserRole::Viewer
        }
        ExistingRole::None => {
            if caller.is_power_user {
                UserRole::Admin
            } else {
                default_role
            }
        }
    })
}

/// The authority a mutation may act under, given admission-time and
/// in-transaction readings (ADR-2010).
///
/// * A **demotion** (current < admission) aborts: the request was admitted on
///   authority the caller no longer holds.
/// * A **promotion** (current > admission) does not escalate: the mutation is
///   still bound by the admission role, so winning a race cannot grant a
///   privilege the request was not admitted for.
/// * Unchanged authority proceeds normally.
fn effective_mutation_authority(
    admission: UserRole,
    current: UserRole,
) -> Result<UserRole, TxOutcome> {
    if current < admission {
        Err(TxOutcome::CallerChanged { admission, current })
    } else {
        Ok(admission)
    }
}

/// Outcome of the removal transaction: either the row was removed (carrying the
/// role it held) or the transaction refused, in which case the shared
/// [`TxOutcome`] mapping applies.
enum TxRemoval {
    Removed { previous_role: Option<UserRole> },
    Other(TxOutcome),
}

/// Outcome of a transactional check+mutate, mapped to [`RoleStoreError`] outside
/// the `conn.call` closure (whose error type cannot carry our variants).
enum TxOutcome {
    Ok,
    Forbidden(String),
    LastOwner,
    InvalidExisting {
        pubkey: String,
        role: String,
    },
    /// ADR-2010: the caller's in-transaction role is weaker than the role the
    /// request was admitted under.
    CallerChanged {
        admission: UserRole,
        current: UserRole,
    },
}

impl TxOutcome {
    fn into_result(self, ok_role: UserRole) -> Result<UserRole, RoleStoreError> {
        match self {
            TxOutcome::Ok => Ok(ok_role),
            TxOutcome::Forbidden(m) => Err(RoleStoreError::Forbidden(m)),
            TxOutcome::LastOwner => Err(RoleStoreError::LastOwner),
            TxOutcome::InvalidExisting { pubkey, role } => {
                Err(RoleStoreError::InvalidRole { pubkey, role })
            }
            TxOutcome::CallerChanged { admission, current } => {
                Err(RoleStoreError::CallerAuthorityChanged { admission, current })
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Process-global handle
// ---------------------------------------------------------------------------

static GLOBAL_ROLE_STORE: OnceCell<Arc<RoleStore>> = OnceCell::new();

/// Install the process-global [`RoleStore`]. Called once at startup.
pub fn set_global_role_store(store: Arc<RoleStore>) -> Result<(), Arc<RoleStore>> {
    GLOBAL_ROLE_STORE.set(store)
}

/// Fetch the process-global [`RoleStore`], if installed.
pub fn global_role_store() -> Option<Arc<RoleStore>> {
    GLOBAL_ROLE_STORE.get().cloned()
}

#[cfg(test)]
mod tests {
    /// Finding 5 (independent review, 2026-12-21): one start-up line states
    /// the effective unassigned-signer default and where it came from, so a
    /// compose deployment (whose file sets `editor`) and one that leaves the
    /// variable unset (`viewer`) are told apart in the log.
    #[test]
    fn the_default_role_line_names_the_role_and_its_source() {
        let cases: [(Option<Result<&str, ()>>, UserRole, &str); 7] = [
            (
                None,
                UserRole::Viewer,
                "viewer (code default: RBAC_DEFAULT_ROLE is unset)",
            ),
            (
                Some(Ok("")),
                UserRole::Viewer,
                "viewer (code default: RBAC_DEFAULT_ROLE is empty)",
            ),
            (
                Some(Ok("editor")),
                UserRole::Editor,
                "editor (from RBAC_DEFAULT_ROLE=editor)",
            ),
            (
                Some(Ok(" Viewer ")),
                UserRole::Viewer,
                "viewer (from RBAC_DEFAULT_ROLE=Viewer)",
            ),
            (
                Some(Ok("admin")),
                UserRole::Viewer,
                "viewer (failed closed: RBAC_DEFAULT_ROLE='admin' is not editor or viewer)",
            ),
            (
                Some(Ok("  ")),
                UserRole::Viewer,
                "viewer (failed closed: RBAC_DEFAULT_ROLE='' is not editor or viewer)",
            ),
            (
                Some(Err(())),
                UserRole::Viewer,
                "viewer (failed closed: RBAC_DEFAULT_ROLE is not valid UTF-8)",
            ),
        ];
        for (raw, role, tail) in cases {
            let (got, line) = default_role_and_source(raw);
            assert_eq!(got, role, "{raw:?}");
            assert_eq!(
                line,
                format!("RBAC: unassigned-signer default role is {tail}")
            );
        }
    }

    use super::*;

    const PK_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const PK_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const PK_PU: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
    // Same key as PK_A but upper-case, to prove canonicalisation.
    const PK_A_UPPER: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    async fn mem_store() -> RoleStore {
        let conn = Connection::open_in_memory()
            .await
            .expect("open in-memory db");
        RoleStore::new(Arc::new(conn)).await.expect("create table")
    }

    /// Give `pubkey` an explicit `role` row and return the matching
    /// [`CallerAuthority`]. ADR-2010: the admission role must be derivable from
    /// what the transaction can read, so a test caller needs a real row (or the
    /// power-user flag) — an admission role conjured from nothing is exactly
    /// the stale authority the store now refuses.
    async fn caller_with_role(store: &RoleStore, pubkey: &str, role: UserRole) -> CallerAuthority {
        store
            .set(pubkey, role, None)
            .await
            .expect("seed caller row");
        CallerAuthority::new(pubkey, false, role)
    }

    /// A caller whose authority comes from the legacy power-user list rather
    /// than a stored row.
    fn power_user_caller(pubkey: &str) -> CallerAuthority {
        CallerAuthority::new(pubkey, true, UserRole::Admin)
    }

    #[tokio::test]
    async fn unassigned_user_gets_viewer_default() {
        let store = mem_store().await;
        assert_eq!(store.get(PK_A).await.unwrap(), None);
        assert_eq!(store.effective_role(PK_A, false).await, UserRole::Viewer);
    }

    #[test]
    fn default_role_parse_lattice() {
        // Unset and explicitly-empty give the least-privileged reading role:
        // Editor and above must be granted (empty ≡ unset under compose
        // interpolation).
        assert_eq!(parse_default_role(None), UserRole::Viewer);
        assert_eq!(parse_default_role(Some("")), UserRole::Viewer);
        // Explicit values, case-insensitive.
        assert_eq!(parse_default_role(Some("editor")), UserRole::Editor);
        assert_eq!(parse_default_role(Some("Viewer")), UserRole::Viewer);
        assert_eq!(parse_default_role(Some(" viewer ")), UserRole::Viewer);
        // Present-but-garbage fails CLOSED to Viewer — an env var must never
        // widen access. Whitespace-only is present garbage, not "unset".
        assert_eq!(parse_default_role(Some("  ")), UserRole::Viewer);
        assert_eq!(parse_default_role(Some("admin")), UserRole::Viewer);
        assert_eq!(parse_default_role(Some("owner")), UserRole::Viewer);
        assert_eq!(parse_default_role(Some("banana")), UserRole::Viewer);
    }

    #[tokio::test]
    async fn unassigned_default_is_store_configured_not_hardcoded() {
        // The store's Ok(None) branch must consult the constructed default,
        // not UserRole::default_authenticated() directly.
        let conn = Connection::open_in_memory().await.expect("open db");
        let mut store = RoleStore::new(Arc::new(conn)).await.expect("create");
        store.default_role = UserRole::Viewer;
        assert_eq!(store.effective_role(PK_A, false).await, UserRole::Viewer);
        assert_eq!(store.configured_default(), UserRole::Viewer);
        // Power-user precedence is unaffected by the default.
        assert_eq!(store.effective_role(PK_PU, true).await, UserRole::Admin);
        // An explicit assignment still wins over the default.
        store.set(PK_A, UserRole::Editor, None).await.unwrap();
        assert_eq!(store.effective_role(PK_A, false).await, UserRole::Editor);
    }

    #[tokio::test]
    async fn power_user_without_row_maps_to_admin() {
        let store = mem_store().await;
        assert_eq!(store.effective_role(PK_PU, true).await, UserRole::Admin);
    }

    #[tokio::test]
    async fn explicit_role_overrides_power_user_flag() {
        let store = mem_store().await;
        store
            .set(PK_PU, UserRole::Viewer, Some(PK_A))
            .await
            .unwrap();
        assert_eq!(store.effective_role(PK_PU, true).await, UserRole::Viewer);
    }

    #[tokio::test]
    async fn set_get_roundtrip_and_upsert() {
        let store = mem_store().await;
        store.set(PK_A, UserRole::Admin, Some(PK_B)).await.unwrap();
        assert_eq!(store.get(PK_A).await.unwrap(), Some(UserRole::Admin));
        store.set(PK_A, UserRole::Editor, Some(PK_B)).await.unwrap();
        assert_eq!(store.get(PK_A).await.unwrap(), Some(UserRole::Editor));
    }

    #[tokio::test]
    async fn mixed_case_pubkey_hits_same_row() {
        let store = mem_store().await;
        // Store under upper-case, read under lower-case (and vice versa).
        store.set(PK_A_UPPER, UserRole::Viewer, None).await.unwrap();
        assert_eq!(store.get(PK_A).await.unwrap(), Some(UserRole::Viewer));
        assert_eq!(
            store.effective_role(PK_A, true).await,
            UserRole::Viewer,
            "canonicalised lookup must find the explicit Viewer row"
        );
        // Only one row exists — the two cases did not create duplicates.
        assert_eq!(store.list().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn remove_reverts_to_default() {
        let store = mem_store().await;
        store.set(PK_A, UserRole::Editor, None).await.unwrap();
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;
        let first = store.remove_checked(PK_A, false, &caller).await.unwrap();
        assert!(first.had_explicit_role);
        assert_eq!(first.previous_role, Some(UserRole::Editor));
        assert_eq!(store.get(PK_A).await.unwrap(), None);

        let second = store.remove_checked(PK_A, false, &caller).await.unwrap();
        assert!(!second.had_explicit_role, "second removal is a no-op");
        assert!(!second.authority_reduced);
    }

    #[tokio::test]
    async fn list_returns_all_assignments() {
        let store = mem_store().await;
        store.set(PK_A, UserRole::Owner, None).await.unwrap();
        store.set(PK_B, UserRole::Viewer, Some(PK_A)).await.unwrap();
        let all = store.list().await.unwrap();
        assert_eq!(all.len(), 2);
        assert!(all
            .iter()
            .any(|r| r.pubkey == PK_A && r.role == UserRole::Owner));
        assert!(all
            .iter()
            .any(|r| r.pubkey == PK_B && r.role == UserRole::Viewer));
    }

    #[tokio::test]
    async fn has_owner_tracks_owner_presence() {
        let store = mem_store().await;
        assert!(!store.has_owner().await.unwrap());
        store.set(PK_A, UserRole::Admin, None).await.unwrap();
        assert!(!store.has_owner().await.unwrap(), "Admin is not Owner");
        store.set(PK_B, UserRole::Owner, None).await.unwrap();
        assert!(store.has_owner().await.unwrap());
    }

    #[tokio::test]
    async fn set_rejects_non_hex_pubkey() {
        let store = mem_store().await;
        let err = store.set("not-a-hex-pubkey", UserRole::Editor, None).await;
        assert!(matches!(err, Err(RoleStoreError::InvalidPubkey(_))));
    }

    #[tokio::test]
    async fn demoting_last_owner_is_rejected() {
        let store = mem_store().await;
        store.set(PK_A, UserRole::Owner, None).await.unwrap();
        // Owner demotes themselves → refused (they are the last Owner).
        let self_caller = CallerAuthority::new(PK_A, false, UserRole::Owner);
        let err = store
            .assign_checked(PK_A, UserRole::Admin, &self_caller)
            .await;
        assert!(matches!(err, Err(RoleStoreError::LastOwner)));
        // Removing the last Owner's assignment is likewise refused.
        let rev = store.remove_checked(PK_A, false, &self_caller).await;
        assert!(matches!(rev, Err(RoleStoreError::LastOwner)));
        // With a second Owner, demotion of the first is allowed.
        let other_owner = caller_with_role(&store, PK_B, UserRole::Owner).await;
        assert_eq!(
            store
                .assign_checked(PK_A, UserRole::Admin, &other_owner)
                .await
                .unwrap(),
            UserRole::Admin
        );
    }

    #[tokio::test]
    async fn assign_checked_enforces_can_assign() {
        let store = mem_store().await;
        let admin = caller_with_role(&store, PK_B, UserRole::Admin).await;
        // An Admin cannot mint an Admin/Owner.
        assert!(matches!(
            store.assign_checked(PK_A, UserRole::Admin, &admin).await,
            Err(RoleStoreError::Forbidden(_))
        ));
        // ...but can grant Editor.
        assert_eq!(
            store
                .assign_checked(PK_A, UserRole::Editor, &admin)
                .await
                .unwrap(),
            UserRole::Editor
        );
        // A power-user caller with no stored row reaches the same Admin
        // authority through the legacy fallback.
        let legacy = power_user_caller(PK_PU);
        assert_eq!(
            store
                .assign_checked(PK_A, UserRole::Viewer, &legacy)
                .await
                .unwrap(),
            UserRole::Viewer
        );
    }

    #[tokio::test]
    async fn check_constraint_rejects_unknown_role() {
        let store = mem_store().await;
        let bad = store
            .conn
            .call(|c| -> rusqlite::Result<_> {
                c.execute(
                    "INSERT INTO user_roles (pubkey, role) VALUES (?1, 'superuser')",
                    [PK_A],
                )?;
                Ok(())
            })
            .await;
        assert!(bad.is_err(), "CHECK constraint must reject an unknown role");
    }

    #[tokio::test]
    async fn invalid_stored_role_is_hard_error_and_fails_closed() {
        // Legacy/corrupt table WITHOUT the CHECK, with a bad role. new() must
        // migrate it (dropping the invalid row), so the corrupt role cannot
        // survive; get() then returns None and effective_role is the default.
        let conn = Connection::open_in_memory().await.unwrap();
        conn.call(|c| -> rusqlite::Result<_> {
            c.execute_batch(
                "CREATE TABLE user_roles (pubkey TEXT PRIMARY KEY, role TEXT, \
                 assigned_by TEXT, updated_at INTEGER DEFAULT 0);",
            )?;
            Ok(())
        })
        .await
        .unwrap();
        let key = PK_A.to_string();
        conn.call(move |c| -> rusqlite::Result<_> {
            c.execute(
                "INSERT INTO user_roles (pubkey, role) VALUES (?1, 'superuser')",
                [key],
            )?;
            Ok(())
        })
        .await
        .unwrap();

        let store = RoleStore::new(Arc::new(conn)).await.unwrap();
        // Migration dropped the invalid row (fail closed) — no corrupt role
        // survives, and the user reverts to the default.
        assert_eq!(store.get(PK_A).await.unwrap(), None);
        assert_eq!(store.effective_role(PK_A, true).await, UserRole::Admin);
        assert!(store.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn legacy_table_migration_applies_constraints() {
        // A legacy table with a MIX of valid and invalid rows: valid ones are
        // preserved (canonicalised), invalid ones dropped, and the rebuilt table
        // enforces the CHECK afterwards.
        let conn = Connection::open_in_memory().await.unwrap();
        conn.call(|c| -> rusqlite::Result<_> {
            c.execute_batch(
                "CREATE TABLE user_roles (pubkey TEXT PRIMARY KEY, role TEXT, \
                 assigned_by TEXT, updated_at INTEGER DEFAULT 0);
                 INSERT INTO user_roles (pubkey, role) VALUES
                    ('AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA','owner'),
                    ('short','admin'),
                    ('dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd','bogus');",
            )?;
            Ok(())
        })
        .await
        .unwrap();

        let store = RoleStore::new(Arc::new(conn)).await.unwrap();
        // Only the valid Owner survived, canonicalised to lowercase.
        let all = store.list().await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].role, UserRole::Owner);
        assert_eq!(all[0].pubkey, PK_A);
        assert!(store.has_owner().await.unwrap());
        // The rebuilt table enforces the CHECK.
        let bad = store
            .conn
            .call(|c| -> rusqlite::Result<_> {
                c.execute(
                    "INSERT INTO user_roles (pubkey, role) VALUES (?1, 'superuser')",
                    [PK_B],
                )?;
                Ok(())
            })
            .await;
        assert!(bad.is_err(), "migrated table must enforce the role CHECK");
    }

    // ---- ADR-2010 caller-authority freshness ---------------------------------

    /// The reproduced defect: the handler resolves the caller's role, then the
    /// transaction consumes that stale value. Demote the caller after admission
    /// and the mutation must refuse, not commit on the old authority.
    #[tokio::test]
    async fn concurrent_caller_demotion_is_refused() {
        let store = mem_store().await;
        // PK_B is admitted as Owner...
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;
        // ...and is demoted to Editor before the mutation commits.
        store.set(PK_B, UserRole::Editor, None).await.unwrap();

        let err = store
            .assign_checked(PK_A, UserRole::Admin, &caller)
            .await
            .expect_err("a demoted caller must not mint an Admin");
        match err {
            RoleStoreError::CallerAuthorityChanged { admission, current } => {
                assert_eq!(admission, UserRole::Owner);
                assert_eq!(current, UserRole::Editor);
            }
            other => panic!("expected CallerAuthorityChanged, got {other:?}"),
        }
        assert_eq!(
            store.get(PK_A).await.unwrap(),
            None,
            "the refused mutation must not have written anything"
        );
    }

    /// Removal is guarded by the same freshness check.
    #[tokio::test]
    async fn concurrent_caller_demotion_is_refused_on_removal() {
        let store = mem_store().await;
        store.set(PK_A, UserRole::Editor, None).await.unwrap();
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;
        store.set(PK_B, UserRole::Viewer, None).await.unwrap();

        let err = store
            .remove_checked(PK_A, false, &caller)
            .await
            .expect_err("a demoted caller must not remove assignments");
        assert!(matches!(
            err,
            RoleStoreError::CallerAuthorityChanged {
                admission: UserRole::Owner,
                current: UserRole::Viewer,
            }
        ));
        assert_eq!(
            store.get(PK_A).await.unwrap(),
            Some(UserRole::Editor),
            "the target's assignment must survive a refused removal"
        );
    }

    /// Losing the explicit row entirely is also a demotion when the default is
    /// weaker than the admission role.
    #[tokio::test]
    async fn caller_row_removed_mid_request_is_a_demotion() {
        let store = mem_store().await;
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;
        store
            .conn
            .call(|c| -> rusqlite::Result<_> {
                c.execute("DELETE FROM user_roles WHERE pubkey = ?1", [PK_B])?;
                Ok(())
            })
            .await
            .unwrap();

        let err = store
            .assign_checked(PK_A, UserRole::Owner, &caller)
            .await
            .expect_err("an unassigned caller falls back to the default role");
        assert!(matches!(
            err,
            RoleStoreError::CallerAuthorityChanged {
                admission: UserRole::Owner,
                // the store default for an unassigned signer
                current: UserRole::Viewer,
            }
        ));
    }

    /// A caller whose stored role is corrupted mid-request fails closed to
    /// Viewer inside the transaction, which is a demotion.
    #[tokio::test]
    async fn corrupt_caller_row_mid_request_fails_closed() {
        let store = mem_store().await;
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;
        // Bypass the CHECK constraint the way the migration test does, so the
        // stored value is unparseable.
        store
            .conn
            .call(|c| -> rusqlite::Result<_> {
                c.execute("PRAGMA writable_schema=ON", [])?;
                c.execute(
                    "UPDATE user_roles SET role = 'superuser' WHERE pubkey = ?1",
                    [PK_B],
                )
                .ok();
                c.execute("PRAGMA writable_schema=OFF", [])?;
                Ok(())
            })
            .await
            .ok();

        // Either the CHECK held (role unchanged, mutation succeeds) or the row
        // is now corrupt and the caller fails closed to Viewer. Both are safe;
        // what must never happen is the mutation committing on Owner authority
        // over a corrupt row.
        let result = store.assign_checked(PK_A, UserRole::Owner, &caller).await;
        match store.get(PK_B).await {
            Ok(Some(UserRole::Owner)) => {
                assert!(result.is_ok(), "an intact Owner row may still assign");
            }
            _ => {
                assert!(
                    result.is_err(),
                    "a caller whose row no longer reads as Owner must be refused"
                );
            }
        }
    }

    /// A promotion between admission and commit does not escalate: the
    /// mutation stays bound by the authority the request was admitted under, so
    /// winning a race cannot grant a privilege the request never had.
    #[tokio::test]
    async fn concurrent_caller_promotion_does_not_escalate() {
        let store = mem_store().await;
        let caller = caller_with_role(&store, PK_B, UserRole::Admin).await;
        // Promoted to Owner after admission.
        store.set(PK_B, UserRole::Owner, None).await.unwrap();

        // Admin admission authority still cannot mint an Owner.
        assert!(matches!(
            store.assign_checked(PK_A, UserRole::Owner, &caller).await,
            Err(RoleStoreError::Forbidden(_))
        ));
        // The same caller re-admitted as Owner can.
        let reauthenticated = CallerAuthority::new(PK_B, false, UserRole::Owner);
        assert_eq!(
            store
                .assign_checked(PK_A, UserRole::Owner, &reauthenticated)
                .await
                .unwrap(),
            UserRole::Owner
        );
    }

    /// Unchanged authority behaves exactly as before the freshness check.
    #[tokio::test]
    async fn unchanged_caller_authority_proceeds() {
        let store = mem_store().await;
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;
        assert_eq!(
            store
                .assign_checked(PK_A, UserRole::Admin, &caller)
                .await
                .unwrap(),
            UserRole::Admin
        );
    }

    /// The freshness check runs before the lattice check, so a demoted caller
    /// gets the stale-authority answer rather than a plain denial — the client
    /// needs to know re-authentication will help.
    #[tokio::test]
    async fn demotion_is_reported_distinctly_from_denial() {
        let store = mem_store().await;
        let demoted = caller_with_role(&store, PK_B, UserRole::Owner).await;
        store.set(PK_B, UserRole::Viewer, None).await.unwrap();
        assert!(matches!(
            store.assign_checked(PK_A, UserRole::Editor, &demoted).await,
            Err(RoleStoreError::CallerAuthorityChanged { .. })
        ));

        // A caller who never had the authority gets a plain Forbidden.
        let viewer = caller_with_role(&store, PK_PU, UserRole::Viewer).await;
        assert!(matches!(
            store.assign_checked(PK_A, UserRole::Editor, &viewer).await,
            Err(RoleStoreError::Forbidden(_))
        ));
    }

    // ---- ADR-2010 removal versus revocation ----------------------------------

    /// Under an `editor` unassigned default (RBAC_DEFAULT_ROLE=editor, the
    /// demo-open and single-tenant posture), removing a Viewer assignment
    /// RAISES the target's authority to that default. The outcome must say so
    /// rather than reporting a revocation.
    #[tokio::test]
    async fn removing_a_viewer_assignment_is_not_a_revocation() {
        let conn = Connection::open_in_memory().await.expect("open db");
        let store = RoleStore::new_with_default(Arc::new(conn), UserRole::Editor)
            .await
            .expect("create table");
        store.set(PK_A, UserRole::Viewer, None).await.unwrap();
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;

        let outcome = store.remove_checked(PK_A, false, &caller).await.unwrap();
        assert!(outcome.had_explicit_role);
        assert_eq!(outcome.previous_role, Some(UserRole::Viewer));
        assert_eq!(
            outcome.effective_after,
            UserRole::Editor,
            "removal drops to the unassigned default, which is above Viewer"
        );
        assert!(
            !outcome.authority_reduced,
            "removing a Viewer row increases authority; it revokes nothing"
        );
        assert!(outcome.revocation_requires_explicit_viewer());
    }

    /// Removing an Admin assignment does reduce authority, so it is a genuine
    /// reduction — though still not a denial.
    #[tokio::test]
    async fn removing_an_admin_assignment_reduces_authority() {
        let store = mem_store().await;
        store.set(PK_A, UserRole::Admin, None).await.unwrap();
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;

        let outcome = store.remove_checked(PK_A, false, &caller).await.unwrap();
        assert_eq!(outcome.previous_role, Some(UserRole::Admin));
        assert_eq!(outcome.effective_after, UserRole::Viewer);
        assert!(outcome.authority_reduced);
        assert!(
            !outcome.revocation_requires_explicit_viewer(),
            "authority fell, so the operator is not misled"
        );
    }

    /// For a legacy power user, removal restores Admin — the strongest
    /// not-a-revocation case there is.
    #[tokio::test]
    async fn removing_a_power_user_assignment_restores_admin() {
        let store = mem_store().await;
        store.set(PK_PU, UserRole::Viewer, None).await.unwrap();
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;

        let outcome = store.remove_checked(PK_PU, true, &caller).await.unwrap();
        assert_eq!(
            outcome.effective_after,
            UserRole::Admin,
            "a power user reverts to Admin, not the configured default"
        );
        assert!(!outcome.authority_reduced);
        assert!(
            outcome.revocation_requires_explicit_viewer(),
            "removing a power user's Viewer row hands them Admin back"
        );
    }

    /// The actual revocation: assign Viewer explicitly. It reduces a power
    /// user's effective authority where removal would have raised it.
    #[tokio::test]
    async fn explicit_viewer_assignment_is_the_real_revocation() {
        let store = mem_store().await;
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;
        assert_eq!(
            store
                .assign_checked(PK_PU, UserRole::Viewer, &caller)
                .await
                .unwrap(),
            UserRole::Viewer
        );
        assert_eq!(
            store.effective_role(PK_PU, true).await,
            UserRole::Viewer,
            "the explicit row overrides the power-user fallback"
        );
    }

    /// Removing an assignment the target never had is a no-op, not a
    /// revocation, and reports the ambient authority truthfully.
    #[tokio::test]
    async fn removing_a_nonexistent_assignment_reports_ambient_authority() {
        let store = mem_store().await;
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;

        let outcome = store.remove_checked(PK_A, false, &caller).await.unwrap();
        assert!(!outcome.had_explicit_role);
        assert_eq!(outcome.previous_role, None);
        assert_eq!(outcome.effective_after, UserRole::Viewer);
        assert!(!outcome.authority_reduced);
    }

    /// The store's configured default decides what removal restores, so a
    /// Viewer-default deployment turns removal into a real reduction.
    #[tokio::test]
    async fn removal_semantics_follow_the_configured_default() {
        let conn = Connection::open_in_memory().await.expect("open db");
        let store = RoleStore::new_with_default(Arc::new(conn), UserRole::Viewer)
            .await
            .expect("create table");
        store.set(PK_A, UserRole::Editor, None).await.unwrap();
        let caller = caller_with_role(&store, PK_B, UserRole::Owner).await;

        let outcome = store.remove_checked(PK_A, false, &caller).await.unwrap();
        assert_eq!(outcome.effective_after, UserRole::Viewer);
        assert!(
            outcome.authority_reduced,
            "with a Viewer default, removal really does reduce access"
        );
    }

    #[tokio::test]
    async fn audit_one_record_per_change_with_actor_old_new() {
        let store = mem_store().await;
        let owner = caller_with_role(&store, PK_B, UserRole::Owner).await;
        store
            .assign_checked(PK_A, UserRole::Editor, &owner)
            .await
            .unwrap();
        store
            .assign_checked(PK_A, UserRole::Admin, &owner)
            .await
            .unwrap();
        let log = store.audit_for(PK_A).await.unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].actor, PK_B);
        assert_eq!(log[0].target, PK_A);
        assert_eq!(
            (log[0].old_role, log[0].new_role),
            (None, Some(UserRole::Editor))
        );
        assert_eq!(
            (log[1].old_role, log[1].new_role),
            (Some(UserRole::Editor), Some(UserRole::Admin))
        );
        assert!(log[0].at > 0 && log[1].id > log[0].id);
        // Re-assigning the same role is not a change: no record.
        store
            .assign_checked(PK_A, UserRole::Admin, &owner)
            .await
            .unwrap();
        assert_eq!(store.audit_for(PK_A).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn retried_revoke_is_idempotent_and_writes_no_second_record() {
        let store = mem_store().await;
        let owner = caller_with_role(&store, PK_B, UserRole::Owner).await;
        store
            .assign_checked(PK_A, UserRole::Editor, &owner)
            .await
            .unwrap();
        store.remove_checked(PK_A, false, &owner).await.unwrap();
        let after_first = store.get(PK_A).await.unwrap();
        let retry = store.remove_checked(PK_A, false, &owner).await.unwrap();
        assert!(!retry.had_explicit_role);
        assert_eq!(store.get(PK_A).await.unwrap(), after_first);
        assert_eq!(after_first, None);
        let log = store.audit_for(PK_A).await.unwrap();
        assert_eq!(
            log.len(),
            2,
            "grant + one revoke; the no-op retry writes nothing"
        );
        assert_eq!(log[1].actor, PK_B);
        assert_eq!(
            (log[1].old_role, log[1].new_role),
            (Some(UserRole::Editor), None)
        );
    }

    #[tokio::test]
    async fn concurrent_changes_chain_in_the_audit_log() {
        let store = Arc::new(mem_store().await);
        let owner = caller_with_role(&store, PK_B, UserRole::Owner).await;
        let (s1, s2) = (store.clone(), store.clone());
        let (o1, o2) = (owner.clone(), owner.clone());
        let a = tokio::spawn(async move { s1.assign_checked(PK_A, UserRole::Editor, &o1).await });
        let b = tokio::spawn(async move { s2.assign_checked(PK_A, UserRole::Admin, &o2).await });
        a.await.unwrap().unwrap();
        b.await.unwrap().unwrap();
        let log = store.audit_for(PK_A).await.unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].old_role, None);
        assert_eq!(log[1].old_role, log[0].new_role, "records must chain");
        assert_eq!(store.get(PK_A).await.unwrap(), log[1].new_role);
    }

    // -----------------------------------------------------------------------
    // Two processes, one database file (ADR-2010)
    // -----------------------------------------------------------------------
    //
    // Inside one process every mutation runs on the single `tokio_rusqlite`
    // connection thread, so nothing there tests SQLite's own locking. These
    // tests start two more copies of this test binary, each with its own
    // `RoleStore` on the same file, and release them together round by round.

    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    const RACE_DIR: &str = "ROLE_STORE_RACE_DIR";
    const RACE_SCENARIO: &str = "ROLE_STORE_RACE_SCENARIO";
    const RACE_SIDE: &str = "ROLE_STORE_RACE_SIDE";
    const PK_C: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

    /// How long one side waits for the other. Generous: a loaded machine is
    /// slow, and a dead process is noticed at once ([`Race::wait`]).
    const PATIENCE: Duration = Duration::from_secs(240);

    /// An empty database in WAL mode, as the settings repository leaves it
    /// before a `RoleStore` is made on it. Switching to WAL is not under test.
    fn wal_database(path: &Path) {
        rusqlite::Connection::open(path)
            .unwrap()
            .execute_batch("PRAGMA synchronous = OFF; PRAGMA journal_mode = WAL;")
            .unwrap();
    }

    /// A store on the existing database at `path`, on its own connection with
    /// rusqlite's default busy timeout, as in production. Commits do not wait
    /// for the disk: locking is under test, not durability, and on a busy disk
    /// one side's commits can outlast the other's 5 s busy timeout.
    async fn file_store(path: &Path) -> Result<RoleStore, String> {
        let conn = Connection::open(path).await.map_err(|e| e.to_string())?;
        conn.call(|c| c.pragma_update(None, "synchronous", "OFF"))
            .await
            .map_err(|e| e.to_string())?;
        RoleStore::new_with_default(Arc::new(conn), UserRole::Viewer)
            .await
            .map_err(|e| e.to_string())
    }

    /// Pause between two looks at a marker file: short enough that both sides
    /// start a round together.
    fn pause() {
        std::thread::sleep(Duration::from_micros(50));
    }

    /// Write `text` so that a waiter never sees a partial file.
    fn publish(path: &Path, text: &str) {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text).unwrap();
        std::fs::rename(tmp, path).unwrap();
    }

    /// What came of `op`. An unexpected error says how long it took, which tells
    /// a wait that ran out (5 s) from a refusal without waiting.
    async fn label<T>(op: impl std::future::Future<Output = Result<T, RoleStoreError>>) -> String {
        let started = Instant::now();
        match op.await {
            Ok(_) => "ok".into(),
            Err(RoleStoreError::CallerAuthorityChanged { .. }) => "caller-changed".into(),
            Err(RoleStoreError::LastOwner) => "last-owner".into(),
            Err(e) => format!("error after {} ms: {e}", started.elapsed().as_millis()),
        }
    }

    /// The body of a racing process; an ordinary test run returns at once.
    #[tokio::test]
    async fn race_process_body() {
        let Ok(dir) = std::env::var(RACE_DIR) else {
            return;
        };
        let dir = PathBuf::from(dir);
        let scenario = std::env::var(RACE_SCENARIO).unwrap();
        let side: usize = std::env::var(RACE_SIDE).unwrap().parse().unwrap();
        let store = if scenario == "create" {
            None
        } else {
            Some(file_store(&dir.join("roles.sqlite3")).await.unwrap())
        };
        publish(&dir.join(format!("ready-{side}")), "");
        for round in 0.. {
            let go = dir.join(format!("go-{round}"));
            let stop = dir.join("stop");
            let deadline = Instant::now() + PATIENCE;
            while !go.exists() {
                if stop.exists() {
                    return;
                }
                assert!(Instant::now() < deadline, "no round {round}");
                pause();
            }
            let result = match (scenario.as_str(), &store) {
                ("create", _) => file_store(&dir.join(format!("fresh-{round}.sqlite3")))
                    .await
                    .map_or_else(|e| format!("error: {e}"), |_| "ok".into()),
                // Each Owner removes the other.
                ("owners", Some(store)) => {
                    let (me, other) = [(PK_A, PK_B), (PK_B, PK_A)][side];
                    let me = CallerAuthority::new(me, false, UserRole::Owner);
                    label(store.remove_checked(other, false, &me)).await
                }
                // The Owner demotes an Admin while that Admin grants a role.
                ("demotion", Some(store)) if side == 0 => {
                    let owner = CallerAuthority::new(PK_B, false, UserRole::Owner);
                    label(store.assign_checked(PK_A, UserRole::Viewer, &owner)).await
                }
                ("demotion", Some(store)) => {
                    let admin = CallerAuthority::new(PK_A, false, UserRole::Admin);
                    label(store.assign_checked(PK_C, UserRole::Editor, &admin)).await
                }
                // One server bootstraps the Owner named in its environment
                // while the other gives that key an explicit role.
                ("bootstrap", Some(store)) if side == 0 => {
                    label(store.bootstrap_owner_from_env()).await
                }
                ("bootstrap", Some(store)) => label(store.set(PK_A, UserRole::Viewer, None)).await,
                // Both sides change one target's role, 25 times each.
                ("chain", Some(store)) => {
                    let owner = CallerAuthority::new(PK_B, false, UserRole::Owner);
                    let mut result = "ok".to_string();
                    for i in 0..25 {
                        let role =
                            [UserRole::Viewer, UserRole::Editor, UserRole::Admin][(i + side) % 3];
                        let r = label(store.assign_checked(PK_A, role, &owner)).await;
                        if r != "ok" {
                            result = r;
                        }
                    }
                    result
                }
                other => panic!("unknown scenario {:?}", other.0),
            };
            publish(&dir.join(format!("result-{round}-{side}")), &result);
        }
    }

    struct Race {
        dir: tempfile::TempDir,
        children: Vec<std::process::Child>,
    }

    impl Race {
        fn start(scenario: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            wal_database(&dir.path().join("roles.sqlite3"));
            let children = (0..2)
                .map(|side| {
                    std::process::Command::new(std::env::current_exe().unwrap())
                        .args(["services::role_store::tests::race_process_body", "--exact"])
                        .env(RACE_DIR, dir.path())
                        .env(RACE_SCENARIO, scenario)
                        .env(RACE_SIDE, side.to_string())
                        .env(RBAC_OWNER_PUBKEY_ENV, PK_A)
                        .stdout(std::process::Stdio::null())
                        .spawn()
                        .unwrap()
                })
                .collect();
            let mut race = Self { dir, children };
            for side in 0..2 {
                race.wait(side, &format!("ready-{side}"));
            }
            race
        }

        /// Wait for the marker file `name` that process `side` writes.
        fn wait(&mut self, side: usize, name: &str) -> PathBuf {
            let path = self.dir.path().join(name);
            let deadline = Instant::now() + PATIENCE;
            while !path.exists() {
                let ended = self.children[side].try_wait().unwrap();
                // It may have written the file and ended since the last look.
                if let (Some(status), false) = (ended, path.exists()) {
                    panic!("process {side} ended before {name}: {status}");
                }
                assert!(Instant::now() < deadline, "process {side}: no {name}");
                pause();
            }
            path
        }

        fn db(&self) -> PathBuf {
            self.dir.path().join("roles.sqlite3")
        }

        /// Release both processes into `round` and return what each reported.
        fn round(&mut self, round: usize) -> [String; 2] {
            publish(&self.dir.path().join(format!("go-{round}")), "");
            [0, 1].map(|side| {
                let path = self.wait(side, &format!("result-{round}-{side}"));
                std::fs::read_to_string(path).unwrap()
            })
        }
    }

    impl Drop for Race {
        fn drop(&mut self) {
            let _ = std::fs::write(self.dir.path().join("stop"), "");
            for child in &mut self.children {
                let _ = child.wait();
            }
        }
    }

    /// Two servers starting on one new database both get a store: the schema
    /// set-up must not fail because the other process created the table first
    /// (`main.rs` refuses to start when it does).
    #[test]
    fn two_processes_can_create_the_store_at_once() {
        let mut race = Race::start("create");
        let failed: Vec<_> = (0..200)
            .map(|i| {
                wal_database(&race.dir.path().join(format!("fresh-{i}.sqlite3")));
                race.round(i)
            })
            .filter(|r| r.iter().any(|s| s != "ok"))
            .collect();
        assert!(
            failed.is_empty(),
            "{} of 200 rounds: {failed:?}",
            failed.len()
        );
    }

    /// Both writers are authorised, so both must succeed every time, and the
    /// audit must chain: each record's old role is the previous record's new
    /// role, whichever process wrote it.
    #[tokio::test]
    async fn two_processes_changing_one_target_both_succeed_and_the_audit_chains() {
        let mut race = Race::start("chain");
        let store = file_store(&race.db()).await.unwrap();
        store.set(PK_B, UserRole::Owner, None).await.unwrap();
        let failed: Vec<_> = (0..8)
            .map(|i| race.round(i))
            .filter(|r| r.iter().any(|s| s != "ok"))
            .collect();
        let log = store.audit_for(PK_A).await.unwrap();
        let mut previous = None;
        for record in &log {
            assert_eq!(
                record.old_role, previous,
                "record {} breaks the chain",
                record.id
            );
            previous = record.new_role;
        }
        assert_eq!(store.get(PK_A).await.unwrap(), previous);
        assert!(
            failed.is_empty(),
            "{} of 8 rounds: {failed:?}",
            failed.len()
        );
    }

    /// Two Owners removing each other from two processes: exactly one succeeds,
    /// one Owner is always left, and the loser is told why.
    #[tokio::test]
    async fn two_processes_never_remove_the_last_owner() {
        let mut race = Race::start("owners");
        let store = file_store(&race.db()).await.unwrap();
        let mut unexplained = Vec::new();
        for i in 0..40 {
            store.set(PK_A, UserRole::Owner, None).await.unwrap();
            store.set(PK_B, UserRole::Owner, None).await.unwrap();
            let results = race.round(i);
            let owners = store
                .list()
                .await
                .unwrap()
                .into_iter()
                .filter(|a| a.role == UserRole::Owner)
                .count();
            assert_eq!(owners, 1, "round {i}: {results:?}");
            assert_eq!(
                results.iter().filter(|r| *r == "ok").count(),
                1,
                "{results:?}"
            );
            if !results.iter().any(|r| r == "caller-changed") {
                unexplained.push(results);
            }
        }
        assert!(
            unexplained.is_empty(),
            "{} of 40: {unexplained:?}",
            unexplained.len()
        );
    }

    /// Bootstrapping the Owner never replaces a role another process has just
    /// assigned: whichever commits first, the explicit role is what remains.
    #[tokio::test]
    async fn two_processes_the_bootstrap_never_overwrites_an_assigned_role() {
        let mut race = Race::start("bootstrap");
        let store = file_store(&race.db()).await.unwrap();
        let mut wrong = Vec::new();
        for i in 0..200 {
            store
                .conn
                .call(|c| c.execute("DELETE FROM user_roles", []))
                .await
                .unwrap();
            let results = race.round(i);
            let role = store.get(PK_A).await.unwrap();
            if role != Some(UserRole::Viewer) || results.iter().any(|r| r != "ok") {
                wrong.push((role, results));
            }
        }
        assert!(wrong.is_empty(), "{} of 200: {wrong:?}", wrong.len());
    }

    /// An Admin demoted by another process grants nothing afterwards: either
    /// the grant is recorded before the demotion, or it is refused and absent.
    #[tokio::test]
    async fn two_processes_a_demoted_admin_grants_nothing_afterwards() {
        let mut race = Race::start("demotion");
        let store = file_store(&race.db()).await.unwrap();
        store.set(PK_B, UserRole::Owner, None).await.unwrap();
        let mut unexplained = Vec::new();
        for i in 0..40 {
            store.set(PK_A, UserRole::Admin, None).await.unwrap();
            store.set(PK_C, UserRole::Viewer, None).await.unwrap();
            let results = race.round(i);
            assert_eq!(
                store.get(PK_A).await.unwrap(),
                Some(UserRole::Viewer),
                "{results:?}"
            );
            let granted = store.get(PK_C).await.unwrap() == Some(UserRole::Editor);
            let last = |log: Vec<RoleAuditRecord>| log.last().map(|r| r.id).unwrap();
            let demoted_at = last(store.audit_for(PK_A).await.unwrap());
            match results[1].as_str() {
                "ok" => {
                    assert!(granted, "round {i}");
                    let granted_at = last(store.audit_for(PK_C).await.unwrap());
                    assert!(
                        granted_at < demoted_at,
                        "round {i}: granted after the demotion"
                    );
                }
                _ => assert!(!granted, "round {i}: a refused grant was written"),
            }
            if results.iter().any(|r| r.starts_with("error")) {
                unexplained.push(results);
            }
        }
        assert!(
            unexplained.is_empty(),
            "{} of 40: {unexplained:?}",
            unexplained.len()
        );
    }
}
