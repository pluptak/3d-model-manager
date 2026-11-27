// The commands the frontend calls. Thin: they lock state, call catalog/scan, and emit events.
//
// Events: "scan-progress" (Progress, at most every 150 ms) and "scan-finished" (ScanFinished).

use crate::catalog::{self, LastScan, LibraryRow, MetaPatch, Misfit, ModelCard, ModelDetail, ModelQuery, TagCount};
use crate::error::{msg, AppResult};
use crate::layout;
use crate::scan::{self, ScanReport};
use crate::settings::{self, Settings};
use crate::{paths, AppState};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanFinished {
    pub ok: bool,
    pub report: Option<ScanReport>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub store_root: Option<String>,
    pub store_reachable: bool,
    pub scanning: bool,
    pub last_scan: Option<LastScan>,
    pub data_dir: String,
}

fn store_root(state: &AppState) -> AppResult<String> {
    state.settings.lock().unwrap().store_root.clone().ok_or_else(|| msg("No store folder is set"))
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings.lock().unwrap().clone()
}

/// Saves settings; when a store root is set, makes sure `Unsorted` and `_Hidden` exist there
/// (docs/spec.md, "Libraries") and starts a scan.
#[tauri::command]
pub fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> AppResult<()> {
    let mut settings = settings;
    settings.store_root = settings.store_root.map(|s| s.trim().trim_end_matches(['\\', '/']).to_string()).filter(|s| !s.is_empty());
    settings.inboxes = settings.inboxes.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();

    if let Some(root) = &settings.store_root {
        let root = Path::new(root);
        if !root.is_dir() {
            return Err(msg(format!("Can't reach the store folder {}", root.display())));
        }
        for name in [layout::UNSORTED_LIBRARY, layout::HIDDEN_LIBRARY] {
            let dir = root.join(name);
            if !dir.exists() {
                std::fs::create_dir(&dir)?;
            }
        }
    }
    settings::save(&paths::settings_file(), &settings)?;
    let has_root = settings.store_root.is_some();
    *state.settings.lock().unwrap() = settings;
    if has_root {
        start_scan_inner(app, &state)?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_status(state: State<'_, AppState>) -> AppResult<Status> {
    let root = state.settings.lock().unwrap().store_root.clone();
    let reachable = root.as_deref().map(|r| Path::new(r).is_dir()).unwrap_or(false);
    let last_scan = catalog::last_scan(&state.db.lock().unwrap())?;
    Ok(Status {
        store_root: root,
        store_reachable: reachable,
        scanning: state.scanning.load(Ordering::SeqCst),
        last_scan,
        data_dir: paths::data_dir().to_string_lossy().into_owned(),
    })
}

/// Returns false when a scan is already running.
#[tauri::command]
pub fn start_scan(app: AppHandle, state: State<'_, AppState>) -> AppResult<bool> {
    start_scan_inner(app, &state)
}

fn start_scan_inner(app: AppHandle, state: &AppState) -> AppResult<bool> {
    let root = PathBuf::from(store_root(state)?);
    if state.scanning.swap(true, Ordering::SeqCst) {
        return Ok(false);
    }
    let flag = state.scanning.clone();
    std::thread::spawn(move || {
        let mut last = Instant::now() - Duration::from_secs(1);
        let result = catalog::open(&paths::catalog_file()).and_then(|mut conn| {
            scan::scan(&mut conn, &root, |p| {
                if last.elapsed() >= Duration::from_millis(150) {
                    last = Instant::now();
                    let _ = app.emit("scan-progress", p);
                }
            })
        });
        flag.store(false, Ordering::SeqCst);
        let payload = match result {
            Ok(report) => ScanFinished { ok: true, report: Some(report), error: None },
            Err(e) => ScanFinished { ok: false, report: None, error: Some(e.to_string()) },
        };
        let _ = app.emit("scan-finished", payload);
    });
    Ok(true)
}

#[tauri::command]
pub fn list_libraries(state: State<'_, AppState>, include_hidden: bool) -> AppResult<Vec<LibraryRow>> {
    catalog::list_libraries(&state.db.lock().unwrap(), include_hidden)
}

#[tauri::command]
pub fn list_models(state: State<'_, AppState>, query: ModelQuery) -> AppResult<Vec<ModelCard>> {
    catalog::list_models(&state.db.lock().unwrap(), &query)
}

#[tauri::command]
pub fn get_model(state: State<'_, AppState>, id: i64, include_hidden: bool) -> AppResult<Option<ModelDetail>> {
    let root = store_root(&state)?;
    catalog::get_model(&state.db.lock().unwrap(), id, include_hidden, &root)
}

#[tauri::command]
pub fn update_model_meta(state: State<'_, AppState>, id: i64, patch: MetaPatch) -> AppResult<()> {
    catalog::update_model_meta(&state.db.lock().unwrap(), id, &patch)
}

#[tauri::command]
pub fn set_model_tags(state: State<'_, AppState>, id: i64, tags: Vec<String>) -> AppResult<Vec<String>> {
    catalog::set_tags(&mut state.db.lock().unwrap(), id, &tags)
}

#[tauri::command]
pub fn list_tags(state: State<'_, AppState>, include_hidden: bool) -> AppResult<Vec<TagCount>> {
    catalog::list_tags(&state.db.lock().unwrap(), include_hidden)
}

#[tauri::command]
pub fn list_misfits(state: State<'_, AppState>, include_hidden: bool) -> AppResult<Vec<Misfit>> {
    catalog::list_misfits(&state.db.lock().unwrap(), include_hidden)
}

/// Opens a folder in Explorer. Only paths inside the store root are allowed.
#[tauri::command]
pub fn open_in_explorer(state: State<'_, AppState>, path: String) -> AppResult<()> {
    let root = store_root(&state)?;
    let target = PathBuf::from(&path);
    if !target.starts_with(&root) {
        return Err(msg("Only folders inside the store can be opened"));
    }
    std::process::Command::new("explorer").arg(&target).spawn()?;
    Ok(())
}
