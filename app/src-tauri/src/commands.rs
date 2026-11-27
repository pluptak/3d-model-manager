// The commands the frontend calls. Thin: they lock state, call catalog/scan, and emit events.
//
// Events: "scan-progress" (Progress, at most every 150 ms) and "scan-finished" (ScanFinished).

use crate::catalog::{self, IgnoredItem, LastScan, LibraryRow, MetaPatch, Misfit, ModelCard, ModelDetail, ModelQuery, TagCount};
use crate::error::{msg, AppResult};
use crate::filing::{self, FileOutcome, FileRequest, PlanItem, Target};
use crate::inbox::{self, InboxItem};
use crate::layout;
use crate::recycle::recycle;
use crate::scan::{self, ScanReport};
use crate::settings::{self, Settings};
use crate::watch::InboxWatcher;
use crate::{paths, AppState};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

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
    app.state::<InboxWatcher>().watch(&settings.inboxes);
    *state.settings.lock().unwrap() = settings;
    let _ = app.emit("inbox-changed", ());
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
    let filed = state.filed_during_scan.clone();
    filed.lock().unwrap().clear();
    std::thread::spawn(move || {
        let mut last = Instant::now() - Duration::from_secs(1);
        let result = catalog::open(&paths::catalog_file()).and_then(|mut conn| {
            scan::scan_keeping(
                &mut conn,
                &root,
                |p| {
                    if last.elapsed() >= Duration::from_millis(150) {
                        last = Instant::now();
                        let _ = app.emit("scan-progress", p);
                    }
                },
                || filed.lock().unwrap().drain(..).collect(),
            )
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

// ---------------------------------------------------------------------------------------------
// Inbox and filing

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxGroup {
    pub dir: String,
    pub name: String,
    pub reachable: bool,
    pub items: Vec<InboxItem>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxListing {
    pub groups: Vec<InboxGroup>,
    /// Entries still arriving; the frontend lists again shortly when this is not zero.
    pub pending: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilingProgress {
    pub done: usize,
    pub total: usize,
    pub current: String,
}

#[tauri::command]
pub async fn list_inbox(state: State<'_, AppState>) -> AppResult<InboxListing> {
    let inboxes = state.settings.lock().unwrap().inboxes.clone();
    let ignores = catalog::ignore_map(&state.db.lock().unwrap())?;
    let mut groups = Vec::new();
    let mut pending = 0;
    for dir in inboxes {
        let path = Path::new(&dir);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.clone());
        match inbox::list_folder(path, &ignores) {
            Ok(listing) => {
                pending += listing.pending;
                groups.push(InboxGroup { dir, name, reachable: true, items: listing.items });
            }
            Err(_) => groups.push(InboxGroup { dir, name, reachable: false, items: Vec::new() }),
        }
    }
    Ok(InboxListing { groups, pending })
}

#[tauri::command]
pub fn plan_filing(state: State<'_, AppState>, paths: Vec<String>, target: Target) -> AppResult<Vec<PlanItem>> {
    let root = store_root(&state)?;
    filing::plan(&state.db.lock().unwrap(), Path::new(&root), &paths, &target)
}

/// Files each request in turn on its own catalog connection, so the UI stays responsive.
#[tauri::command]
pub async fn file_items(app: AppHandle, state: State<'_, AppState>, requests: Vec<FileRequest>) -> AppResult<Vec<FileOutcome>> {
    let root = PathBuf::from(store_root(&state)?);
    let _one_at_a_time = state.filing.lock().unwrap();
    let mut conn = catalog::open(&paths::catalog_file())?;
    let total = requests.len();
    let mut outcomes = Vec::with_capacity(total);
    for (done, req) in requests.iter().enumerate() {
        let current = Path::new(&req.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let _ = app.emit("filing-progress", FilingProgress { done, total, current });
        let outcome = filing::file_item(&mut conn, &root, req, &recycle);
        if let Some(id) = outcome.model_id {
            state.filed_during_scan.lock().unwrap().push(id);
        }
        outcomes.push(outcome);
    }
    let _ = app.emit("filing-progress", FilingProgress { done: total, total, current: String::new() });
    Ok(outcomes)
}

/// Recycle and Ignore only act on items directly inside an inbox folder.
fn inbox_child(state: &AppState, path: &str) -> AppResult<PathBuf> {
    let p = PathBuf::from(path);
    let parent = p.parent().map(inbox::path_key).unwrap_or_default();
    let inboxes = state.settings.lock().unwrap().inboxes.clone();
    if inboxes.iter().any(|d| inbox::path_key(Path::new(d)).trim_end_matches('\\') == parent.trim_end_matches('\\')) {
        Ok(p)
    } else {
        Err(msg(format!("{path} isn't in an inbox folder")))
    }
}

#[tauri::command]
pub fn recycle_items(state: State<'_, AppState>, paths: Vec<String>) -> AppResult<()> {
    let mut failures = Vec::new();
    for path in &paths {
        if let Err(e) = inbox_child(&state, path).and_then(|p| recycle(&p).map_err(Into::into)) {
            failures.push(format!("{path}: {e}"));
        }
    }
    if failures.is_empty() { Ok(()) } else { Err(msg(failures.join("\n"))) }
}

#[tauri::command]
pub fn ignore_items(state: State<'_, AppState>, paths: Vec<String>) -> AppResult<()> {
    for path in &paths {
        let p = inbox_child(&state, path)?;
        let fp = inbox::fingerprint(&p)?;
        catalog::add_ignore(&state.db.lock().unwrap(), &inbox::path_key(&p), path, &fp)?;
    }
    Ok(())
}

#[tauri::command]
pub fn list_ignored(state: State<'_, AppState>) -> AppResult<Vec<IgnoredItem>> {
    catalog::list_ignored(&state.db.lock().unwrap())
}

#[tauri::command]
pub fn unignore(app: AppHandle, state: State<'_, AppState>, path: String) -> AppResult<()> {
    catalog::remove_ignore(&state.db.lock().unwrap(), &inbox::path_key(Path::new(&path)))?;
    let _ = app.emit("inbox-changed", ());
    Ok(())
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
