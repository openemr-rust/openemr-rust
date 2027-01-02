//! `openemr-schema` as a developer runs it (`SC2.1`, `SC2.18`, `AC4.8`):
//! what it prints, and what it refuses.

use std::path::PathBuf;
use std::process::{Command, Output};

/// A made-up table and its row, as `database.sql` writes them.
const SOURCE: &str = "CREATE TABLE `colour` (\n  `id` int NOT NULL,\n  `name` varchar(20),\n  PRIMARY KEY (`id`)\n) ENGINE=InnoDB;\nINSERT INTO `colour` VALUES (1,'red');\n";

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_openemr-schema"))
        .args(args)
        .output()
        .expect("run")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("utf-8")
}

/// A file holding `contents`, named for the test.
fn source(name: &str, contents: &str) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("openemr-schema-cli-{}-{name}", std::process::id()));
    std::fs::write(&path, contents).expect("written");
    path
}

#[test]
fn it_prints_a_tables_definition_or_its_rows() {
    let file = source("database.sql", SOURCE);
    let path = file.to_str().expect("utf-8");

    let ddl = run(&[path, "colour"]);
    assert!(ddl.status.success(), "{}", text(&ddl.stderr));
    let ddl = text(&ddl.stdout);
    assert!(ddl.contains("CREATE TABLE \"colour\""), "{ddl}");
    assert!(!ddl.contains("'red'"), "{ddl}");

    let rows = run(&["--rows", path, "colour"]);
    assert!(rows.status.success(), "{}", text(&rows.stderr));
    let rows = text(&rows.stdout);
    assert!(rows.contains("'red'"), "{rows}");
    std::fs::remove_file(file).expect("removed");
}

#[test]
fn it_says_how_it_is_used_and_what_it_cannot_do() {
    for args in [&[][..], &["--rows"], &["--acl", "one"]] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(text(&output.stderr).starts_with("usage: "), "{args:?}");
    }
    let missing = "/nowhere/database.sql";
    for args in [&[missing][..], &["--acl", missing, missing]] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(text(&output.stderr).contains(missing), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
    // A table the file does not have.
    let file = source("unknown.sql", SOURCE);
    let output = run(&[file.to_str().expect("utf-8"), "shape"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).starts_with("openemr-schema: "));
    std::fs::remove_file(file).expect("removed");
}

#[test]
fn it_prints_the_default_access_lists() {
    let upstream = concat!(env!("CARGO_MANIFEST_DIR"), "/upstream");
    let database = format!("{upstream}/database.sql");
    let installer = format!("{upstream}/Installer.class.php");
    let output = run(&["--acl", &database, &installer]);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(text(&output.stdout).contains("gacl_acl"));
}
