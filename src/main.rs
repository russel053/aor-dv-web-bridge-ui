mod app;
mod commands;
mod config;
mod model;
mod protocol;
mod serial_actor;
mod ws;

#[cfg(windows)]
mod windows_service;

use config::Config;
use std::future::pending;
use tracing_subscriber::EnvFilter;

fn init_logging(config: &Config) {
    let default_filter = format!("aor_dv_web_bridge={}", config.log_level);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_filter)),
        )
        .try_init();
}

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    #[cfg(windows)]
    if windows_service::handle_cli()? {
        return Ok(());
    }

    let config = Config::from_args().map_err(std::io::Error::other)?;
    init_logging(&config);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(app::run(config, pending()))
}
