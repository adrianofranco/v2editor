//! Editor de saves do Victoria 2 — GUI nativa (egui/eframe).
//!
//! Toda a lógica de parse/serialize/edição vem do `vic2-save-core` (round-trip
//! byte-idêntico, diff mínimo). Esta camada só faz UI + I/O + encoding CP1252.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod country;
mod province;
mod theme;

use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    // Caminho opcional do save: `vic2-editor <save.v2>`.
    let initial = std::env::args_os().nth(1).map(PathBuf::from);

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([760.0, 480.0])
        .with_title("Editor de Save — Victoria 2");

    if let Some(icon) = app::load_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "vic2-editor",
        options,
        Box::new(move |cc| Ok(Box::new(app::EditorApp::new(cc, initial)))),
    )
}
