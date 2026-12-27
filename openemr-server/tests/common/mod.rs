//! Share the private database guard with the repository tests (W0.46).
#[path = "../../../openemr-db/tests/common/database.rs"]
mod database;
pub(crate) use database::Database;
