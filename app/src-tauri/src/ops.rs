// Store operations (docs/spec.md, "Libraries", "The hidden library", "Deleting and the trash" and the
// model actions under "Browsing the store").
//
// Every operation inside the store is one rename of a folder on the share, which is atomic: it
// either happens or it doesn't. A rename refused because a file is open elsewhere (the slicer)
// gets a message that says so, and nothing changes. The catalog is updated after the rename; if
// that fails, the rename is undone.
//
// A deleted model goes to _Trash\<Library>\<Model> and keeps its catalog row (present = 0,
// trash_path set), so its tags and notes come back with it on restore. Trashed rows are never
// revived by a scan and never count as missing.

use crate::catalog::now_secs;
use crate::error::{msg, AppError, AppResult};
use crate::filing::{next_free_folder, sanitize_name};
use crate::layout::{self, HIDDEN_LIBRARY, TRASH_DIR};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MoveOutcome {
    /// True when nothing moved because the name is taken; the caller may retry with `suffix`.
    pub clash: bool,
    pub library_name: String,
    pub folder: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub model_id: i64,
    pub folder: String,
    pub library_name: String,
    pub hidden: bool,
    pub trashed_at: i64,
}

pub(crate) fn check_root(root: &Path) -> AppResult<()> {
    if root.is_dir() {
        Ok(())
    } else {
        Err(msg("The store is unavailable, so nothing can be changed right now"))
    }
}

/// Explains a failed rename. Windows refuses to rename a folder while a file in it is open
/// (sharing violation, or access denied for folders), which is almost always a slicer.
pub fn rename_error(e: io::Error, what: &str) -> AppError {
    match e.raw_os_error() {
        Some(5) | Some(32) | Some(33) => msg(format!(
            "Couldn't {what}: a file in it is open in another program (the slicer?). Close it and try again. Nothing was changed."
        )),
        _ => msg(format!("Couldn't {what}: {e}")),
    }
}

/// A name for a library or model: made safe for Windows. Library names may not start with `_`,
/// which marks reserved folders.
fn clean_name(raw: &str, library: bool) -> AppResult<String> {
    if raw.trim().is_empty() {
        return Err(msg("A name can't be empty"));
    }
    let name = sanitize_name(raw);
    if library && name.starts_with('_') {
        return Err(msg("Library names can't start with _ ; those folders are reserved"));
    }
    Ok(name)
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

pub(crate) struct ModelRow {
    pub library_id: i64,
    pub library: String,
    pub folder: String,
}

pub(crate) fn present_model(conn: &Connection, id: i64) -> AppResult<ModelRow> {
    conn.query_row(
        "SELECT m.library_id, l.name, m.folder FROM models m JOIN libraries l ON l.id = m.library_id
         WHERE m.id = ?1 AND m.present = 1",
        [id],
        |r| Ok(ModelRow { library_id: r.get(0)?, library: r.get(1)?, folder: r.get(2)? }),
    )
    .optional()?
    .ok_or_else(|| msg("That model no longer exists; rescan the store"))
}

pub(crate) fn present_library(conn: &Connection, id: i64) -> AppResult<(String, bool)> {
    conn.query_row("SELECT name, hidden FROM libraries WHERE id = ?1 AND present = 1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or_else(|| msg("That library no longer exists; rescan the store"))
}

/// Whether `folder` is taken in a library, on disk or by another present model in the catalog.
pub(crate) fn taken(conn: &Connection, lib_dir: &Path, library_id: i64, folder: &str, except_model: Option<i64>) -> AppResult<bool> {
    if lib_dir.join(folder).exists() {
        return Ok(true);
    }
    Ok(conn
        .query_row(
            "SELECT 1 FROM models WHERE library_id = ?1 AND folder = ?2 COLLATE NOCASE AND present = 1 AND id != ?3",
            params![library_id, folder, except_model.unwrap_or(-1)],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Renames on disk, then runs the catalog update; if the update fails, the rename is undone.
fn rename_then(from: &Path, to: &Path, what: &str, update: impl FnOnce() -> AppResult<()>) -> AppResult<()> {
    fs::rename(from, to).map_err(|e| rename_error(e, what))?;
    if let Err(e) = update() {
        let _ = fs::rename(to, from);
        return Err(e);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Libraries

/// Gives a library row this name: an existing row with the same name (a deleted library) is
/// brought back rather than duplicated.
fn library_row_for(conn: &Connection, name: &str, hidden: bool) -> AppResult<i64> {
    conn.execute(
        "INSERT INTO libraries (name, hidden, present) VALUES (?1, ?2, 1)
         ON CONFLICT(name) DO UPDATE SET name = excluded.name, present = 1",
        params![name, hidden],
    )?;
    Ok(conn.query_row("SELECT id FROM libraries WHERE name = ?1", [name], |r| r.get(0))?)
}

pub fn create_library(conn: &Connection, root: &Path, raw: &str) -> AppResult<i64> {
    check_root(root)?;
    let name = clean_name(raw, true)?;
    let dir = root.join(&name);
    if dir.exists() {
        return Err(msg(format!("There's already a folder called {name} in the store")));
    }
    fs::create_dir(&dir)?;
    library_row_for(conn, &name, false)
}

pub fn rename_library(conn: &mut Connection, root: &Path, id: i64, raw: &str) -> AppResult<String> {
    check_root(root)?;
    let (old, hidden) = present_library(conn, id)?;
    if hidden {
        return Err(msg("The hidden library can't be renamed"));
    }
    let name = clean_name(raw, true)?;
    if name == old {
        return Ok(name);
    }
    if !same_name(&name, &old) && root.join(&name).exists() {
        return Err(msg(format!("There's already a folder called {name} in the store")));
    }
    rename_then(&root.join(&old), &root.join(&name), "rename the library", || {
        let tx = conn.transaction()?;
        // A deleted library's row may still hold the name (its trashed models point at it): fold it in.
        if let Some(stale) = tx
            .query_row("SELECT id FROM libraries WHERE name = ?1 AND id != ?2", params![name, id], |r| r.get::<_, i64>(0))
            .optional()?
        {
            tx.execute("UPDATE models SET library_id = ?1 WHERE library_id = ?2", params![id, stale])?;
            tx.execute("DELETE FROM libraries WHERE id = ?1", [stale])?;
        }
        tx.execute("UPDATE libraries SET name = ?2 WHERE id = ?1", params![id, name])?;
        tx.commit()?;
        Ok(())
    })?;
    Ok(name)
}

/// Deletes an empty library folder. Windows clutter (desktop.ini, Thumbs.db) doesn't count as content.
pub fn delete_library(conn: &Connection, root: &Path, id: i64) -> AppResult<()> {
    check_root(root)?;
    let (name, hidden) = present_library(conn, id)?;
    if hidden {
        return Err(msg("The hidden library can't be deleted"));
    }
    let models: i64 = conn.query_row("SELECT COUNT(*) FROM models WHERE library_id = ?1 AND present = 1", [id], |r| r.get(0))?;
    if models > 0 {
        return Err(msg(format!("{name} still has {models} model{}; move or delete them first", if models == 1 { "" } else { "s" })));
    }
    let dir = root.join(&name);
    if dir.exists() {
        let mut clutter = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let entry_name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type()?.is_file() && layout::is_ignored_file(&entry_name) {
                clutter.push(entry.path());
            } else {
                return Err(msg(format!("The {name} folder still has {entry_name} in it; move or delete it first")));
            }
        }
        for f in clutter {
            fs::remove_file(f)?;
        }
        fs::remove_dir(&dir).map_err(|e| rename_error(e, "delete the library"))?;
    }
    conn.execute("UPDATE libraries SET present = 0 WHERE id = ?1", [id])?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Models

pub fn rename_model(conn: &Connection, root: &Path, id: i64, raw: &str) -> AppResult<String> {
    check_root(root)?;
    let m = present_model(conn, id)?;
    let name = clean_name(raw, false)?;
    if name == m.folder {
        return Ok(name);
    }
    let lib_dir = root.join(&m.library);
    if !same_name(&name, &m.folder) && taken(conn, &lib_dir, m.library_id, &name, Some(id))? {
        return Err(msg(format!("There's already a model called {name} in {}", display_library(&m.library))));
    }
    rename_then(&lib_dir.join(&m.folder), &lib_dir.join(&name), "rename the model", || {
        conn.execute("UPDATE models SET folder = ?2 WHERE id = ?1", params![id, name])?;
        Ok(())
    })?;
    Ok(name)
}

fn display_library(name: &str) -> &str {
    if layout::is_hidden_library(name) { "Hidden" } else { name }
}

/// Moves a model to another library. When the name is taken there, nothing moves and the outcome
/// says so, unless `suffix` asks for "Name (2)".
pub fn move_model(conn: &Connection, root: &Path, id: i64, library_id: i64, suffix: bool) -> AppResult<MoveOutcome> {
    check_root(root)?;
    let m = present_model(conn, id)?;
    let (library, _) = present_library(conn, library_id)?;
    if m.library_id == library_id {
        return Ok(MoveOutcome { clash: false, library_name: library, folder: m.folder });
    }
    let to_dir = root.join(&library);
    if !to_dir.is_dir() {
        return Err(msg(format!("The {library} folder is missing; rescan the store")));
    }
    let mut folder = m.folder.clone();
    if taken(conn, &to_dir, library_id, &folder, Some(id))? {
        if !suffix {
            return Ok(MoveOutcome { clash: true, library_name: library, folder });
        }
        folder = next_free_folder(&to_dir, &folder);
    }
    rename_then(&root.join(&m.library).join(&m.folder), &to_dir.join(&folder), "move the model", || {
        conn.execute("UPDATE models SET library_id = ?2, folder = ?3 WHERE id = ?1", params![id, library_id, folder])?;
        Ok(())
    })?;
    Ok(MoveOutcome { clash: false, library_name: library, folder })
}

/// Moves a model into the hidden library, numbering it if the name is taken there: asking would
/// mean showing what's hidden.
pub fn hide_model(conn: &Connection, root: &Path, id: i64) -> AppResult<MoveOutcome> {
    check_root(root)?;
    let hidden_dir = root.join(HIDDEN_LIBRARY);
    if !hidden_dir.exists() {
        fs::create_dir(&hidden_dir)?;
    }
    let hidden_id = library_row_for(conn, HIDDEN_LIBRARY, true)?;
    conn.execute("UPDATE libraries SET hidden = 1 WHERE id = ?1", [hidden_id])?;
    move_model(conn, root, id, hidden_id, true)
}

// ---------------------------------------------------------------------------------------------
// The trash

pub fn trash_model(conn: &Connection, root: &Path, id: i64) -> AppResult<()> {
    check_root(root)?;
    let m = present_model(conn, id)?;
    let trash_dir = root.join(TRASH_DIR).join(&m.library);
    fs::create_dir_all(&trash_dir)?;
    let name = if trash_dir.join(&m.folder).exists() { next_free_folder(&trash_dir, &m.folder) } else { m.folder.clone() };
    let trash_rel = format!("{}/{}", m.library, name);
    rename_then(&root.join(&m.library).join(&m.folder), &trash_dir.join(&name), "delete the model", || {
        conn.execute(
            "UPDATE models SET present = 0, missing_since = NULL, trash_path = ?2, trashed_at = ?3 WHERE id = ?1",
            params![id, trash_rel, now_secs()],
        )?;
        Ok(())
    })
}

pub fn list_trash(conn: &Connection, include_hidden: bool) -> AppResult<Vec<TrashItem>> {
    let mut stmt = conn.prepare(
        "SELECT m.id, m.folder, l.name, l.hidden, m.trashed_at FROM models m JOIN libraries l ON l.id = m.library_id
         WHERE m.trash_path IS NOT NULL AND (?1 OR l.hidden = 0)
         ORDER BY m.trashed_at DESC",
    )?;
    let rows = stmt.query_map([include_hidden], |r| {
        Ok(TrashItem { model_id: r.get(0)?, folder: r.get(1)?, library_name: r.get(2)?, hidden: r.get(3)?, trashed_at: r.get(4)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Puts a trashed model back in its library (recreating the library's folder if it was deleted).
/// When the name is taken there, nothing moves unless `suffix` asks for "Name (2)".
pub fn restore_model(conn: &Connection, root: &Path, id: i64, suffix: bool) -> AppResult<MoveOutcome> {
    check_root(root)?;
    let (library_id, library, folder, trash_rel): (i64, String, String, String) = conn
        .query_row(
            "SELECT m.library_id, l.name, m.folder, m.trash_path FROM models m JOIN libraries l ON l.id = m.library_id
             WHERE m.id = ?1 AND m.trash_path IS NOT NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
        .ok_or_else(|| msg("That model isn't in the trash"))?;
    let from = root.join(TRASH_DIR).join(&trash_rel);
    if !from.is_dir() {
        conn.execute("DELETE FROM models WHERE id = ?1", [id])?;
        return Err(msg("That model is no longer in the trash folder; it was removed outside the app"));
    }
    let lib_dir = root.join(&library);
    if !lib_dir.exists() {
        fs::create_dir(&lib_dir)?;
    }
    conn.execute("UPDATE libraries SET present = 1 WHERE id = ?1", [library_id])?;
    let mut target = folder.clone();
    if taken(conn, &lib_dir, library_id, &target, Some(id))? {
        if !suffix {
            return Ok(MoveOutcome { clash: true, library_name: library, folder });
        }
        target = next_free_folder(&lib_dir, &target);
    }
    rename_then(&from, &lib_dir.join(&target), "restore the model", || {
        conn.execute(
            "UPDATE models SET present = 1, folder = ?2, trash_path = NULL, trashed_at = NULL WHERE id = ?1",
            params![id, target],
        )?;
        Ok(())
    })?;
    remove_empty_trash_dirs(root);
    Ok(MoveOutcome { clash: false, library_name: library, folder: target })
}

/// Removes trashed models for good: all of them (that are visible), or only those trashed more
/// than `older_than_secs` ago. Returns how many were removed.
pub fn empty_trash(conn: &Connection, root: &Path, older_than_secs: Option<i64>, include_hidden: bool) -> AppResult<usize> {
    check_root(root)?;
    let cutoff = older_than_secs.map(|s| now_secs() - s);
    let mut stmt = conn.prepare(
        "SELECT m.id, m.trash_path FROM models m JOIN libraries l ON l.id = m.library_id
         WHERE m.trash_path IS NOT NULL AND (?1 IS NULL OR m.trashed_at < ?1) AND (?2 OR l.hidden = 0)",
    )?;
    let doomed: Vec<(i64, String)> =
        stmt.query_map(params![cutoff, include_hidden], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let mut removed = 0;
    for (id, rel) in doomed {
        let dir = root.join(TRASH_DIR).join(&rel);
        match fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                eprintln!("trash: couldn't remove {}: {e}", dir.display());
                continue;
            }
        }
        conn.execute("DELETE FROM models WHERE id = ?1", [id])?;
        removed += 1;
    }
    remove_empty_trash_dirs(root);
    Ok(removed)
}

/// Tidies _Trash\<Library> folders left empty.
fn remove_empty_trash_dirs(root: &Path) {
    if let Ok(entries) = fs::read_dir(root.join(TRASH_DIR)) {
        for e in entries.flatten() {
            let _ = fs::remove_dir(e.path()); // fails, harmlessly, when not empty
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Files for the slicer and for dragging out

/// The files that represent a model outside the app: the meshes directly in its folder, or if it
/// has none, its G-code files, or failing that, every 3D file.
pub fn default_files(rels: &[String]) -> Vec<String> {
    let direct = |r: &&String| !r.contains('/');
    let ext = |r: &String| layout::extension(r);
    let meshes: Vec<String> = rels.iter().filter(direct).filter(|r| matches!(ext(r).as_str(), "stl" | "obj" | "3mf")).cloned().collect();
    if !meshes.is_empty() {
        return meshes;
    }
    let gcode: Vec<String> = rels.iter().filter(direct).filter(|r| ext(r) == "gcode").cloned().collect();
    if !gcode.is_empty() {
        return gcode;
    }
    rels.iter().filter(|r| layout::kind_of(r).is_3d()).cloned().collect()
}

/// Absolute paths of a model's files: the ones asked for (each must belong to the model), or the
/// default set.
pub fn model_file_paths(conn: &Connection, root: &Path, id: i64, wanted: &[String]) -> AppResult<Vec<PathBuf>> {
    let m = present_model(conn, id)?;
    let mut stmt = conn.prepare("SELECT rel_path FROM files WHERE model_id = ?1 ORDER BY rel_path")?;
    let rels: Vec<String> = stmt.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let chosen = if wanted.is_empty() {
        default_files(&rels)
    } else {
        for w in wanted {
            if !rels.contains(w) {
                return Err(msg(format!("{w} isn't part of this model")));
            }
        }
        wanted.to_vec()
    };
    let dir = root.join(&m.library).join(&m.folder);
    chosen.iter().map(|r| Ok(dir.join(crate::preview::safe_rel(r)?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, ModelQuery};
    use crate::scan;

    struct World {
        _dir: tempfile::TempDir,
        root: PathBuf,
        conn: Connection,
    }

    fn world() -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        for (rel, body) in [
            ("Tools/Cable clip/clip.stl", "solid c"),
            ("Tools/Hook/hook.stl", "solid h"),
            ("Tools/Hook/hook.3mf", "3mf"),
            ("Tools/Hook/supported/hook_s.stl", "solid s"),
            ("Miniatures/Knight/knight.stl", "solid k"),
            ("Miniatures/Cable clip/other.stl", "solid o"),
            ("Prints/Job/job.gcode", "; g"),
        ] {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
        fs::create_dir_all(root.join("Empty")).unwrap();
        fs::write(root.join("Empty/desktop.ini"), "x").unwrap();
        let mut conn = catalog::open_in_memory().unwrap();
        scan::scan(&mut conn, &root, |_| {}).unwrap();
        World { _dir: dir, root, conn }
    }

    impl World {
        fn lib(&self, name: &str) -> i64 {
            catalog::list_libraries(&self.conn, true).unwrap().into_iter().find(|l| l.name == name).unwrap().id
        }
        fn model(&self, lib: &str, folder: &str) -> i64 {
            catalog::list_models(&self.conn, &ModelQuery { include_hidden: true, ..Default::default() })
                .unwrap()
                .into_iter()
                .find(|m| m.library_name == lib && m.folder == folder)
                .unwrap_or_else(|| panic!("no {lib}/{folder}"))
                .id
        }
        fn names(&self) -> Vec<String> {
            let mut v: Vec<String> = catalog::list_models(&self.conn, &ModelQuery { include_hidden: true, ..Default::default() })
                .unwrap()
                .into_iter()
                .map(|m| format!("{}/{}", m.library_name, m.folder))
                .collect();
            v.sort();
            v
        }
    }

    #[test]
    fn libraries_are_created_renamed_and_deleted_only_when_empty() {
        let mut w = world();
        let id = create_library(&w.conn, &w.root, "Gifts: 2026").unwrap();
        assert!(w.root.join("Gifts_ 2026").is_dir());
        assert!(create_library(&w.conn, &w.root, "gifts_ 2026").is_err(), "names are case-insensitive");
        assert!(create_library(&w.conn, &w.root, "_Secret").is_err(), "reserved");

        assert_eq!(rename_library(&mut w.conn, &w.root, id, "Gifts").unwrap(), "Gifts");
        assert!(w.root.join("Gifts").is_dir() && !w.root.join("Gifts_ 2026").exists());
        assert!(rename_library(&mut w.conn, &w.root, id, "Tools").is_err(), "taken");

        let tools = w.lib("Tools");
        assert!(delete_library(&w.conn, &w.root, tools).unwrap_err().to_string().contains("move or delete them first"));
        let empty = w.lib("Empty");
        delete_library(&w.conn, &w.root, empty).unwrap();
        assert!(!w.root.join("Empty").exists(), "desktop.ini doesn't count as content");
        assert!(!catalog::list_libraries(&w.conn, true).unwrap().iter().any(|l| l.name == "Empty"));
        // The name can be used again.
        create_library(&w.conn, &w.root, "Empty").unwrap();
    }

    #[test]
    fn models_are_renamed_and_moved_with_clashes_reported() {
        let w = world();
        let hook = w.model("Tools", "Hook");
        assert_eq!(rename_model(&w.conn, &w.root, hook, "Wall hook").unwrap(), "Wall hook");
        assert!(w.root.join("Tools/Wall hook/supported/hook_s.stl").exists());
        assert!(rename_model(&w.conn, &w.root, hook, "Cable clip").is_err(), "taken in Tools");
        assert_eq!(rename_model(&w.conn, &w.root, hook, "wall HOOK").unwrap(), "wall HOOK", "case-only rename");

        let clip = w.model("Tools", "Cable clip");
        let minis = w.lib("Miniatures");
        let first = move_model(&w.conn, &w.root, clip, minis, false).unwrap();
        assert!(first.clash, "Miniatures already has a Cable clip");
        assert!(w.root.join("Tools/Cable clip").exists(), "nothing moved");
        let second = move_model(&w.conn, &w.root, clip, minis, true).unwrap();
        assert_eq!(second.folder, "Cable clip (2)");
        assert!(w.root.join("Miniatures/Cable clip (2)/clip.stl").exists());
        assert_eq!(w.model("Miniatures", "Cable clip (2)"), clip, "same model row, same metadata");
    }

    #[test]
    fn hiding_moves_into_the_hidden_library() {
        let w = world();
        let knight = w.model("Miniatures", "Knight");
        hide_model(&w.conn, &w.root, knight).unwrap();
        assert!(w.root.join("_Hidden/Knight/knight.stl").exists());
        let visible = catalog::list_models(&w.conn, &ModelQuery::default()).unwrap();
        assert!(!visible.iter().any(|m| m.id == knight));
    }

    #[test]
    fn trash_keeps_metadata_and_restores_with_clash_handling() {
        let mut w = world();
        let knight = w.model("Miniatures", "Knight");
        catalog::set_tags(&mut w.conn, knight, &["hero".into()]).unwrap();
        trash_model(&w.conn, &w.root, knight).unwrap();
        assert!(w.root.join("_Trash/Miniatures/Knight/knight.stl").exists());
        assert!(!w.names().contains(&"Miniatures/Knight".to_string()));
        assert_eq!(list_trash(&w.conn, false).unwrap().len(), 1);

        // A rescan neither revives nor forgets it.
        scan::scan(&mut w.conn, &w.root.clone(), |_| {}).unwrap();
        assert_eq!(list_trash(&w.conn, false).unwrap().len(), 1);

        // Meanwhile a new Knight appears; restoring asks, then numbers.
        fs::create_dir_all(w.root.join("Miniatures/Knight")).unwrap();
        fs::write(w.root.join("Miniatures/Knight/new.stl"), "solid n").unwrap();
        scan::scan(&mut w.conn, &w.root.clone(), |_| {}).unwrap();
        assert_ne!(w.model("Miniatures", "Knight"), knight, "the new folder is a new model, not the trashed one");
        assert!(restore_model(&w.conn, &w.root, knight, false).unwrap().clash);
        let back = restore_model(&w.conn, &w.root, knight, true).unwrap();
        assert_eq!(back.folder, "Knight (2)");
        assert!(w.root.join("Miniatures/Knight (2)/knight.stl").exists());
        let tags: i64 = w.conn.query_row("SELECT COUNT(*) FROM tags WHERE model_id = ?1", [knight], |r| r.get(0)).unwrap();
        assert_eq!(tags, 1, "tags came back");
        assert!(!w.root.join("_Trash/Miniatures").exists(), "empty trash folders are tidied");
    }

    #[test]
    fn emptying_the_trash_removes_old_or_all_items_for_good() {
        let w = world();
        let knight = w.model("Miniatures", "Knight");
        let hook = w.model("Tools", "Hook");
        trash_model(&w.conn, &w.root, knight).unwrap();
        trash_model(&w.conn, &w.root, hook).unwrap();
        w.conn.execute("UPDATE models SET trashed_at = trashed_at - 40 * 86400 WHERE id = ?1", [knight]).unwrap();

        assert_eq!(empty_trash(&w.conn, &w.root, Some(30 * 86400), true).unwrap(), 1);
        assert!(!w.root.join("_Trash/Miniatures").exists());
        assert!(w.root.join("_Trash/Tools/Hook").exists());
        let gone: i64 = w.conn.query_row("SELECT COUNT(*) FROM models WHERE id = ?1", [knight], |r| r.get(0)).unwrap();
        assert_eq!(gone, 0);

        assert_eq!(empty_trash(&w.conn, &w.root, None, true).unwrap(), 1);
        assert!(list_trash(&w.conn, true).unwrap().is_empty());
    }

    #[test]
    fn slicer_files_default_to_the_direct_meshes() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(default_files(&s(&["hook.stl", "hook.3mf", "supported/hook_s.stl", "photo.png"])), s(&["hook.stl", "hook.3mf"]));
        assert_eq!(default_files(&s(&["job.gcode", "notes.txt"])), s(&["job.gcode"]));
        assert_eq!(default_files(&s(&["sub/a.stl", "b.png"])), s(&["sub/a.stl"]));
        let w = world();
        let hook = w.model("Tools", "Hook");
        assert!(model_file_paths(&w.conn, &w.root, hook, &s(&["../../evil"])).is_err());
        assert_eq!(model_file_paths(&w.conn, &w.root, hook, &[]).unwrap().len(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_file_stops_a_rename_cleanly() {
        use std::os::windows::fs::OpenOptionsExt;
        let w = world();
        let knight = w.model("Miniatures", "Knight");
        // Like a slicer: the file is open without sharing delete access.
        let _held = fs::OpenOptions::new().read(true).share_mode(1).open(w.root.join("Miniatures/Knight/knight.stl")).unwrap();
        let err = rename_model(&w.conn, &w.root, knight, "Paladin").unwrap_err().to_string();
        assert!(err.contains("open in another program"), "{err}");
        assert!(w.root.join("Miniatures/Knight/knight.stl").exists(), "nothing moved");
        assert_eq!(w.model("Miniatures", "Knight"), knight, "catalog unchanged");
    }
}
