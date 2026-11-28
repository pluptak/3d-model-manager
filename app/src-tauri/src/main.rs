// 3D Model Manager: files 3D models from watched inboxes into a store on a server share, and lets
// you browse, search and preview them (docs/spec.md).
//
// The Rust side owns everything that touches disk or the catalog; the React frontend (src/) only
// calls commands (commands.rs) and listens for events.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backup;
mod catalog;
mod commands;
mod error;
mod filing;
mod gcode;
mod inbox;
mod layout;
mod merge;
mod ops;
mod orphans;
mod paths;
mod preview;
mod recycle;
mod scan;
mod settings;
mod source;
mod tidy;
mod watch;

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::Manager;

pub struct AppState {
    pub settings: Mutex<settings::Settings>,
    /// The UI's connection. The scanner and filing open their own, so they never hold this lock.
    pub db: Mutex<rusqlite::Connection>,
    pub scanning: Arc<AtomicBool>,
    /// Set when a scan is requested while one runs: the running scan goes round once more.
    pub scan_again: Arc<AtomicBool>,
    /// When the last scan started, in seconds; the periodic rescan counts from it.
    pub last_scan_start: Arc<AtomicI64>,
    /// Filing runs one batch at a time.
    pub filing: Mutex<()>,
    /// Models created or moved by the app while a scan runs, so the scan doesn't mark them missing.
    pub filed_during_scan: Arc<Mutex<Vec<i64>>>,
}

fn main() {
    let settings = settings::load(&paths::settings_file()).unwrap_or_else(|e| {
        eprintln!("settings: {e}; starting with defaults");
        settings::Settings::default()
    });
    let db = catalog::open(&paths::catalog_file()).expect("could not open the catalog");
    let inboxes = settings.inboxes.clone();
    let trash = (settings.store_root.clone(), settings.trash_days);

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_drag::init())
        .manage(AppState {
            settings: Mutex::new(settings),
            db: Mutex::new(db),
            scanning: Arc::new(AtomicBool::new(false)),
            scan_again: Arc::new(AtomicBool::new(false)),
            last_scan_start: Arc::new(AtomicI64::new(0)),
            filing: Mutex::new(()),
            filed_during_scan: Arc::new(Mutex::new(Vec::new())),
        })
        .setup(move |app| {
            let watcher = watch::InboxWatcher::new(app.handle().clone());
            watcher.watch(&inboxes);
            app.manage(watcher);

            // The store watcher asks for a rescan after changes settle. It's armed by the first
            // successful scan (and re-armed after the share comes back).
            let handle = app.handle().clone();
            app.manage(watch::StoreWatcher::new(move || {
                let _ = commands::request_scan(&handle);
            }));

            // The periodic rescan: the safety net for events an SMB watcher misses.
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(30));
                let state = handle.state::<AppState>();
                let minutes = state.settings.lock().unwrap().rescan_minutes.max(1) as i64;
                let since = catalog::now_secs() - state.last_scan_start.load(Ordering::SeqCst);
                if since >= minutes * 60 {
                    let _ = commands::request_scan(&handle);
                }
            });

            // The page loads cached thumbnails through the asset protocol; only that folder is readable.
            let thumbs = preview::thumbs_dir();
            std::fs::create_dir_all(&thumbs)?;
            app.asset_protocol_scope().allow_directory(&thumbs, false)?;

            // On launch, models trashed more than `trash_days` ago are removed for good
            // (docs/spec.md, "Deleting and the trash").
            if let (Some(root), days) = trash.clone() {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let root = std::path::PathBuf::from(root);
                    if !root.is_dir() {
                        return;
                    }
                    let result = catalog::open(&paths::catalog_file())
                        .and_then(|conn| ops::empty_trash(&conn, &root, Some(days as i64 * 86400), true));
                    match result {
                        Ok(n) if n > 0 => {
                            let _ = tauri::Emitter::emit(&handle, "catalog-changed", ());
                        }
                        Ok(_) => {}
                        Err(e) => eprintln!("trash: auto-empty failed: {e}"),
                    }
                });
            }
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
            commands::show_in_explorer,
            commands::fetch_source,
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
            commands::create_library,
            commands::rename_library,
            commands::delete_library,
            commands::rename_model,
            commands::move_model,
            commands::merge_models,
            commands::hide_model,
            commands::trash_model,
            commands::list_trash,
            commands::restore_model,
            commands::empty_trash,
            commands::open_in_slicer,
            commands::model_file_paths,
            commands::drag_icon,
            commands::list_orphans,
            commands::reattach_orphan,
            commands::drop_orphan,
            commands::list_backups,
            commands::backup_now,
            commands::restore_backup,
            commands::plan_tidy,
            commands::run_tidy,
        ])
        .build(tauri::generate_context!())
        .expect("error while building the app");

    // The catalog is backed up to the store when the app closes.
    app.run(|handle, event| {
        if let tauri::RunEvent::Exit = event {
            commands::backup_on_exit(handle);
        }
    });
}
