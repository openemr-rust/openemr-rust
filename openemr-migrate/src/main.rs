//! `openemr-migrate`: copy one OpenEMR 8.6.0 MySQL database into a newly
//! migrated PostgreSQL database (`MG3`), or, as `openemr-migrate verify`,
//! compare the two (`MG3.16`). The connections are configured by
//! `OPENEMR_MIGRATE_SOURCE_URL` and `OPENEMR_MIGRATE_TARGET_URL`, never by
//! arguments, so passwords stay out of the process list (`MG3.17`).
//! `--allow-missing <table>`, repeatable, names a table the source may lack
//! (`MG3.5`).

use std::process::ExitCode;

use openemr_migrate::cli;

#[tokio::main]
async fn main() -> ExitCode {
    let args = match cli::arguments(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("openemr-migrate: {message}");
            return ExitCode::from(2);
        }
    };
    let var = |name: &str| std::env::var(name).map_err(|_| format!("{name} is not set (MG3.17)"));
    let urls = var(cli::SOURCE_VAR).and_then(|s| var(cli::TARGET_VAR).map(|t| (s, t)));
    let (source, target) = match urls {
        Ok(urls) => urls,
        Err(message) => {
            eprintln!("openemr-migrate: {message}");
            return ExitCode::from(2);
        }
    };
    let outcome = if args.verify {
        let Ok(site_dir) = std::env::var(cli::SITE_DIR_VAR) else {
            eprintln!("openemr-migrate: {} is not set (MG3.14)", cli::SITE_DIR_VAR);
            return ExitCode::from(2);
        };
        let site_dir = std::path::Path::new(&site_dir);
        cli::verify(&source, &target, &args.allow_missing, site_dir)
            .await
            .map(|v| (v.passed(), v.to_string()))
    } else {
        cli::import(&source, &target, &args.allow_missing)
            .await
            .map(|r| (true, r.to_string()))
    };
    match outcome {
        Ok((passed, report)) => {
            print!("{report}");
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("openemr-migrate: {e}");
            ExitCode::FAILURE
        }
    }
}
