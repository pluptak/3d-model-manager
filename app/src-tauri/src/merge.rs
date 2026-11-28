// Merging one model into another (docs/spec.md, "Merging models"): a model tile dropped on another.
// And its reverse, splitting (docs/spec.md, "Splitting a model"): some of a model's files dragged
// onto a library (a new model) or onto another model, by the same rules; see split_files.
//
// The model dropped on keeps its name and folder; the other's files move into it with their folder
// structure, as renames on the share (both are in the store), never copies. A file whose path is
// taken is compared by hash: an identical one is a duplicate and is deleted once everything else has
// moved, a different one is saved as "name (2).ext". If any rename fails, the ones already done are
// undone and the folders made for them removed, so nothing changes.
//
// The catalog follows in one transaction: the tags are combined, the source URL, designer and cover
// are taken where the kept model has none, notes are joined, and a source or designer that would be
// lost is written into the notes. The merged model's row is then deleted. A failed transaction
// undoes the renames too.

use crate::error::{msg, AppResult};
use crate::filing::next_free_file;
use crate::layout;
use crate::ops::{check_root, present_model, rename_error};
use crate::scan::{self, hash_file};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MergeOutcome {
    pub library_name: String,
    pub folder: String,
    /// Files moved into the kept model.
    pub moved: usize,
    /// Files that were already there with the same content, and were deleted.
    pub duplicates: usize,
    /// Files saved under a new name, because one with different content had their name.
    pub renamed: Vec<String>,
    pub warning: Option<String>,
}

/// What a run changed on disk, so a failure can put it back.
#[derive(Default)]
struct Journal {
    moves: Vec<(PathBuf, PathBuf)>,
    dirs: Vec<PathBuf>,
}

impl Journal {
    fn ensure_dir(&mut self, dir: &Path) -> std::io::Result<()> {
        let mut missing = Vec::new();
        let mut cur = Some(dir);
        while let Some(d) = cur {
            if d.exists() {
                break;
            }
            missing.push(d.to_path_buf());
            cur = d.parent();
        }
        for d in missing.into_iter().rev() {
            fs::create_dir(&d)?;
            self.dirs.push(d);
        }
        Ok(())
    }

    fn undo(&self) {
        for (from, to) in self.moves.iter().rev() {
            let _ = fs::rename(to, from);
        }
        for d in self.dirs.iter().rev() {
            let _ = fs::remove_dir(d);
        }
    }
}

fn rel_of(path: &Path, base: &Path) -> String {
    path.strip_prefix(base).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default()
}

struct Meta {
    notes: String,
    source_url: String,
    designer: String,
    cover: Option<String>,
}

fn meta(conn: &Connection, id: i64) -> AppResult<Meta> {
    Ok(conn.query_row("SELECT notes, source_url, designer, cover FROM models WHERE id = ?1", [id], |r| {
        Ok(Meta { notes: r.get(0)?, source_url: r.get(1)?, designer: r.get(2)?, cover: r.get(3)? })
    })?)
}

/// The kept model's details after the merge. Nothing typed is dropped: a source or designer that
/// differs from the kept one goes into the notes, under the merged model's name.
fn combined(into: &Meta, from: &Meta, from_name: &str) -> (String, String, String) {
    let take = |kept: &str, other: &str| if kept.trim().is_empty() { other.trim().to_string() } else { kept.to_string() };
    let source_url = take(&into.source_url, &from.source_url);
    let designer = take(&into.designer, &from.designer);
    let mut lost = Vec::new();
    for (label, kept, other) in [("Source", &source_url, &from.source_url), ("Designer", &designer, &from.designer)] {
        if !other.trim().is_empty() && !other.trim().eq_ignore_ascii_case(kept.trim()) {
            lost.push(format!("{label}: {}", other.trim()));
        }
    }
    let mut from_notes = from.notes.trim().to_string();
    if !lost.is_empty() {
        let extra = lost.join("\n");
        from_notes = if from_notes.is_empty() { extra } else { format!("{extra}\n{from_notes}") };
    }
    let notes = match (into.notes.trim().is_empty(), from_notes.is_empty()) {
        (_, true) => into.notes.clone(),
        (true, false) => format!("From {from_name}:\n{from_notes}"),
        (false, false) => format!("{}\n\nFrom {from_name}:\n{from_notes}", into.notes.trim_end()),
    };
    (notes, source_url, designer)
}

/// Merges model `from` into model `into`; `into` keeps its name, `from` is gone afterwards.
pub fn merge_models(conn: &mut Connection, root: &Path, from: i64, into: i64) -> AppResult<MergeOutcome> {
    check_root(root)?;
    if from == into {
        return Err(msg("A model can't be merged into itself"));
    }
    let a = present_model(conn, from)?;
    let b = present_model(conn, into)?;
    let a_dir = root.join(&a.library).join(&a.folder);
    let b_dir = root.join(&b.library).join(&b.folder);
    for (dir, name) in [(&a_dir, &a.folder), (&b_dir, &b.folder)] {
        if !dir.is_dir() {
            return Err(msg(format!("The folder of {name} is missing; rescan the store")));
        }
    }

    let sources: Vec<PathBuf> = WalkDir::new(&a_dir)
        .min_depth(1)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file() && !layout::is_ignored_file(&e.file_name().to_string_lossy()))
        .map(|e| e.into_path())
        .collect();

    // Old rel in `from` → rel in `into`, for the cover and the per-file units.
    let mut new_rel: HashMap<String, String> = HashMap::new();
    let mut duplicates: Vec<PathBuf> = Vec::new();
    let mut renamed = Vec::new();
    let mut journal = Journal::default();
    let moved = (|| -> AppResult<()> {
        for src in &sources {
            let rel = rel_of(src, &a_dir);
            let mut target = b_dir.join(&rel);
            if target.exists() {
                let same = hash_file(&target)
                    .and_then(|t| hash_file(src).map(|s| s == t))
                    .map_err(|e| msg(format!("Couldn't compare {rel}: {e}")))?;
                if same {
                    duplicates.push(src.clone());
                    new_rel.insert(rel.clone(), rel);
                    continue;
                }
                target = next_free_file(&target);
                renamed.push(rel_of(&target, &b_dir));
            }
            if let Some(parent) = target.parent() {
                journal.ensure_dir(parent)?;
            }
            fs::rename(src, &target).map_err(|e| rename_error(e, "merge the models"))?;
            journal.moves.push((src.clone(), target.clone()));
            new_rel.insert(rel, rel_of(&target, &b_dir));
        }
        Ok(())
    })();
    if let Err(e) = moved {
        journal.undo();
        return Err(e);
    }

    let catalog = (|| -> AppResult<()> {
        let tx = conn.transaction()?;
        let (into_meta, from_meta) = (meta(&tx, into)?, meta(&tx, from)?);
        let (notes, source_url, designer) = combined(&into_meta, &from_meta, &a.folder);
        let cover = into_meta.cover.or_else(|| from_meta.cover.and_then(|c| new_rel.get(&c).cloned()));
        tx.execute(
            "UPDATE models SET notes = ?2, source_url = ?3, designer = ?4, cover = ?5 WHERE id = ?1",
            params![into, notes, source_url, designer, cover],
        )?;
        tx.execute("INSERT OR IGNORE INTO tags (model_id, tag) SELECT ?2, tag FROM tags WHERE model_id = ?1", params![from, into])?;
        let units: Vec<(String, String)> = {
            let mut stmt = tx.prepare("SELECT rel_path, unit FROM file_units WHERE model_id = ?1")?;
            let rows = stmt.query_map([from], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        for (rel, unit) in units {
            if let Some(to) = new_rel.get(&rel) {
                tx.execute("INSERT OR IGNORE INTO file_units (model_id, rel_path, unit) VALUES (?1, ?2, ?3)", params![into, to, unit])?;
            }
        }
        tx.execute("DELETE FROM models WHERE id = ?1", [from])?;
        tx.commit()?;
        Ok(())
    })();
    if let Err(e) = catalog {
        journal.undo();
        return Err(e);
    }

    // Everything is in the kept model now: the identical copies left behind, and the emptied
    // folder, can go.
    let mut warning = None;
    for d in &duplicates {
        if let Err(e) = fs::remove_file(d) {
            warning = Some(format!("Merged, but {} couldn't be removed: {e}", d.display()));
        }
    }
    if layout::is_empty_tree(&a_dir) {
        if let Err(e) = layout::remove_empty_tree(&a_dir) {
            warning.get_or_insert(format!("Merged, but the empty folder {} couldn't be removed: {e}", a_dir.display()));
        }
    } else {
        warning.get_or_insert(format!("Merged, but something was left in {}", a_dir.display()));
    }

    scan::index_model(conn, root, &b.library, &b.folder)?;
    Ok(MergeOutcome {
        library_name: b.library,
        folder: b.folder,
        moved: journal.moves.len(),
        duplicates: duplicates.len(),
        renamed,
        warning,
    })
}

// ---------------------------------------------------------------------------------------------
// Splitting: some of a model's files dragged onto a library or another model

/// Where picked files go.
#[derive(Debug, Clone, Copy)]
pub enum FilesTo {
    /// A new model in this library.
    Library(i64),
    /// This existing model.
    Model(i64),
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SplitOutcome {
    pub model_id: i64,
    pub library_name: String,
    pub folder: String,
    pub moved: usize,
    pub duplicates: usize,
    pub renamed: Vec<String>,
    pub warning: Option<String>,
}

/// The new model's name, and the part of each path dropped from it: picked files that all sit in
/// one top folder become a model named after it, with that folder's contents; otherwise it's named
/// after the first 3D file (or the first file) and the paths are kept.
fn new_model_name(rels: &[String]) -> (String, String) {
    let top = |r: &String| r.split_once('/').map(|(t, _)| t.to_string());
    if let Some(first) = top(&rels[0]) {
        if rels.iter().all(|r| top(r).as_deref() == Some(first.as_str())) {
            return (first.clone(), format!("{first}/"));
        }
    }
    let pick = rels.iter().find(|r| layout::kind_of(r).is_3d()).unwrap_or(&rels[0]);
    let file = pick.rsplit('/').next().unwrap_or(pick);
    let stem = file.rsplit_once('.').map(|(s, _)| s).filter(|s| !s.is_empty()).unwrap_or(file);
    (stem.to_string(), String::new())
}

/// Moves some of a model's files into a new model in a library, or into another model, keeping
/// their folders (docs/spec.md, "Splitting a model"). The same rules as a merge: renames, never
/// copies; an identical file already there is a duplicate, deleted once the rest has moved; a
/// different one is saved as "name (2)"; a failure puts every file back. Moving every file is a
/// move or a merge, which the tile does, so it's refused here.
pub fn split_files(conn: &mut Connection, root: &Path, from: i64, rels: &[String], to: FilesTo) -> AppResult<SplitOutcome> {
    check_root(root)?;
    if rels.is_empty() {
        return Err(msg("No files were picked"));
    }
    let a = present_model(conn, from)?;
    let a_dir = root.join(&a.library).join(&a.folder);
    let all: Vec<String> = {
        let mut stmt = conn.prepare("SELECT rel_path FROM files WHERE model_id = ?1")?;
        let rows = stmt.query_map([from], |r| r.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for r in rels {
        if !all.contains(r) {
            return Err(msg(format!("{r} isn't part of {}; rescan the store", a.folder)));
        }
    }
    let mut rels: Vec<String> = rels.to_vec();
    rels.sort();
    rels.dedup();
    if rels.len() == all.len() {
        return Err(msg("To move every file, drag the model's tile instead"));
    }

    // Where they go: an existing model's folder, or a new one, created by the first move.
    let (library, folder, strip, existing) = match to {
        FilesTo::Model(id) => {
            if id == from {
                return Err(msg("Those files are already in this model"));
            }
            let b = present_model(conn, id)?;
            (b.library, b.folder, String::new(), Some(id))
        }
        FilesTo::Library(library_id) => {
            let (library, _) = crate::ops::present_library(conn, library_id)?;
            let lib_dir = root.join(&library);
            if !lib_dir.is_dir() {
                return Err(msg(format!("The {library} folder is missing; rescan the store")));
            }
            let (name, strip) = new_model_name(&rels);
            let mut folder = crate::filing::sanitize_name(&name);
            if crate::ops::taken(conn, &lib_dir, library_id, &folder, None)? {
                folder = crate::filing::next_free_folder(&lib_dir, &folder);
            }
            (library, folder, strip, None)
        }
    };
    let b_dir = root.join(&library).join(&folder);
    if existing.is_some() && !b_dir.is_dir() {
        return Err(msg(format!("The folder of {folder} is missing; rescan the store")));
    }

    let mut new_rel: HashMap<String, String> = HashMap::new();
    let mut duplicates: Vec<PathBuf> = Vec::new();
    let mut renamed = Vec::new();
    let mut journal = Journal::default();
    let moved = (|| -> AppResult<()> {
        for rel in &rels {
            let src = a_dir.join(crate::preview::safe_rel(rel)?);
            let dest_rel = rel.strip_prefix(&strip).unwrap_or(rel);
            let mut target = b_dir.join(crate::preview::safe_rel(dest_rel)?);
            if target.exists() {
                let same = hash_file(&target)
                    .and_then(|t| hash_file(&src).map(|s| s == t))
                    .map_err(|e| msg(format!("Couldn't compare {rel}: {e}")))?;
                if same {
                    duplicates.push(src);
                    new_rel.insert(rel.clone(), dest_rel.to_string());
                    continue;
                }
                target = next_free_file(&target);
                renamed.push(rel_of(&target, &b_dir));
            }
            if let Some(parent) = target.parent() {
                journal.ensure_dir(parent)?;
            }
            fs::rename(&src, &target).map_err(|e| rename_error(e, "move the files"))?;
            journal.moves.push((src, target.clone()));
            new_rel.insert(rel.clone(), rel_of(&target, &b_dir));
        }
        Ok(())
    })();
    if let Err(e) = moved {
        journal.undo();
        return Err(e);
    }

    // The catalog: the target is indexed (a new model gets its row here), the cover and per-file
    // units follow their files, and the model they left is indexed again.
    let catalog = (|| -> AppResult<i64> {
        let to_id = scan::index_model(conn, root, &library, &folder)?;
        let tx = conn.transaction()?;
        let from_cover: Option<String> = tx.query_row("SELECT cover FROM models WHERE id = ?1", [from], |r| r.get(0))?;
        if let Some(c) = from_cover.filter(|c| new_rel.contains_key(c)) {
            tx.execute("UPDATE models SET cover = NULL WHERE id = ?1", [from])?;
            tx.execute("UPDATE models SET cover = ?2 WHERE id = ?1 AND cover IS NULL", params![to_id, new_rel[&c]])?;
        }
        for (old, new) in &new_rel {
            tx.execute(
                "INSERT OR IGNORE INTO file_units (model_id, rel_path, unit)
                 SELECT ?2, ?3, unit FROM file_units WHERE model_id = ?1 AND rel_path = ?4",
                params![from, to_id, new, old],
            )?;
            tx.execute("DELETE FROM file_units WHERE model_id = ?1 AND rel_path = ?2", params![from, old])?;
        }
        tx.commit()?;
        Ok(to_id)
    })();
    let to_id = match catalog {
        Ok(id) => id,
        Err(e) => {
            journal.undo();
            if existing.is_none() {
                let _ = conn.execute(
                    "DELETE FROM models WHERE folder = ?1 AND library_id = (SELECT id FROM libraries WHERE name = ?2)",
                    params![folder, library],
                );
            } else {
                let _ = scan::index_model(conn, root, &library, &folder);
            }
            return Err(e);
        }
    };

    let mut warning = None;
    for d in &duplicates {
        if let Err(e) = fs::remove_file(d) {
            warning = Some(format!("Moved, but {} couldn't be removed: {e}", d.display()));
        }
    }
    // Subfolders the files left empty go; the model's own folder stays, it still has files.
    let mut dirs: Vec<PathBuf> = rels
        .iter()
        .filter_map(|r| a_dir.join(r).parent().map(Path::to_path_buf))
        .filter(|d| d != &a_dir && d.starts_with(&a_dir))
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    dirs.dedup();
    for d in dirs {
        let mut cur = d.as_path();
        while cur != a_dir && cur.starts_with(&a_dir) {
            if cur.is_dir() && layout::is_empty_tree(cur) {
                let _ = layout::remove_empty_tree(cur);
            }
            match cur.parent() {
                Some(p) => cur = p,
                None => break,
            }
        }
    }
    scan::index_model(conn, root, &a.library, &a.folder)?;

    Ok(SplitOutcome {
        model_id: to_id,
        library_name: library,
        folder,
        moved: journal.moves.len(),
        duplicates: duplicates.len(),
        renamed,
        warning,
    })
}

/// Whether a model row still exists (after a merge, the merged one doesn't).
#[cfg(test)]
fn exists(conn: &Connection, id: i64) -> bool {
    use rusqlite::OptionalExtension;
    conn.query_row("SELECT 1 FROM models WHERE id = ?1", [id], |_| Ok(())).optional().unwrap().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, ModelQuery};

    struct World {
        _dir: tempfile::TempDir,
        root: PathBuf,
        conn: Connection,
    }

    fn world() -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        for (rel, body) in [
            ("Toys/chameleon/chameleon.3mf", "3mf c"),
            ("Toys/chameleon/parts/leg.stl", "solid leg"),
            ("Toys/cherry/cherry.3mf", "3mf ch"),
            ("Toys/cherry/parts/leg.stl", "solid leg"),
            ("Toys/cherry/parts/branch.stl", "solid branch"),
            ("Toys/cherry/chameleon.3mf", "a different 3mf"),
            ("Toys/cherry/photo.jpg", "jpg"),
            ("Toys/cherry/Thumbs.db", "x"),
            ("Tools/hook/hook.stl", "solid hook"),
        ] {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
        let mut conn = catalog::open_in_memory().unwrap();
        scan::scan(&mut conn, &root, |_| {}).unwrap();
        World { _dir: dir, root, conn }
    }

    impl World {
        fn model(&self, folder: &str) -> i64 {
            catalog::list_models(&self.conn, &ModelQuery { include_hidden: true, ..Default::default() })
                .unwrap()
                .into_iter()
                .find(|m| m.folder == folder)
                .unwrap()
                .id
        }
    }

    fn listing(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = WalkDir::new(dir)
            .min_depth(1)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .map(|e| rel_of(e.path(), dir))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn the_dropped_on_model_keeps_its_name_and_gets_the_files_with_their_folders() {
        let mut w = world();
        let (cherry, chameleon) = (w.model("cherry"), w.model("chameleon"));
        let out = merge_models(&mut w.conn, &w.root.clone(), cherry, chameleon).unwrap();

        assert_eq!(out.folder, "chameleon");
        assert_eq!(out.duplicates, 1, "parts/leg.stl is the same file");
        assert_eq!(out.renamed, vec!["chameleon (2).3mf"]);
        assert_eq!(out.warning, None);
        assert_eq!(
            listing(&w.root.join("Toys/chameleon")),
            vec!["chameleon (2).3mf", "chameleon.3mf", "cherry.3mf", "parts/branch.stl", "parts/leg.stl", "photo.jpg"]
        );
        assert_eq!(fs::read_to_string(w.root.join("Toys/chameleon/chameleon.3mf")).unwrap(), "3mf c");
        assert!(!w.root.join("Toys/cherry").exists(), "the emptied folder goes, clutter and all");
        assert!(!exists(&w.conn, cherry));
        let files: i64 = w.conn.query_row("SELECT COUNT(*) FROM files WHERE model_id = ?1", [chameleon], |r| r.get(0)).unwrap();
        assert_eq!(files, 6, "the kept model is indexed again");
    }

    #[test]
    fn details_are_combined_and_nothing_typed_is_lost() {
        let mut w = world();
        let (cherry, chameleon) = (w.model("cherry"), w.model("chameleon"));
        catalog::set_tags(&mut w.conn, cherry, &["flower".into(), "spring".into()]).unwrap();
        catalog::set_tags(&mut w.conn, chameleon, &["animal".into(), "spring".into()]).unwrap();
        w.conn
            .execute(
                "UPDATE models SET source_url = 'https://a/cherry', designer = 'Ann', notes = 'PLA, 0.2', cover = 'photo.jpg' WHERE id = ?1",
                [cherry],
            )
            .unwrap();
        w.conn.execute("UPDATE models SET designer = 'Bob', notes = 'Print slowly' WHERE id = ?1", [chameleon]).unwrap();
        w.conn.execute("INSERT INTO file_units VALUES (?1, 'parts/branch.stl', 'in')", [cherry]).unwrap();

        merge_models(&mut w.conn, &w.root.clone(), cherry, chameleon).unwrap();

        let (notes, source, designer, cover): (String, String, String, Option<String>) = w
            .conn
            .query_row("SELECT notes, source_url, designer, cover FROM models WHERE id = ?1", [chameleon], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap();
        assert_eq!(source, "https://a/cherry", "taken where the kept model had none");
        assert_eq!(designer, "Bob");
        assert_eq!(notes, "Print slowly\n\nFrom cherry:\nDesigner: Ann\nPLA, 0.2");
        assert_eq!(cover.as_deref(), Some("photo.jpg"));
        let tags: Vec<String> = catalog::get_model(&w.conn, chameleon, true, "").unwrap().unwrap().tags;
        assert_eq!(tags, vec!["animal", "flower", "spring"]);
        let unit: String = w
            .conn
            .query_row("SELECT unit FROM file_units WHERE model_id = ?1 AND rel_path = 'parts/branch.stl'", [chameleon], |r| r.get(0))
            .unwrap();
        assert_eq!(unit, "in");
    }

    #[test]
    fn a_failed_move_puts_everything_back() {
        let mut w = world();
        let (cherry, chameleon) = (w.model("cherry"), w.model("chameleon"));
        let before = (listing(&w.root.join("Toys/cherry")), listing(&w.root.join("Toys/chameleon")));
        // A folder where a file has to go makes that rename fail, after others have moved.
        fs::create_dir_all(w.root.join("Toys/chameleon/photo.jpg")).unwrap();

        assert!(merge_models(&mut w.conn, &w.root.clone(), cherry, chameleon).is_err());
        fs::remove_dir(w.root.join("Toys/chameleon/photo.jpg")).unwrap();
        assert_eq!((listing(&w.root.join("Toys/cherry")), listing(&w.root.join("Toys/chameleon"))), before);
        assert!(!w.root.join("Toys/chameleon/cherry.3mf").exists());
        assert!(exists(&w.conn, cherry));
    }

    #[test]
    fn models_merge_across_libraries_but_not_into_themselves() {
        let mut w = world();
        let (hook, chameleon) = (w.model("hook"), w.model("chameleon"));
        assert!(merge_models(&mut w.conn, &w.root.clone(), hook, hook).is_err());
        let out = merge_models(&mut w.conn, &w.root.clone(), hook, chameleon).unwrap();
        assert_eq!(out.library_name, "Toys");
        assert!(w.root.join("Toys/chameleon/hook.stl").exists());
        assert!(!w.root.join("Tools/hook").exists());
        assert!(w.root.join("Tools").is_dir(), "the library stays");
    }

    fn library(w: &World, name: &str) -> i64 {
        w.conn.query_row("SELECT id FROM libraries WHERE name = ?1", [name], |r| r.get(0)).unwrap()
    }

    fn rels(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn files_from_one_folder_become_a_new_model_named_after_it() {
        let mut w = world();
        let cherry = w.model("cherry");
        let tools = library(&w, "Tools");
        let out = split_files(&mut w.conn, &w.root.clone(), cherry, &rels(&["parts/leg.stl", "parts/branch.stl"]), FilesTo::Library(tools)).unwrap();

        assert_eq!((out.library_name.as_str(), out.folder.as_str(), out.moved), ("Tools", "parts", 2));
        assert_eq!(listing(&w.root.join("Tools/parts")), vec!["branch.stl", "leg.stl"]);
        assert_eq!(listing(&w.root.join("Toys/cherry")), vec!["Thumbs.db", "chameleon.3mf", "cherry.3mf", "photo.jpg"]);
        assert!(!w.root.join("Toys/cherry/parts").exists(), "the emptied subfolder goes");
        assert_eq!(w.model("parts"), out.model_id);
        let count = |id: i64| -> i64 { w.conn.query_row("SELECT COUNT(*) FROM files WHERE model_id = ?1", [id], |r| r.get(0)).unwrap() };
        assert_eq!((count(out.model_id), count(cherry)), (2, 3), "both are indexed again");
    }

    #[test]
    fn loose_files_are_named_after_the_first_3d_file_and_take_the_cover_along() {
        let mut w = world();
        let cherry = w.model("cherry");
        let toys = library(&w, "Toys");
        w.conn.execute("UPDATE models SET cover = 'photo.jpg', designer = 'Ann' WHERE id = ?1", [cherry]).unwrap();
        let out = split_files(&mut w.conn, &w.root.clone(), cherry, &rels(&["photo.jpg", "cherry.3mf"]), FilesTo::Library(toys)).unwrap();

        assert_eq!(out.folder, "cherry (2)", "cherry is taken");
        assert_eq!(listing(&w.root.join("Toys/cherry (2)")), vec!["cherry.3mf", "photo.jpg"]);
        let cover = |id: i64| -> Option<String> { w.conn.query_row("SELECT cover FROM models WHERE id = ?1", [id], |r| r.get(0)).unwrap() };
        assert_eq!(cover(out.model_id).as_deref(), Some("photo.jpg"));
        assert_eq!(cover(cherry), None);
        let designer: String = w.conn.query_row("SELECT designer FROM models WHERE id = ?1", [out.model_id], |r| r.get(0)).unwrap();
        assert_eq!(designer, "", "nothing typed is copied: a split-off part is often another model");
    }

    #[test]
    fn files_dropped_on_a_model_follow_the_merge_rules() {
        let mut w = world();
        let (cherry, chameleon) = (w.model("cherry"), w.model("chameleon"));
        w.conn.execute("INSERT INTO file_units VALUES (?1, 'chameleon.3mf', 'in')", [cherry]).unwrap();
        let out = split_files(&mut w.conn, &w.root.clone(), cherry, &rels(&["parts/leg.stl", "chameleon.3mf"]), FilesTo::Model(chameleon)).unwrap();

        assert_eq!((out.model_id, out.moved, out.duplicates), (chameleon, 1, 1));
        assert_eq!(out.renamed, vec!["chameleon (2).3mf"]);
        assert_eq!(listing(&w.root.join("Toys/chameleon")), vec!["chameleon (2).3mf", "chameleon.3mf", "parts/leg.stl"]);
        assert_eq!(listing(&w.root.join("Toys/cherry")), vec!["Thumbs.db", "cherry.3mf", "parts/branch.stl", "photo.jpg"]);
        let unit: String = w
            .conn
            .query_row("SELECT unit FROM file_units WHERE model_id = ?1 AND rel_path = 'chameleon (2).3mf'", [chameleon], |r| r.get(0))
            .unwrap();
        assert_eq!(unit, "in");
    }

    #[test]
    fn a_split_is_refused_when_it_would_be_a_move_or_a_merge_or_makes_no_sense() {
        let mut w = world();
        let (hook, cherry) = (w.model("hook"), w.model("cherry"));
        let toys = library(&w, "Toys");
        let root = w.root.clone();
        assert!(split_files(&mut w.conn, &root, hook, &rels(&["hook.stl"]), FilesTo::Library(toys)).is_err(), "every file");
        assert!(split_files(&mut w.conn, &root, cherry, &[], FilesTo::Library(toys)).is_err());
        assert!(split_files(&mut w.conn, &root, cherry, &rels(&["nope.stl"]), FilesTo::Library(toys)).is_err());
        assert!(split_files(&mut w.conn, &root, cherry, &rels(&["../hook/hook.stl"]), FilesTo::Library(toys)).is_err());
        assert!(split_files(&mut w.conn, &root, cherry, &rels(&["cherry.3mf"]), FilesTo::Model(cherry)).is_err());
        assert!(w.root.join("Tools/hook/hook.stl").exists());
    }

    #[test]
    fn a_failed_split_puts_the_files_back() {
        let mut w = world();
        let (cherry, chameleon) = (w.model("cherry"), w.model("chameleon"));
        let before = (listing(&w.root.join("Toys/cherry")), listing(&w.root.join("Toys/chameleon")));
        fs::create_dir_all(w.root.join("Toys/chameleon/photo.jpg")).unwrap();
        assert!(split_files(&mut w.conn, &w.root.clone(), cherry, &rels(&["cherry.3mf", "photo.jpg"]), FilesTo::Model(chameleon)).is_err());
        fs::remove_dir(w.root.join("Toys/chameleon/photo.jpg")).unwrap();
        assert_eq!((listing(&w.root.join("Toys/cherry")), listing(&w.root.join("Toys/chameleon"))), before);
    }
}
