// The store scanner (docs/spec.md, "Keeping the catalog in step with the store").
//
// Walks store root → libraries → model folders → files, and brings the catalog's index in line:
// libraries and models found are upserted, files are replaced per model, and only 3D files are
// hashed (BLAKE3), and only when their size or modified time changed since the last scan.
//
// Hashing is slow over SMB, so it happens outside any write transaction; each model is then
// written in one short transaction, and the UI's own connection keeps working during a scan.
//
// Models are marked missing only after a *complete* walk: if the share drops mid-scan the walk
// errors out first, so an unreachable store never orphans the catalog.

use crate::catalog::now_secs;
use crate::error::{msg, AppResult};
use crate::layout::{self, FileKind};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Instant, UNIX_EPOCH};
use walkdir::WalkDir;

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub models: u64,
    pub files: u64,
    pub hashed: u64,
    pub bytes_hashed: u64,
    pub current: String,
}

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub libraries: u64,
    pub models: u64,
    pub files: u64,
    pub hashed: u64,
    pub missing: u64,
    /// Missing models recognised in a renamed or moved folder (orphans::rematch).
    pub reattached: u64,
    pub misfits: u64,
    pub millis: u64,
}

struct DiskFile {
    rel: String,
    size: i64,
    mtime: i64,
    kind: FileKind,
    hash: Option<String>,
}

pub fn hash_file(path: &Path) -> std::io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(fs::File::open(path)?)?;
    Ok(hasher.finalize().to_hex().to_string())
}

fn mtime_ms(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
pub fn scan(conn: &mut Connection, root: &Path, on_progress: impl FnMut(&Progress)) -> AppResult<ScanReport> {
    scan_keeping(conn, root, on_progress, Vec::new)
}

/// Indexes one model folder right away, e.g. just after filing into it. Returns the model id.
pub fn index_model(conn: &mut Connection, root: &Path, library_name: &str, folder: &str) -> AppResult<i64> {
    let library_id: i64 = conn.query_row("SELECT id FROM libraries WHERE name = ?1", [library_name], |r| r.get(0))?;
    let (model_id, _) = upsert_model(conn, library_id, folder, now_secs())?;
    let mut progress = Progress::default();
    let files = read_model_folder(conn, model_id, &root.join(library_name).join(folder), &mut progress, &mut |_: &Progress| {})?;
    write_model(conn, model_id, folder, &files)?;
    Ok(model_id)
}

/// A full scan. `keep` is asked at the end for models created meanwhile (by filing): the walk may
/// have passed their library before they existed, and they must not be marked missing.
pub fn scan_keeping(
    conn: &mut Connection,
    root: &Path,
    mut on_progress: impl FnMut(&Progress),
    keep: impl Fn() -> Vec<i64>,
) -> AppResult<ScanReport> {
    let started = Instant::now();
    let now = now_secs();
    let root_meta = fs::metadata(root).map_err(|e| msg(format!("Store unavailable: {} ({e})", root.display())))?;
    if !root_meta.is_dir() {
        return Err(msg(format!("Store unavailable: {} is not a folder", root.display())));
    }
    conn.execute(
        "INSERT INTO scans (started_at, store_root) VALUES (?1, ?2)",
        params![now, root.to_string_lossy()],
    )?;
    let scan_id = conn.last_insert_rowid();

    let result = scan_inner(conn, root, now, started, &mut on_progress, &keep);
    let finished = now_secs();
    match &result {
        Ok(r) => conn.execute(
            "UPDATE scans SET finished_at = ?2, ok = 1, summary = ?3 WHERE id = ?1",
            params![scan_id, finished, serde_json::to_string(r).unwrap_or_default()],
        )?,
        Err(e) => conn.execute(
            "UPDATE scans SET finished_at = ?2, ok = 0, summary = ?3 WHERE id = ?1",
            params![scan_id, finished, e.to_string()],
        )?,
    };
    result
}

fn scan_inner(
    conn: &mut Connection,
    root: &Path,
    now: i64,
    started: Instant,
    on_progress: &mut impl FnMut(&Progress),
    keep: &impl Fn() -> Vec<i64>,
) -> AppResult<ScanReport> {
    let mut progress = Progress::default();
    let mut report = ScanReport::default();
    let mut misfits: Vec<(String, String, i64)> = Vec::new();

    // Store root: libraries, and 3D files that sit loose in the root.
    let mut library_names = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            if layout::is_library_dir(&name) {
                library_names.push(name);
            }
        } else if ft.is_file() && layout::kind_of(&name).is_3d() {
            let size = entry.metadata().map(|m| m.len() as i64).unwrap_or(0);
            misfits.push((name, "3D file directly in the store root".into(), size));
        }
    }

    let mut seen_models: HashSet<i64> = HashSet::new();
    let mut new_models: Vec<i64> = Vec::new();
    let mut seen_libraries: Vec<(i64, String)> = Vec::new();
    {
        let tx = conn.transaction()?;
        for name in &library_names {
            tx.execute(
                "INSERT INTO libraries (name, hidden, present) VALUES (?1, ?2, 1)
                 ON CONFLICT(name) DO UPDATE SET name = excluded.name, hidden = excluded.hidden, present = 1",
                params![name, layout::is_hidden_library(name)],
            )?;
            let id: i64 = tx.query_row("SELECT id FROM libraries WHERE name = ?1", [name], |r| r.get(0))?;
            seen_libraries.push((id, name.clone()));
        }
        tx.commit()?;
    }
    report.libraries = seen_libraries.len() as u64;

    for (library_id, library_name) in &seen_libraries {
        let library_dir = root.join(library_name);
        let mut model_folders = Vec::new();
        for entry in fs::read_dir(&library_dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let ft = entry.file_type()?;
            if ft.is_dir() {
                model_folders.push(name);
            } else if ft.is_file() && layout::kind_of(&name).is_3d() {
                let size = entry.metadata().map(|m| m.len() as i64).unwrap_or(0);
                misfits.push((
                    format!("{library_name}/{name}"),
                    "3D file directly in a library, not in a model folder".into(),
                    size,
                ));
            }
        }

        for folder in model_folders {
            let (model_id, is_new) = upsert_model(conn, *library_id, &folder, now)?;
            seen_models.insert(model_id);
            if is_new {
                new_models.push(model_id);
            }
            let files = read_model_folder(conn, model_id, &library_dir.join(&folder), &mut progress, on_progress)?;
            write_model(conn, model_id, &folder, &files)?;
            progress.models += 1;
            report.files += files.len() as u64;
            on_progress(&progress);
        }
    }

    // The walk completed: anything not seen (or filed meanwhile) is missing, and the misfit list
    // is replaced.
    seen_models.extend(keep());
    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE libraries SET present = 0 WHERE id NOT IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&seen_libraries.iter().map(|(id, _)| *id).collect::<Vec<_>>())?],
    )?;
    let missing = tx.execute(
        "UPDATE models SET present = 0, missing_since = ?2
         WHERE present = 1 AND id NOT IN (SELECT value FROM json_each(?1))",
        params![serde_json::to_string(&seen_models.iter().collect::<Vec<_>>())?, now],
    )?;
    tx.execute("DELETE FROM misfits", [])?;
    for (rel, reason, size) in &misfits {
        tx.execute("INSERT OR REPLACE INTO misfits (rel_path, reason, size) VALUES (?1, ?2, ?3)", params![rel, reason, size])?;
    }
    tx.commit()?;

    // Folders renamed or moved outside the app: give the missing model its new folder back.
    report.reattached = crate::orphans::rematch(conn, &new_models)? as u64;

    report.models = seen_models.len() as u64;
    report.hashed = progress.hashed;
    report.missing = (missing as u64).saturating_sub(report.reattached);
    report.misfits = misfits.len() as u64;
    report.millis = started.elapsed().as_millis() as u64;
    Ok(report)
}

/// Finds the model row for library/folder: the present one, else a missing one with the same path
/// (it came back), else a new row. A trashed model is never revived: a new folder with its old
/// name is a different model.
fn upsert_model(conn: &Connection, library_id: i64, folder: &str, now: i64) -> AppResult<(i64, bool)> {
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM models WHERE library_id = ?1 AND folder = ?2 COLLATE NOCASE AND present = 1",
            params![library_id, folder],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    {
        conn.execute("UPDATE models SET folder = ?2 WHERE id = ?1", params![id, folder])?;
        return Ok((id, false));
    }
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM models WHERE library_id = ?1 AND folder = ?2 COLLATE NOCASE AND present = 0
               AND trash_path IS NULL
             ORDER BY missing_since DESC LIMIT 1",
            params![library_id, folder],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    {
        conn.execute(
            "UPDATE models SET folder = ?2, present = 1, missing_since = NULL WHERE id = ?1",
            params![id, folder],
        )?;
        return Ok((id, false));
    }
    conn.execute(
        "INSERT INTO models (library_id, folder, added_at) VALUES (?1, ?2, ?3)",
        params![library_id, folder, now],
    )?;
    Ok((conn.last_insert_rowid(), true))
}

fn read_model_folder(
    conn: &Connection,
    model_id: i64,
    dir: &Path,
    progress: &mut Progress,
    on_progress: &mut impl FnMut(&Progress),
) -> AppResult<Vec<DiskFile>> {
    let mut known: HashMap<String, (i64, i64, Option<String>)> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT rel_path, size, mtime, hash FROM files WHERE model_id = ?1")?;
        for row in stmt.query_map([model_id], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))? {
            let (rel, v) = row?;
            known.insert(rel, v);
        }
    }

    // The model folder itself must be readable; a vanished folder mid-scan is an error, not "empty".
    fs::read_dir(dir)?;

    let mut files = Vec::new();
    for entry in WalkDir::new(dir).min_depth(1).follow_links(false) {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                eprintln!("scan: skipping unreadable entry under {}: {e}", dir.display());
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if layout::is_ignored_file(&name) {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(dir) else { continue };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let Ok(meta) = entry.metadata() else { continue };
        let size = meta.len() as i64;
        let mtime = mtime_ms(&meta);
        let kind = layout::kind_of(&name);

        let hash = match known.get(&rel) {
            Some((s, m, h)) if *s == size && *m == mtime && (h.is_some() || !kind.is_3d()) => h.clone(),
            _ if kind.is_3d() => {
                progress.current = rel.clone();
                match hash_file(entry.path()) {
                    Ok(h) => {
                        progress.hashed += 1;
                        progress.bytes_hashed += size as u64;
                        Some(h)
                    }
                    Err(e) => {
                        eprintln!("scan: could not hash {}: {e}", entry.path().display());
                        None
                    }
                }
            }
            _ => None,
        };
        progress.files += 1;
        on_progress(progress);
        files.push(DiskFile { rel, size, mtime, kind, hash });
    }
    Ok(files)
}

/// What's wrong with a model folder, if anything. Files in inner folders (`files\`, `Supported\`, a
/// same-named wrapper) count as directly inside, as they do for the tidy-up.
fn model_issue(folder: &str, files: &[DiskFile]) -> Option<&'static str> {
    let any_3d = files.iter().any(|f| f.kind.is_3d());
    let direct_3d = files.iter().any(|f| f.kind.is_3d() && layout::counts_as_direct(folder, &f.rel));
    if !any_3d {
        Some("No 3D files in this folder")
    } else if !direct_3d {
        Some("No 3D files directly inside: probably a grouping folder")
    } else {
        None
    }
}

fn write_model(conn: &mut Connection, model_id: i64, folder: &str, files: &[DiskFile]) -> AppResult<()> {
    let tx = conn.transaction()?;
    tx.execute("UPDATE models SET issue = ?2 WHERE id = ?1", params![model_id, model_issue(folder, files)])?;
    tx.execute("DELETE FROM files WHERE model_id = ?1", [model_id])?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO files (model_id, rel_path, size, mtime, kind, hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for f in files {
            stmt.execute(params![model_id, f.rel, f.size, f.mtime, f.kind.as_str(), f.hash])?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, ModelQuery};

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    fn sample_store() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "Miniatures/Goblin/goblin_body.stl", "solid a");
        write(r, "Miniatures/Goblin/goblin_base.stl", "solid b");
        write(r, "Miniatures/Goblin/photo.png", "png");
        write(r, "Miniatures/Goblin/supported/goblin_sup.stl", "solid c");
        write(r, "Miniatures/DnD/Monsters/Orc/orc.stl", "solid d");
        write(r, "Miniatures/loose.stl", "solid e");
        write(r, "Tools/Photos only/ref.jpg", "jpg");
        write(r, "Tools/Clip/clip.stl", "solid f");
        write(r, "Tools/Clip/desktop.ini", "x");
        write(r, "Tools/Lamp/files/lamp.stl", "solid l"); // a download's files folder: fits
        write(r, "Tools/Lamp/images/lamp.jpg", "jpg");
        write(r, "_Hidden/Secret/secret.stl", "solid g");
        write(r, "_Trash/Old/old.stl", "solid h");
        write(r, "stray.stl", "solid i");
        write(r, "notes.txt", "not 3d");
        dir
    }

    fn names(conn: &Connection, include_hidden: bool) -> Vec<String> {
        catalog::list_models(conn, &ModelQuery { include_hidden, ..Default::default() })
            .unwrap()
            .into_iter()
            .map(|m| format!("{}/{}", m.library_name, m.folder))
            .collect()
    }

    #[test]
    fn indexes_libraries_models_files_and_misfits() {
        let store = sample_store();
        let mut conn = catalog::open_in_memory().unwrap();
        let report = scan(&mut conn, store.path(), |_| {}).unwrap();

        assert_eq!(report.libraries, 3); // Miniatures, Tools, _Hidden (not _Trash)
        assert_eq!(names(&conn, false), vec!["Tools/Clip", "Miniatures/DnD", "Miniatures/Goblin", "Tools/Lamp", "Tools/Photos only"]);
        assert_eq!(names(&conn, true).len(), 6);

        let libs = catalog::list_libraries(&conn, false).unwrap();
        assert_eq!(libs.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), vec!["Miniatures", "Tools"]);
        assert_eq!(catalog::list_libraries(&conn, true).unwrap().last().unwrap().name, "_Hidden");

        let goblin = catalog::list_models(&conn, &ModelQuery { search: Some("goblin".into()), ..Default::default() }).unwrap();
        assert_eq!(goblin.len(), 1);
        assert_eq!(goblin[0].file_count, 4);
        assert_eq!(goblin[0].three_d_count, 3);
        assert_eq!(goblin[0].kinds, vec!["image", "mesh"]);
        assert!(goblin[0].issue.is_none());

        let misfits = catalog::list_misfits(&conn, false).unwrap();
        let paths: Vec<_> = misfits.iter().map(|m| m.rel_path.as_str()).collect();
        assert!(paths.contains(&"stray.stl"));
        assert!(paths.contains(&"Miniatures/loose.stl"));
        assert!(paths.contains(&"Miniatures/DnD")); // grouping folder
        assert!(paths.contains(&"Tools/Photos only")); // no 3D files
        assert!(!paths.contains(&"Tools/Lamp"), "a files folder is an inner folder");
        assert!(!paths.contains(&"notes.txt"));
        assert!(!paths.iter().any(|p| p.starts_with("_Hidden")));

        // desktop.ini is never recorded.
        let clip = catalog::list_models(&conn, &ModelQuery { search: Some("clip".into()), ..Default::default() }).unwrap();
        assert_eq!(clip[0].file_count, 1);
    }

    #[test]
    fn rescans_keep_hashes_and_metadata_and_mark_missing() {
        let store = sample_store();
        let mut conn = catalog::open_in_memory().unwrap();
        scan(&mut conn, store.path(), |_| {}).unwrap();
        let goblin_id = catalog::list_models(&conn, &ModelQuery { search: Some("goblin".into()), ..Default::default() })
            .unwrap()[0]
            .id;
        catalog::set_tags(&mut conn, goblin_id, &["DnD".into()]).unwrap();

        // Nothing changed: nothing is re-hashed.
        let again = scan(&mut conn, store.path(), |_| {}).unwrap();
        assert_eq!(again.hashed, 0);

        // The folder goes away: the model is kept as missing, with its tags.
        fs::rename(store.path().join("Miniatures/Goblin"), store.path().join("goblin-elsewhere")).unwrap();
        let report = scan(&mut conn, store.path(), |_| {}).unwrap();
        assert_eq!(report.missing, 1);
        assert!(!names(&conn, false).contains(&"Miniatures/Goblin".to_string()));
        let tags: i64 = conn.query_row("SELECT COUNT(*) FROM tags WHERE model_id = ?1", [goblin_id], |r| r.get(0)).unwrap();
        assert_eq!(tags, 1);

        // It comes back at the same path: same row, tags intact.
        fs::rename(store.path().join("goblin-elsewhere"), store.path().join("Miniatures/Goblin")).unwrap();
        scan(&mut conn, store.path(), |_| {}).unwrap();
        let back = catalog::list_models(&conn, &ModelQuery { tag: Some("dnd".into()), ..Default::default() }).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].id, goblin_id);
    }

    #[test]
    fn unreachable_store_changes_nothing() {
        let store = sample_store();
        let mut conn = catalog::open_in_memory().unwrap();
        scan(&mut conn, store.path(), |_| {}).unwrap();
        let before = names(&conn, true);
        let err = scan(&mut conn, &store.path().join("does-not-exist"), |_| {}).unwrap_err();
        assert!(err.to_string().starts_with("Store unavailable"));
        assert_eq!(names(&conn, true), before);
    }

    #[test]
    fn search_filters_combine() {
        let store = sample_store();
        let mut conn = catalog::open_in_memory().unwrap();
        scan(&mut conn, store.path(), |_| {}).unwrap();
        let by_file = catalog::list_models(&conn, &ModelQuery { search: Some("goblin_sup".into()), ..Default::default() }).unwrap();
        assert_eq!(by_file.len(), 1);
        let images = catalog::list_models(&conn, &ModelQuery { kind: Some("image".into()), ..Default::default() }).unwrap();
        assert_eq!(images.len(), 3); // Goblin, Photos only, Lamp
        let hidden_search =
            catalog::list_models(&conn, &ModelQuery { search: Some("secret".into()), ..Default::default() }).unwrap();
        assert!(hidden_search.is_empty());
    }
}
