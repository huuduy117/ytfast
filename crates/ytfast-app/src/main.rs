#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod assets;
mod backend;
mod platform;
mod ui;

use std::sync::Arc;

use anyhow::Result;
use tracing_subscriber::EnvFilter;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ytfast")
        .with_inner_size(ui::theme::MAIN_DEFAULT_SIZE)
        .with_min_inner_size(ui::theme::MAIN_MIN_SIZE);
    if let Some(icon) = assets::load_window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "ytfast",
        options,
        Box::new(|cc| Ok(Box::new(app::YtFastApp::new(cc)))),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {e}"))
}
