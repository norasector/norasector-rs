mod api;
mod bus;
mod config;
mod ingester;
mod tuner;
mod workers;

use anyhow::{Result, bail};
use bus::Bus;
use config::{Catalog, directory, setting};
use std::{path::Path, sync::Arc};

#[tokio::main]
async fn main() -> Result<()> {
    // Transitive dependencies enable multiple TLS providers. Pick one before DTLS starts.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    tracing_subscriber::fmt()
        .with_env_filter(setting("LOG_LEVEL", "warn,norasector=info"))
        .init();
    let mode = std::env::args()
        .nth(1)
        .unwrap_or_else(|| setting("APP_MODE", "home"));
    tracing::info!(%mode,"Starting NoraSector");
    // The standalone tuner needs to close WebRTC peers before the process exits.
    if mode == "tuner" {
        return run(&mode).await;
    }
    tokio::select! {
        result = run(&mode) => result,
        _ = shutdown() => Ok(())
    }
}
async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {},
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
async fn run(mode: &str) -> Result<()> {
    let catalog = Arc::new(Catalog::load(Path::new(&directory()))?);
    match mode {
        "check" => {
            println!(
                "{}: {} systems, {} layers, {} presets",
                catalog.region.name,
                catalog.systems.len(),
                catalog.layers.len(),
                catalog.region.presets.len()
            );
            Ok(())
        }
        "summarizer" | "analyzer" => workers::llm::run(mode, catalog).await,
        "home" | "api" | "ingester" | "tuner" | "adsb" | "scraper" | "stats" => {
            let bus = Bus::new().await?;
            match mode {
                "home" => {
                    tokio::try_join!(
                        api::run(bus.clone(), catalog.clone()),
                        ingester::run(bus.clone()),
                        tuner::run(bus, catalog)
                    )?;
                    Ok(())
                }
                "api" => api::run(bus, catalog).await,
                "ingester" => ingester::run(bus).await,
                "tuner" => tuner::run(bus, catalog).await,
                _ => workers::run(mode, bus, catalog).await,
            }
        }
        _ => bail!(
            "unknown mode {mode}, use home, api, ingester, tuner, adsb, scraper, stats, summarizer, analyzer or check"
        ),
    }
}
