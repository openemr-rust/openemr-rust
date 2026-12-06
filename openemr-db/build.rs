//! Rebuild when a migration is added or changed. `sqlx::migrate!` embeds
//! the directory at compile time, and Cargo does not otherwise notice a new
//! file in it, so tests would run the old, embedded set (OS1.5).

fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
