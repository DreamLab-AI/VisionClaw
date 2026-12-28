// src/settings/api/mod.rs
//! REST API routes for settings management

mod physics_commit;
pub mod settings_routes;

pub use settings_routes::configure_routes;
