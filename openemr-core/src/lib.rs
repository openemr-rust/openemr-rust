//! OpenEMR domain types and rules.
//!
//! This crate does no I/O and depends on no other workspace crate, no async
//! runtime, no database driver, and no HTTP library (`W0.15`). A rule written
//! here applies equally to the API, the UI, the importer, and background jobs
//! (`W0.17`).

pub mod access;
pub mod consent;
pub mod oauth;
pub mod parity;
pub mod scope;
