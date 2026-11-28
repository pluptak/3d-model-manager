// The commands the frontend calls. Thin: they lock state, call catalog/scan, and emit events.
//
// Events: "scan-progress" (Progress, at most every 150 ms) and "scan-finished" (ScanFinished).

use crate::catalog::{self, IgnoredItem, LastScan, LibraryRow, MetaPatch, Misfit, ModelCard, ModelDetail, ModelQuery, TagCount};
use crate::error::{msg, AppResult};
use crate::filing::{self, FileOutcome, FileRequest, PlanItem, Target};
use crate::gcode::{self, GcodeInfo};
use crate::inbox::{self, InboxItem};
use crate::layout;
use crate::merge::{self, FilesTo, MergeOutcome, SplitOutcome};
use crate::backup::{self, BackupInfo};
use crate::dragout;
use crate::ops::{self, MoveOutcome, TrashItem};
use crate::orphans::{self, Orphan};
use crate::preview::{self, FileInfo, Loc, ReadSeek, Source, ThumbPlan};
use tauri::ipc::Response;
use crate::recycle::recycle;
use crate::scan::{self, ScanReport};
use crate::settings::{self, Settings};
use crate::source::{self, SourceDetails};
use crate::tidy::{self, TidyMove, TidyPlan, TidyResult};
use crate::watch::{InboxWatcher, StoreWatcher};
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
///
/// Commands that touch the share are `async`: Tauri runs those off the UI thread, so a server that
/// is down (Windows waits ~30 s on each call) can't freeze the window.
#[tauri::command]
pub async fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> AppResult<()> {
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
    let root = settings.store_root.clone();
    app.state::<InboxWatcher>().watch(&settings.inboxes);
    *state.settings.lock().unwrap() = settings;
    let _ = app.emit("inbox-changed", ());
    if let Some(root) = root {
        app.state::<StoreWatcher>().watch(&root);
        start_scan_inner(app, &state)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn get_status(state: State<'_, AppState>) -> AppResult<Status> {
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

/// Returns false when a scan was already running (it will go round once more).
#[tauri::command]
pub fn start_scan(app: AppHandle, state: State<'_, AppState>) -> AppResult<bool> {
    start_scan_inner(app, &state)
}

/// Asks for a scan from anywhere (the store watcher, the periodic timer).
pub fn request_scan(app: &AppHandle) -> AppResult<bool> {
    let state = app.state::<AppState>();
    start_scan_inner(app.clone(), &state)
}

/// One scan at a time. A request while one runs sets `scan_again`, and the running scan goes round
/// once more when it finishes, so a burst of changes is neither lost nor scanned in parallel.
fn start_scan_inner(app: AppHandle, state: &AppState) -> AppResult<bool> {
    store_root(state)?;
    if state.scanning.swap(true, Ordering::SeqCst) {
        state.scan_again.store(true, Ordering::SeqCst);
        return Ok(false);
    }
    let scanning = state.scanning.clone();
    let again = state.scan_again.clone();
    let last_start = state.last_scan_start.clone();
    let filed = state.filed_during_scan.clone();
    std::thread::spawn(move || loop {
        again.store(false, Ordering::SeqCst);
        filed.lock().unwrap().clear();
        last_start.store(catalog::now_secs(), Ordering::SeqCst);
        // Settings may have changed between rounds.
        let root = app.state::<AppState>().settings.lock().unwrap().store_root.clone();
        let mut last = Instant::now() - Duration::from_secs(1);
        let result = match root.as_deref() {
            None => Err(msg("No store folder is set")),
            Some(root) => catalog::open(&paths::catalog_file()).and_then(|mut conn| {
                scan::scan_keeping(
                    &mut conn,
                    Path::new(root),
                    |p| {
                        if last.elapsed() >= Duration::from_millis(150) {
                            last = Instant::now();
                            let _ = app.emit("scan-progress", p);
                        }
                    },
                    || filed.lock().unwrap().drain(..).collect(),
                )
            }),
        };
        // The share may have come back: make sure the store is being watched.
        if let (Ok(_), Some(root)) = (&result, root.as_deref()) {
            app.state::<StoreWatcher>().watch(root);
        }
        let payload = match result {
            Ok(report) => ScanFinished { ok: true, report: Some(report), error: None },
            Err(e) => ScanFinished { ok: false, report: None, error: Some(e.to_string()) },
        };
        let _ = app.emit("scan-finished", payload);
        scanning.store(false, Ordering::SeqCst);
        // A request that arrived meanwhile: take the scan flag back and go round again.
        if again.load(Ordering::SeqCst) && !scanning.swap(true, Ordering::SeqCst) {
            continue;
        }
        break;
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
pub async fn plan_filing(state: State<'_, AppState>, paths: Vec<String>, target: Target) -> AppResult<Vec<PlanItem>> {
    let root = store_root(&state)?;
    filing::plan(&state.db.lock().unwrap(), Path::new(&root), &paths, &target)
}

/// Files each request in turn on its own catalog connection, so the UI stays responsive.
#[tauri::command]
pub async fn file_items(app: AppHandle, state: State<'_, AppState>, requests: Vec<FileRequest>) -> AppResult<Vec<FileOutcome>> {
    let root = PathBuf::from(store_root(&state)?);
    let inboxes = state.settings.lock().unwrap().inboxes.clone();
    let _one_at_a_time = state.filing.lock().unwrap();
    let mut conn = catalog::open(&paths::catalog_file())?;
    let total = requests.len();
    let mut outcomes = Vec::with_capacity(total);
    for (done, req) in requests.iter().enumerate() {
        let current = Path::new(&req.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let _ = app.emit("filing-progress", FilingProgress { done, total, current });
        // A part of an inbox item: its item keeps its time the moment the part is removed, before
        // the new model is indexed, so the inbox never sees the item as a fresh download.
        let part = inbox::Part::note(&inboxes, Path::new(&req.path));
        let keep_time = || part.iter().for_each(inbox::Part::keep_time);
        let outcome = filing::file_item(&mut conn, &root, req, &recycle, &keep_time);
        if let Some(id) = outcome.model_id {
            state.filed_during_scan.lock().unwrap().push(id);
        }
        if let Some(part) = part.filter(|_| !Path::new(&req.path).exists()) {
            part.removed();
        }
        outcomes.push(outcome);
    }
    let _ = app.emit("filing-progress", FilingProgress { done: total, total, current: String::new() });
    Ok(outcomes)
}

/// Ignore acts only on items directly inside an inbox folder.
fn inbox_item(state: &AppState, path: &str) -> AppResult<PathBuf> {
    let p = PathBuf::from(path);
    let inboxes = state.settings.lock().unwrap().inboxes.clone();
    match (inbox::containing_inbox(&inboxes, &p), p.parent()) {
        (Some(dir), Some(parent)) if inbox::normalized_key(&dir) == inbox::normalized_key(parent) => Ok(p),
        _ => Err(msg(format!("{path} isn't an item in an inbox folder"))),
    }
}

/// Recycling and previews also reach the parts inside an item: a folder or file inside a folder
/// item, which the tray lists when the item is opened (docs/spec.md, "Inboxes").
fn inside_inbox(state: &AppState, path: &str) -> AppResult<PathBuf> {
    let p = PathBuf::from(path);
    let inboxes = state.settings.lock().unwrap().inboxes.clone();
    match inbox::containing_inbox(&inboxes, &p) {
        Some(_) => Ok(p),
        None => Err(msg(format!("{path} isn't in an inbox folder"))),
    }
}

#[tauri::command]
pub async fn recycle_items(state: State<'_, AppState>, paths: Vec<String>) -> AppResult<()> {
    let inboxes = state.settings.lock().unwrap().inboxes.clone();
    let mut failures = Vec::new();
    for path in &paths {
        let part = inbox::Part::note(&inboxes, Path::new(path));
        match inside_inbox(&state, path).and_then(|p| recycle(&p).map_err(Into::into)) {
            // The folders a recycled part left empty go too, and its item keeps its time.
            Ok(()) => {
                part.map(|p| p.removed());
            }
            Err(e) => failures.push(format!("{path}: {e}")),
        }
    }
    if failures.is_empty() { Ok(()) } else { Err(msg(failures.join("\n"))) }
}

#[tauri::command]
pub async fn ignore_items(state: State<'_, AppState>, paths: Vec<String>) -> AppResult<()> {
    for path in &paths {
        let p = inbox_item(&state, path)?;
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

// ---------------------------------------------------------------------------------------------
// Previews (docs/spec.md, "Preview")

fn ext_of(rel: &str) -> String {
    layout::extension(rel.rsplit('/').next().unwrap_or(rel))
}

/// Opens a source for reading, checking it is a known file of a model or inside an inbox item.
fn open_loc(state: &AppState, loc: &Loc) -> AppResult<Box<dyn ReadSeek>> {
    match loc {
        Loc::Store { model_id, rel } => {
            let root = store_root(state)?;
            let pf = catalog::preview_files(&state.db.lock().unwrap(), *model_id)?.ok_or_else(|| msg("No such model"))?;
            if !pf.files.iter().any(|f| &f.rel == rel) {
                return Err(msg("That file isn't part of this model"));
            }
            let path = Path::new(&root).join(&pf.library).join(&pf.folder).join(preview::safe_rel(rel)?);
            Ok(Box::new(std::fs::File::open(path)?))
        }
        Loc::Inbox { path, inner } => {
            let item = inside_inbox(state, path)?;
            preview::open_inbox(&item, inner)
        }
    }
}

fn loc_ext(loc: &Loc) -> String {
    match loc {
        Loc::Store { rel, .. } => ext_of(rel),
        Loc::Inbox { inner, .. } => ext_of(inner),
    }
}

fn plan_from(key: String, choose: impl FnOnce() -> Option<Source>) -> ThumbPlan {
    match preview::cached_path(&key) {
        Some(p) => ThumbPlan { key, cached: Some(p.to_string_lossy().into_owned()), source: None },
        None => {
            let source = choose();
            ThumbPlan { key, cached: None, source }
        }
    }
}

/// One plan per model id, in order: the cached thumbnail, or what to render.
#[tauri::command]
pub async fn thumbnail_plans(state: State<'_, AppState>, model_ids: Vec<i64>) -> AppResult<Vec<ThumbPlan>> {
    let root = PathBuf::from(store_root(&state)?);
    let mut plans = Vec::with_capacity(model_ids.len());
    for id in model_ids {
        // Take what's needed from the catalog, then read files without holding its lock.
        let pf = catalog::preview_files(&state.db.lock().unwrap(), id)?;
        let Some(pf) = pf else {
            plans.push(ThumbPlan { key: String::new(), cached: None, source: None });
            continue;
        };
        let key = preview::thumb_key(pf.cover.as_deref(), &pf.files);
        let dir = root.join(&pf.library).join(&pf.folder);
        plans.push(plan_from(key, || {
            let mut has_embedded = |f: &FileInfo| {
                std::fs::File::open(dir.join(&f.rel))
                    .ok()
                    .and_then(|mut file| preview::embedded_image(&ext_of(&f.rel), &mut file).ok().flatten())
                    .is_some()
            };
            preview::choose_cover(&pf.files, pf.cover.as_deref(), &mut has_embedded).map(|(rel, kind)| Source {
                ext: ext_of(&rel),
                loc: Loc::Store { model_id: id, rel },
                kind,
            })
        }));
    }
    Ok(plans)
}

/// One plan per inbox item path, in order.
#[tauri::command]
pub async fn inbox_thumbnail_plans(state: State<'_, AppState>, paths: Vec<String>) -> AppResult<Vec<ThumbPlan>> {
    let mut plans = Vec::with_capacity(paths.len());
    for path in paths {
        let item = inside_inbox(&state, &path)?;
        let files: Vec<FileInfo> = inbox::all_files(&item)?
            .into_iter()
            .map(|(rel, size, mtime)| FileInfo {
                kind: layout::kind_of(rel.rsplit('/').next().unwrap_or(&rel)),
                rel,
                size: size as i64,
                stamp: mtime.to_string(),
            })
            .collect();
        let key = preview::thumb_key(Some(&format!("inbox:{}", inbox::path_key(&item))), &files);
        plans.push(plan_from(key, || {
            let mut has_embedded = |f: &FileInfo| {
                preview::open_inbox(&item, &f.rel)
                    .ok()
                    .and_then(|mut r| preview::embedded_image(&ext_of(&f.rel), &mut r).ok().flatten())
                    .is_some()
            };
            preview::choose_cover(&files, None, &mut has_embedded).map(|(rel, kind)| Source {
                ext: ext_of(&rel),
                loc: Loc::Inbox { path: path.clone(), inner: rel },
                kind,
            })
        }));
    }
    Ok(plans)
}

/// A source file's raw bytes (for three.js and image decoding), sent as a binary response.
#[tauri::command]
pub async fn read_source(state: State<'_, AppState>, loc: Loc) -> AppResult<Response> {
    Ok(Response::new(preview::read_all(open_loc(&state, &loc)?)?))
}

/// The picture embedded in a 3MF, G-code, .f3d or .blend file, as PNG or JPEG bytes.
#[tauri::command]
pub async fn read_embedded(state: State<'_, AppState>, loc: Loc) -> AppResult<Response> {
    let mut r = open_loc(&state, &loc)?;
    let bytes = preview::embedded_image(&loc_ext(&loc), &mut r)?.ok_or_else(|| msg("No embedded picture"))?;
    Ok(Response::new(bytes))
}

#[tauri::command]
pub async fn gcode_info(state: State<'_, AppState>, loc: Loc) -> AppResult<GcodeInfo> {
    let mut r = open_loc(&state, &loc)?;
    Ok(gcode::info(&mut r)?)
}

/// Stores a rendered thumbnail. The PNG is the raw request body; the key is the x-thumb-key header.
#[tauri::command]
pub fn save_thumbnail(request: tauri::ipc::Request<'_>) -> AppResult<String> {
    let key = request.headers().get("x-thumb-key").and_then(|v| v.to_str().ok()).ok_or_else(|| msg("Missing thumbnail key"))?;
    let tauri::ipc::InvokeBody::Raw(png) = request.body() else {
        return Err(msg("Expected the PNG as the request body"));
    };
    Ok(preview::save_thumbnail(key, png)?.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn set_cover(state: State<'_, AppState>, model_id: i64, rel: Option<String>) -> AppResult<()> {
    catalog::set_cover(&state.db.lock().unwrap(), model_id, rel.as_deref())
}

#[tauri::command]
pub fn set_file_unit(state: State<'_, AppState>, model_id: i64, rel: String, unit: Option<String>) -> AppResult<()> {
    catalog::set_file_unit(&state.db.lock().unwrap(), model_id, &rel, unit.as_deref())
}

// ---------------------------------------------------------------------------------------------
// Store operations (ops.rs)

/// Marks a model as changed by an operation, so a scan running meanwhile doesn't mark it missing.
fn touch(state: &AppState, id: i64) {
    state.filed_during_scan.lock().unwrap().push(id);
}

#[tauri::command]
pub async fn create_library(state: State<'_, AppState>, name: String) -> AppResult<i64> {
    let root = store_root(&state)?;
    ops::create_library(&state.db.lock().unwrap(), Path::new(&root), &name)
}

#[tauri::command]
pub async fn rename_library(state: State<'_, AppState>, id: i64, name: String) -> AppResult<String> {
    let root = store_root(&state)?;
    ops::rename_library(&mut state.db.lock().unwrap(), Path::new(&root), id, &name)
}

#[tauri::command]
pub async fn delete_library(state: State<'_, AppState>, id: i64) -> AppResult<()> {
    let root = store_root(&state)?;
    ops::delete_library(&state.db.lock().unwrap(), Path::new(&root), id)
}

#[tauri::command]
pub async fn rename_model(state: State<'_, AppState>, id: i64, name: String) -> AppResult<String> {
    let root = store_root(&state)?;
    touch(&state, id);
    ops::rename_model(&state.db.lock().unwrap(), Path::new(&root), id, &name)
}

#[tauri::command]
pub async fn move_model(state: State<'_, AppState>, id: i64, library_id: i64, suffix: bool) -> AppResult<MoveOutcome> {
    let root = store_root(&state)?;
    touch(&state, id);
    ops::move_model(&state.db.lock().unwrap(), Path::new(&root), id, library_id, suffix)
}

/// Merges one model into another (docs/spec.md, "Merging models").
#[tauri::command]
pub async fn merge_models(state: State<'_, AppState>, from: i64, into: i64) -> AppResult<MergeOutcome> {
    let root = store_root(&state)?;
    touch(&state, from);
    touch(&state, into);
    merge::merge_models(&mut state.db.lock().unwrap(), Path::new(&root), from, into)
}

/// Moves some of a model's files into a new model in a library, or into another model
/// (docs/spec.md, "Splitting a model"). `to` is a drop target: "library:<id>" or "model:<id>".
#[tauri::command]
pub async fn split_files(state: State<'_, AppState>, from: i64, rels: Vec<String>, to: String) -> AppResult<SplitOutcome> {
    let root = store_root(&state)?;
    let to = match to.split_once(':') {
        Some(("library", id)) => FilesTo::Library(id.parse().map_err(|_| msg("Bad drop target"))?),
        Some(("model", id)) => FilesTo::Model(id.parse().map_err(|_| msg("Bad drop target"))?),
        _ => return Err(msg("Bad drop target")),
    };
    touch(&state, from);
    if let FilesTo::Model(id) = to {
        touch(&state, id);
    }
    let out = merge::split_files(&mut state.db.lock().unwrap(), Path::new(&root), from, &rels, to)?;
    touch(&state, out.model_id);
    Ok(out)
}

#[tauri::command]
pub async fn hide_model(state: State<'_, AppState>, id: i64) -> AppResult<MoveOutcome> {
    let root = store_root(&state)?;
    touch(&state, id);
    ops::hide_model(&state.db.lock().unwrap(), Path::new(&root), id)
}

#[tauri::command]
pub async fn trash_model(state: State<'_, AppState>, id: i64) -> AppResult<()> {
    let root = store_root(&state)?;
    ops::trash_model(&state.db.lock().unwrap(), Path::new(&root), id)
}

#[tauri::command]
pub fn list_trash(state: State<'_, AppState>, include_hidden: bool) -> AppResult<Vec<TrashItem>> {
    ops::list_trash(&state.db.lock().unwrap(), include_hidden)
}

#[tauri::command]
pub async fn restore_model(state: State<'_, AppState>, id: i64, suffix: bool) -> AppResult<MoveOutcome> {
    let root = store_root(&state)?;
    touch(&state, id);
    ops::restore_model(&state.db.lock().unwrap(), Path::new(&root), id, suffix)
}

/// "Empty trash now": everything in the trash that is visible right now.
#[tauri::command]
pub async fn empty_trash(state: State<'_, AppState>, include_hidden: bool) -> AppResult<usize> {
    let root = store_root(&state)?;
    ops::empty_trash(&state.db.lock().unwrap(), Path::new(&root), None, include_hidden)
}

/// Opens the given files of a model (or its default set) in the slicer chosen in settings.
#[tauri::command]
pub async fn open_in_slicer(state: State<'_, AppState>, model_id: i64, rels: Vec<String>) -> AppResult<()> {
    let (root, slicer) = {
        let s = state.settings.lock().unwrap();
        (s.store_root.clone().ok_or_else(|| msg("No store folder is set"))?, s.slicer_path.clone())
    };
    let slicer = slicer.filter(|p| !p.trim().is_empty()).ok_or_else(|| msg("Choose your slicer in Settings first"))?;
    if !Path::new(&slicer).is_file() {
        return Err(msg(format!("The slicer isn't at {slicer} any more; check Settings")));
    }
    let paths = ops::model_file_paths(&state.db.lock().unwrap(), Path::new(&root), model_id, &rels)?;
    if paths.is_empty() {
        return Err(msg("This model has no 3D files to open"));
    }
    std::process::Command::new(&slicer).args(&paths).spawn().map_err(|e| msg(format!("Couldn't start the slicer: {e}")))?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Orphans and backups (orphans.rs, backup.rs)

#[tauri::command]
pub fn list_orphans(state: State<'_, AppState>, include_hidden: bool) -> AppResult<Vec<Orphan>> {
    orphans::list_orphans(&state.db.lock().unwrap(), include_hidden)
}

#[tauri::command]
pub fn reattach_orphan(state: State<'_, AppState>, orphan_id: i64, target_id: i64) -> AppResult<()> {
    touch(&state, orphan_id);
    orphans::reattach(&mut state.db.lock().unwrap(), orphan_id, target_id)
}

#[tauri::command]
pub fn drop_orphan(state: State<'_, AppState>, orphan_id: i64) -> AppResult<()> {
    orphans::drop_orphan(&state.db.lock().unwrap(), orphan_id)
}

/// The backups in a store's _Backup folder: the configured store, or `root` (first-run setup,
/// before settings are saved).
#[tauri::command]
pub async fn list_backups(state: State<'_, AppState>, root: Option<String>) -> AppResult<Vec<BackupInfo>> {
    let root = match root {
        Some(r) => r,
        None => store_root(&state)?,
    };
    backup::list_backups(Path::new(&root))
}

#[tauri::command]
pub async fn backup_now(state: State<'_, AppState>) -> AppResult<String> {
    let root = store_root(&state)?;
    let keep = state.settings.lock().unwrap().backups_kept as usize;
    let path = backup::write_backup(&state.db.lock().unwrap(), Path::new(&root), keep)?;
    Ok(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

/// Replaces the catalog with a backup, then (with a store configured) rescans so the index matches
/// the store again. Refused while a scan runs.
#[tauri::command]
pub async fn restore_backup(app: AppHandle, state: State<'_, AppState>, root: Option<String>, name: String) -> AppResult<()> {
    if state.scanning.load(Ordering::SeqCst) {
        return Err(msg("A scan is running; restore when it has finished"));
    }
    let configured = state.settings.lock().unwrap().store_root.clone();
    let root = root.or(configured.clone()).ok_or_else(|| msg("No store folder is set"))?;
    backup::restore(&mut state.db.lock().unwrap(), Path::new(&root), &name)?;
    if configured.is_some() {
        start_scan_inner(app, &state)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TidyProgress {
    pub done: usize,
    pub total: usize,
    pub current: String,
}

/// The tidy-up's proposals (docs/spec.md, "Tidying up the existing store"), read from disk.
#[tauri::command]
pub async fn plan_tidy(state: State<'_, AppState>, include_hidden: bool) -> AppResult<TidyPlan> {
    let root = store_root(&state)?;
    tidy::plan(Path::new(&root), include_hidden)
}

/// Runs the moves a person kept ticked, emitting "tidy-progress". It holds the scan flag while it
/// runs, so scans the watcher or the timer ask for wait (scan_again) instead of walking a store
/// that is being rearranged, and filing waits on the filing lock. A rescan follows.
#[tauri::command]
pub async fn run_tidy(app: AppHandle, state: State<'_, AppState>, moves: Vec<TidyMove>) -> AppResult<TidyResult> {
    let root = PathBuf::from(store_root(&state)?);
    if state.scanning.swap(true, Ordering::SeqCst) {
        return Err(msg("A scan is running; tidy up when it has finished"));
    }
    let result = (|| {
        let _one_at_a_time = state.filing.lock().unwrap();
        let mut conn = catalog::open(&paths::catalog_file())?;
        tidy::run(&mut conn, &root, &moves, |done, total, current| {
            let _ = app.emit("tidy-progress", TidyProgress { done, total, current: current.to_string() });
        })
    })();
    state.scanning.store(false, Ordering::SeqCst);
    let _ = start_scan_inner(app.clone(), &state);
    result
}

/// Writes the closing backup (docs/spec.md, "The catalog"). Quietly skipped when the share is down.
pub fn backup_on_exit(app: &AppHandle) {
    let state = app.state::<AppState>();
    let (root, keep) = {
        let s = state.settings.lock().unwrap();
        (s.store_root.clone(), s.backups_kept as usize)
    };
    let Some(root) = root else { return };
    if !Path::new(&root).is_dir() {
        return;
    }
    let db = state.db.lock().unwrap();
    match backup::write_backup(&db, Path::new(&root), keep) {
        Ok(path) => eprintln!("backup: wrote {}", path.display()),
        Err(e) => eprintln!("backup: {e}"),
    }
}

/// Drags a model's files out of the window into Explorer or the slicer, as a copy (dragout.rs):
/// the given files, or its default set. It answers when the drag ends: true when they were dropped.
#[tauri::command]
pub async fn drag_out(app: AppHandle, state: State<'_, AppState>, model_id: i64, rels: Vec<String>) -> AppResult<bool> {
    let root = store_root(&state)?;
    let paths = ops::model_file_paths(&state.db.lock().unwrap(), Path::new(&root), model_id, &rels)?;
    if paths.is_empty() {
        return Err(msg("This model has no 3D files to drag"));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        // Never let a failure here take the window down with it.
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dragout::drag_files(&paths)))
            .unwrap_or_else(|_| Err("The drag failed".into()));
        let _ = tx.send(ended);
    })
    .map_err(|e| msg(e.to_string()))?;
    let ended = tauri::async_runtime::spawn_blocking(move || rx.recv())
        .await
        .map_err(|e| msg(e.to_string()))?
        .map_err(|_| msg("The drag failed"))?;
    Ok(ended.map_err(msg)? == dragout::Ended::Dropped)
}

/// Opens a folder in Explorer. Only paths inside the store root are allowed.
#[tauri::command]
pub async fn open_in_explorer(state: State<'_, AppState>, path: String) -> AppResult<()> {
    let root = store_root(&state)?;
    let target = PathBuf::from(&path);
    if !target.starts_with(&root) {
        return Err(msg("Only folders inside the store can be opened"));
    }
    std::process::Command::new("explorer").arg(&target).spawn()?;
    Ok(())
}

/// Opens Explorer on an inbox item or a part of one, selected in its folder.
#[tauri::command]
pub async fn show_in_explorer(state: State<'_, AppState>, path: String) -> AppResult<()> {
    let target = inside_inbox(&state, &path)?;
    let mut cmd = std::process::Command::new("explorer");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer wants `/select,"path"` as written; Rust's own quoting would put the comma inside.
        cmd.raw_arg(format!("/select,\"{}\"", target.display()));
    }
    #[cfg(not(windows))]
    cmd.arg(&target);
    cmd.spawn()?;
    Ok(())
}

/// Reads the title, designer, tags and description from a model's source page, for review
/// (docs/spec.md, "Details from the source URL"). Saves nothing.
#[tauri::command]
pub async fn fetch_source(url: String) -> AppResult<SourceDetails> {
    tauri::async_runtime::spawn_blocking(move || source::fetch(&url)).await.map_err(|e| msg(e.to_string()))?
}
