// Sem janela de console no executável final (no modo debug ela continua, para logs).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod fonts;
mod icon;
mod keys;
mod remote;
mod skills;
mod ssh_config;
mod terminal;
mod theme;
mod transfer;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result {
    // `--write-icon <arquivo.ico>`: grava o ícone e sai (usado pelo scripts/instalar.ps1).
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--write-icon") {
        let path = args.get(2).map_or("battomic-desk.ico", String::as_str);
        if let Err(e) = std::fs::write(path, icon::ico()) {
            eprintln!("não foi possível gravar {path}: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    config::migrate_old_dir();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("B_Attomic Desk")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([760.0, 420.0])
            .with_icon(std::sync::Arc::new(icon::app_icon())),
        ..Default::default()
    };
    eframe::run_native(
        "battomic-desk",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
