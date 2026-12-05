//! Starts the openemr-rust HTTP service.

use axa::config::Config;
use axa::{AppContext, Environment, Result, logger, server};

#[tokio::main]
async fn main() -> Result<()> {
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

    let server_config = config.server.clone();
    let ctx = AppContext::new(environment, db, config);
    let router = openemr_server::router(ctx, web_dir.as_deref())?;
    server::serve(router, &server_config).await
}
