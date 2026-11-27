// 3D Model Manager: files 3D models from watched inboxes into a store on a server share, and lets
// you browse, search and preview them (docs/spec.md).
//
// The Rust side owns everything that touches disk or the catalog; the React frontend (src/) only
// calls commands (commands.rs) and listens for events.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod catalog;
mod commands;
mod error;
mod filing;
mod gcode;
mod inbox;
mod layout;
mod paths;
mod preview;
mod recycle;
mod scan;
mod settings;
mod watch;

use std::sync::{atomic::AtomicBool, Arc, Mutex};
use tauri::Manager;

pub struct AppState {
    pub settings: Mutex<settings::Settings>,
    /// The UI's connection. The scanner and filing open their own, so they never hold this lock.
    pub db: Mutex<rusqlite::Connection>,
    pub scanning: Arc<AtomicBool>,
    /// Filing runs one batch at a time.
    pub filing: Mutex<()>,
    /// Models created by filing while a scan runs, so the scan doesn't mark them missing.
    pub filed_during_scan: Arc<Mutex<Vec<i64>>>,
}

fn main() {
    let settings = settings::load(&paths::settings_file()).unwrap_or_else(|e| {
        eprintln!("settings: {e}; starting with defaults");
        settings::Settings::default()
    });
    let db = catalog::open(&paths::catalog_file()).expect("could not open the catalog");
    let inboxes = settings.inboxes.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_drag::init())
        .manage(AppState {
            settings: Mutex::new(settings),
            db: Mutex::new(db),
            scanning: Arc::new(AtomicBool::new(false)),
            filing: Mutex::new(()),
            filed_during_scan: Arc::new(Mutex::new(Vec::new())),
        })
        .setup(move |app| {
            let watcher = watch::InboxWatcher::new(app.handle().clone());
            watcher.watch(&inboxes);
            app.manage(watcher);
            // The page loads cached thumbnails through the asset protocol; only that folder is readable.
            let thumbs = preview::thumbs_dir();
            std::fs::create_dir_all(&thumbs)?;
            app.asset_protocol_scope().allow_directory(&thumbs, false)?;
            Ok(())
        })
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
            commands::list_inbox,
            commands::plan_filing,
            commands::file_items,
            commands::recycle_items,
            commands::ignore_items,
            commands::list_ignored,
            commands::unignore,
            commands::thumbnail_plans,
            commands::inbox_thumbnail_plans,
            commands::read_source,
            commands::read_embedded,
            commands::gcode_info,
            commands::save_thumbnail,
            commands::set_cover,
            commands::set_file_unit,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
