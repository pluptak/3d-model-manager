// Merging one model into another (docs/spec.md, "Merging models"): a model tile dropped on another.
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
}
