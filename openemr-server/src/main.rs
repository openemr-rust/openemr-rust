//! Starts the openemr-rust HTTP service.

use axa::config::Config;
use axa::{AppContext, Environment, Result, logger, server};

#[tokio::main]
async fn main() -> Result<()> {
    match openemr_server::parse_command(std::env::args().skip(1))
        .map_err(|message| axa::Error::string(&message))?
    {
        openemr_server::Command::Health { ready, port } => {
            return openemr_server::probe_health(ready, port, &|name| std::env::var(name).ok())
                .await;
        }
        openemr_server::Command::Serve => {}
    }

    let environment = Environment::from_env();
    let config = Config::from_env(&environment, &openemr_server::defaults())?;
    logger::init("openemr_server", &config.logger);

    openemr_db::check_transport(&config.database.uri, environment.is_production_like())
        .map_err(axa::Error::wrap)?;
    let db = axa::db::connect(&config.database).await?;
    let version = openemr_db::check_server(&db)
        .await
        .map_err(axa::Error::wrap)?;
    tracing::info!(
        openemr = openemr_core::parity::OPENEMR_VERSION,
        server_version_num = version,
        "PostgreSQL accepted (OS1.1)"
    );
    if config.database.auto_migrate {
        openemr_db::MIGRATOR
            .run(&db)
            .await
            .map_err(axa::Error::wrap)?;
    }

    let web_dir = openemr_server::web_dir_from(&|name| std::env::var_os(name))
        .map_err(|message| axa::Error::string(&message))?;

    let idle = openemr_server::auth::idle_seconds(&db).await?;
    let options = openemr_server::auth::session_options_with_files(
        &|name| std::env::var(name).ok(),
        &|path| std::fs::read_to_string(path),
        environment.is_production_like(),
        idle,
    )
    .map_err(|message| axa::Error::string(&message))?;
    let site_dir = std::env::var_os(openemr_server::auth::SITE_DIR_VAR).map_or_else(
        || std::path::PathBuf::from("sites/default"),
        std::path::PathBuf::from,
    );
    let site = openemr_db::site_keys::SiteKeys::new(&site_dir);
    tokio::spawn(openemr_server::mail::every(
        db.clone(),
        site.clone(),
        openemr_server::mail::INTERVAL,
    ));
    let sessions = openemr_server::auth::store(db.clone(), options, site).await?;

    let server_config = config.server.clone();
    let ctx = AppContext::new(environment, db, config);
    let router = openemr_server::router(ctx, web_dir.as_deref(), Some(&sessions))?;
    server::serve(router, &server_config).await
}
