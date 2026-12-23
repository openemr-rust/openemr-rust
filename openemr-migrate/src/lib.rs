//! The importer and verifier of `spec/migration` (`MG3`).
//!
//! The value rules (`convert`), the MySQL reader (`mysql`), the PostgreSQL
//! writer (`postgres`), one import (`run`), the verifier (`verify`), the two
//! connection strings (`connection`), and the command (`cli`).

pub mod cli;
pub mod connection;
pub mod convert;
pub mod files;
pub mod mysql;
pub mod postgres;
pub mod run;
pub mod schema;
pub mod seeds;
mod shape;
pub mod verify;
pub mod version;
