//! Middleware modules for request processing

pub mod auth;
pub mod classes_of_one_moment;
pub mod listed_sockets;
pub mod public_demo;
pub mod rate_limit;
pub mod rbac_gate;
pub mod signed_body;
pub mod timeout;
pub mod unsigned_write_audit;
pub mod unsigned_write_switch;

pub use auth::{get_authenticated_user, AuthenticatedUser, RequireAuth};
pub use public_demo::PublicDemoGuard;
pub use rate_limit::{RateLimit, RateLimitConfig};
pub use rbac_gate::RbacGate;
pub use signed_body::SignedBody;
pub use timeout::{TimeoutConfig, TimeoutMiddleware};
pub use unsigned_write_audit::UnsignedWriteAudit;
