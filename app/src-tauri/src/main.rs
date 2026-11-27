// 3D Model Manager: files 3D models from watched inboxes into a store on a server share, and lets
// you browse, search and preview them (docs/spec.md).
//
// The Rust side owns everything that touches disk or the catalog; the React frontend (src/) only
// calls commands (commands.rs) and listens for events.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod catalog;
mod commands;
mod error;
mod layout;
mod paths;
mod scan;
mod settings;

use std::sync::{atomic::AtomicBool, Arc, Mutex};

pub struct AppState {
    pub settings: Mutex<settings::Settings>,
    /// The UI's connection. The scanner opens its own, so a scan never holds this lock.
    pub db: Mutex<rusqlite::Connection>,
    pub scanning: Arc<AtomicBool>,
}

fn main() {
    let settings = settings::load(&paths::settings_file()).unwrap_or_else(|e| {
        eprintln!("settings: {e}; starting with defaults");
        settings::Settings::default()
    });
    let db = catalog::open(&paths::catalog_file()).expect("could not open the catalog");

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_drag::init())
        .manage(AppState { settings: Mutex::new(settings), db: Mutex::new(db), scanning: Arc::new(AtomicBool::new(false)) })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::get_status,
            commands::start_scan,
            commands::list_libraries,
            commands::list_models,
            commands::get_model,
            commands::update_model_meta,
            commands::set_model_tags,
            commands::list_tags,
            commands::list_misfits,
            commands::open_in_explorer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
