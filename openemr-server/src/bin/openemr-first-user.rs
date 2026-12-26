//! Make the first user of a new installation, as OpenEMR's installer does
//! (`AC4.12`):
//!
//! ```sh
//! OPENEMR_FIRST_USER_PASSWORD=… openemr-first-user [--username admin]
//!     [--first-name ""] [--last-name Administrator] [--group Default] [--totp]
//! ```
//!
//! With `--totp`, a new TOTP secret is registered for the user, as the
//! installer's "enable 2FA" option does (`AC4.70`), and printed with its
//! `otpauth://` URI, once, for the user's authenticator app.
//!
//! The database is `DB_URL`, read as the server reads it. The password is
//! taken only from the environment, never from the command line, where
//! other users of the machine could read it.

use axa::config::Config;
use axa::{Environment, Result};
use openemr_auth::totp::{new_secret, otpauth_uri};
use openemr_db::first_user::{FirstUser, create};

/// The environment variable holding the first user's password.
const PASSWORD_VAR: &str = "OPENEMR_FIRST_USER_PASSWORD";

/// The command-line options, with the defaults OpenEMR's Docker image uses.
struct Options {
    username: String,
    first_name: String,
    last_name: String,
    group: String,
    totp: bool,
}

fn options(args: impl Iterator<Item = String>) -> std::result::Result<Options, String> {
    let mut options = Options {
        username: "admin".to_owned(),
        first_name: String::new(),
        last_name: "Administrator".to_owned(),
        group: "Default".to_owned(),
        totp: false,
    };
    let mut args = args;
    while let Some(flag) = args.next() {
        if flag == "--totp" {
            options.totp = true;
            continue;
        }
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--username" => options.username = value,
            "--first-name" => options.first_name = value,
            "--last-name" => options.last_name = value,
            "--group" => options.group = value,
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    Ok(options)
}

#[tokio::main]
async fn main() -> Result<()> {
    let options =
        options(std::env::args().skip(1)).map_err(|message| axa::Error::string(&message))?;
    let password = openemr_server::secret_from_env(PASSWORD_VAR)
        .map_err(|message| axa::Error::string(&message))?
        .ok_or_else(|| {
            axa::Error::string(&format!(
                "set {PASSWORD_VAR} or {PASSWORD_VAR}_FILE to the first user's password"
            ))
        })?;
    let environment = Environment::from_env();
    let config = Config::from_env(&environment, &openemr_server::defaults())?;
    openemr_db::check_transport(&config.database.uri, environment.is_production_like())
        .map_err(axa::Error::wrap)?;
    let db = axa::db::connect(&config.database).await?;
    openemr_db::check_server(&db)
        .await
        .map_err(axa::Error::wrap)?;
    let secret = if options.totp {
        Some(new_secret().map_err(|_| axa::Error::string("no randomness for the TOTP secret"))?)
    } else {
        None
    };
    let mut tx = db.begin().await?;
    let user = FirstUser {
        totp_secret: secret.as_deref(),
        username: &options.username,
        password: &password,
        first_name: &options.first_name,
        last_name: &options.last_name,
        group: &options.group,
    };
    let aro = create(&mut tx, &user)
        .await
        .map_err(|error| axa::Error::string(&error.to_string()))?;
    tx.commit().await?;
    println!(
        "Made the first user, {}, an administrator (ARO {aro}).",
        options.username
    );
    if let Some(secret) = secret {
        println!("TOTP secret, shown once: {secret}");
        println!("{}", otpauth_uri("OpenEMR", &options.username, &secret));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> std::result::Result<Options, String> {
        options(args.iter().map(|a| (*a).to_owned()))
    }

    #[test]
    fn defaults_and_flags() {
        let defaults = parse(&[]).expect("defaults");
        assert_eq!(
            (
                defaults.username.as_str(),
                defaults.last_name.as_str(),
                defaults.group.as_str()
            ),
            ("admin", "Administrator", "Default")
        );
        let given = parse(&[
            "--username",
            "pat",
            "--first-name",
            "Pat",
            "--last-name",
            "Lee",
            "--group",
            "Clinic",
        ])
        .expect("given");
        assert_eq!(
            (
                given.username.as_str(),
                given.first_name.as_str(),
                given.last_name.as_str(),
                given.group.as_str()
            ),
            ("pat", "Pat", "Lee", "Clinic")
        );
        assert!(!given.totp);
        assert!(parse(&["--totp", "--username", "pat"]).expect("totp").totp);
        assert_eq!(
            parse(&["--password", "x"]).err().as_deref(),
            Some("unknown option --password")
        );
        assert_eq!(
            parse(&["--username"]).err().as_deref(),
            Some("--username needs a value")
        );
    }

    #[test]
    fn password_can_be_loaded_from_mounted_secret_file() {
        // AC4.12, CP14.15
        let from_file = openemr_server::secret_from(
            PASSWORD_VAR,
            &|name| {
                (name == "OPENEMR_FIRST_USER_PASSWORD_FILE")
                    .then(|| "/run/secrets/first_pw".to_owned())
            },
            &|_| Ok("synthetic-password\n".to_owned()),
        );
        assert_eq!(from_file, Ok(Some("synthetic-password".to_owned())));
        let both = openemr_server::secret_from(
            PASSWORD_VAR,
            &|name| match name {
                "OPENEMR_FIRST_USER_PASSWORD" => Some("secret-direct".to_owned()),
                "OPENEMR_FIRST_USER_PASSWORD_FILE" => Some("/run/secrets/first_pw".to_owned()),
                _ => None,
            },
            &|_| Ok("synthetic-password".to_owned()),
        )
        .unwrap_err();
        assert!(both.contains(PASSWORD_VAR), "{both}");
        assert!(!both.contains("secret-direct"), "{both}");
        assert!(!both.contains("/run/secrets/first_pw"), "{both}");
    }
}
