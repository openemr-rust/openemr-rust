//! `openemr-schema [--rows] <database.sql> [table…]`: print PostgreSQL DDL
//! for the named tables, or for every table, to standard output (`SC2.1`).
//! With `--rows`, print the rows `database.sql` inserts into them instead
//! (`SC2.18`). `openemr-schema --acl <database.sql> <Installer.class.php>`
//! prints the default access control lists (`AC4.8`).

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--acl") {
        return acl(&args[1..]);
    }
    let rows = args.first().is_some_and(|arg| arg == "--rows");
    if rows {
        args.remove(0);
    }
    let Some((path, tables)) = args.split_first() else {
        eprintln!("usage: openemr-schema [--rows] <database.sql> [table...]");
        return ExitCode::from(2);
    };
    let source = match std::fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("openemr-schema: cannot read {path}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let tables: Vec<&str> = tables.iter().map(String::as_str).collect();
    let result = if rows {
        openemr_schema::generate_rows(&source, &tables)
    } else {
        openemr_schema::generate(&source, &tables)
    };
    match result {
        Ok(sql) => {
            print!("{sql}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("openemr-schema: {error}");
            ExitCode::FAILURE
        }
    }
}

fn acl(args: &[String]) -> ExitCode {
    let [database, installer] = args else {
        eprintln!("usage: openemr-schema --acl <database.sql> <Installer.class.php>");
        return ExitCode::from(2);
    };
    let read = |path: &String| {
        std::fs::read_to_string(path)
            .map_err(|error| eprintln!("openemr-schema: cannot read {path}: {error}"))
    };
    let (Ok(database), Ok(installer)) = (read(database), read(installer)) else {
        return ExitCode::FAILURE;
    };
    match openemr_schema::default_acl(&database, &installer) {
        Ok(sql) => {
            print!("{sql}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("openemr-schema: {error}");
            ExitCode::FAILURE
        }
    }
}
