//! The command's refusals before it connects to anything (`MG3.17`).

use std::process::{Command, Output};

/// Run the command with only these variables set beside the inherited ones.
fn migrate(args: &[&str], vars: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_openemr-migrate"));
    for name in [
        "OPENEMR_MIGRATE_SOURCE_URL",
        "OPENEMR_MIGRATE_SOURCE_URL_FILE",
        "OPENEMR_MIGRATE_TARGET_URL",
        "OPENEMR_MIGRATE_TARGET_URL_FILE",
        "OPENEMR_MIGRATE_SITE_DIR",
        "PGHOST",
        "PGHOSTADDR",
        "PGSSLMODE",
    ] {
        command.env_remove(name);
    }
    command
        .args(args)
        .envs(vars.iter().copied())
        .output()
        .expect("openemr-migrate")
}

fn error(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("stderr")
}

#[test]
fn bad_arguments_exit_2_before_anything_is_read() {
    for (args, message) in [
        (&["import"][..], "usage: openemr-migrate"),
        (&["--allow-missing"], "usage: openemr-migrate"),
        (
            &["verify", "--allow-missing", "perscriptions"],
            "no table perscriptions",
        ),
    ] {
        let output = migrate(args, &[]);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(error(&output).contains(message), "{args:?}");
    }
    let output = migrate(&["--allow-missing", "prescriptions"], &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(error(&output).contains("OPENEMR_MIGRATE_SOURCE_URL is not set"));

    let both = migrate(
        &[],
        &[
            ("OPENEMR_MIGRATE_SOURCE_URL", "mysql://u:secret@127.0.0.1/d"),
            ("OPENEMR_MIGRATE_SOURCE_URL_FILE", "/nonexistent/src"),
        ],
    );
    assert_eq!(both.status.code(), Some(2));
    let stderr = error(&both);
    assert!(
        stderr.contains("OPENEMR_MIGRATE_SOURCE_URL_FILE"),
        "{stderr}"
    );
    assert!(!stderr.contains("secret"), "{stderr}");
    assert!(!stderr.contains("/nonexistent/src"), "{stderr}");
}

/// The driver takes the target's place from `PG*` variables too, and an
/// address may differ from the host: each needs verified TLS.
#[test]
fn a_target_elsewhere_needs_verified_tls_however_it_is_named() {
    let source = ("OPENEMR_MIGRATE_SOURCE_URL", "mysql://u:p@127.0.0.1:1/d");
    for (target, extra) in [
        ("postgres:///d?host=db.example", None),
        ("postgres:///d", Some(("PGHOST", "db.example"))),
        ("postgres://localhost/d", Some(("PGHOSTADDR", "192.0.2.1"))),
        // Verified TLS is asked for in the string, not around it.
        (
            "postgres://db.example/d",
            Some(("PGSSLMODE", "verify-full")),
        ),
    ] {
        let mut vars = vec![source, ("OPENEMR_MIGRATE_TARGET_URL", target)];
        vars.extend(extra);
        let output = migrate(&[], &vars);
        assert_eq!(output.status.code(), Some(1), "{target}");
        let error = error(&output);
        assert!(error.contains("exactly one sslmode=verify-full"), "{error}");
    }
}
