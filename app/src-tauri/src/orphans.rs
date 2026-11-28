// Renames and moves done outside the app (docs/spec.md, "Renames and moves done in Explorer").
//
// After a complete scan, a model whose folder is gone is *missing* (present = 0, not trashed) and
// a folder that got a new row is *new*. A model is recognised by the set of hashes of its 3D files:
//   1. a new folder with exactly a missing model's set *is* that model: the missing row takes over
//      the new folder (same id, so tags, notes, source, cover and units stay), and the new row goes;
//   2. a missing model whose files are at least half present in some other model is an orphan with
//      that model suggested; one click reattaches it;
//   3. any other missing model is an orphan: reattach it to a model you pick, or drop it.
// Only unambiguous exact matches are taken automatically; anything else waits for a person.

use crate::error::{msg, AppResult};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};

const THREE_D: &str = "('mesh','gcode','cad','source')";

fn hash_set(conn: &Connection, model_id: i64) -> AppResult<BTreeSet<String>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT DISTINCT hash FROM files WHERE model_id = ?1 AND hash IS NOT NULL AND kind IN {THREE_D}"
    ))?;
    let rows = stmt.query_map([model_id], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn missing_ids(conn: &Connection) -> AppResult<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT id FROM models WHERE present = 0 AND trash_path IS NULL")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Gives the missing model `keep` the location and files of the present model `take`, merging
/// `take`'s metadata where `keep` has none, then removes `take`'s row.
pub fn merge_into(conn: &mut Connection, keep: i64, take: i64) -> AppResult<()> {
    let tx = conn.transaction()?;
    let (library_id, folder, issue, notes, source, designer, cover): (i64, String, Option<String>, String, String, String, Option<String>) = tx
        .query_row(
            "SELECT library_id, folder, issue, notes, source_url, designer, cover FROM models WHERE id = ?1 AND present = 1",
            [take],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()?
        .ok_or_else(|| msg("That model is no longer in the store"))?;
    // Files and per-file units follow the folder; tags are the union.
    tx.execute("DELETE FROM files WHERE model_id = ?1", [keep])?;
    tx.execute("UPDATE files SET model_id = ?1 WHERE model_id = ?2", params![keep, take])?;
    tx.execute("INSERT OR IGNORE INTO tags (model_id, tag) SELECT ?1, tag FROM tags WHERE model_id = ?2", params![keep, take])?;
    tx.execute(
        "INSERT OR IGNORE INTO file_units (model_id, rel_path, unit) SELECT ?1, rel_path, unit FROM file_units WHERE model_id = ?2",
        params![keep, take],
    )?;
    tx.execute("DELETE FROM models WHERE id = ?1", [take])?;
    tx.execute(
        "UPDATE models SET library_id = ?2, folder = ?3, issue = ?4, present = 1, missing_since = NULL,
           notes = CASE WHEN notes = '' THEN ?5 ELSE notes END,
           source_url = CASE WHEN source_url = '' THEN ?6 ELSE source_url END,
           designer = CASE WHEN designer = '' THEN ?7 ELSE designer END,
           cover = CASE WHEN cover IS NOT NULL AND EXISTS (SELECT 1 FROM files f WHERE f.model_id = ?1 AND f.rel_path = models.cover)
                        THEN cover ELSE ?8 END
         WHERE id = ?1",
        params![keep, library_id, folder, issue, notes, source, designer, cover],
    )?;
    tx.commit()?;
    Ok(())
}

/// Step 1: reattaches missing models to new folders with exactly their 3D files. Returns how many.
pub fn rematch(conn: &mut Connection, new_ids: &[i64]) -> AppResult<usize> {
    if new_ids.is_empty() {
        return Ok(0);
    }
    let mut missing_by_set: HashMap<BTreeSet<String>, Vec<i64>> = HashMap::new();
    for id in missing_ids(conn)? {
        let set = hash_set(conn, id)?;
        if !set.is_empty() {
            missing_by_set.entry(set).or_default().push(id);
        }
    }
    if missing_by_set.is_empty() {
        return Ok(0);
    }
    let mut done = 0;
    for &new_id in new_ids {
        let set = hash_set(conn, new_id)?;
        if set.is_empty() {
            continue;
        }
        // Exactly one candidate: two missing models with the same files is ambiguous; leave it to a person.
        let Some(candidates) = missing_by_set.get(&set) else { continue };
        if candidates.len() != 1 {
            continue;
        }
        let keep = candidates[0];
        merge_into(conn, keep, new_id)?;
        missing_by_set.remove(&set);
        done += 1;
    }
    Ok(done)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub model_id: i64,
    pub library_name: String,
    pub folder: String,
    /// How many of the orphan's 3D files that model has.
    pub matched: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Orphan {
    pub model_id: i64,
    pub library_name: String,
    pub folder: String,
    pub missing_since: Option<i64>,
    pub three_d_count: i64,
    pub tags: Vec<String>,
    pub has_notes: bool,
    pub suggestion: Option<Suggestion>,
}

pub fn list_orphans(conn: &Connection, include_hidden: bool) -> AppResult<Vec<Orphan>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT m.id, l.name, m.folder, m.missing_since,
                (SELECT COUNT(DISTINCT f.hash) FROM files f WHERE f.model_id = m.id AND f.hash IS NOT NULL AND f.kind IN {THREE_D}),
                (SELECT GROUP_CONCAT(t.tag, char(31)) FROM tags t WHERE t.model_id = m.id),
                m.notes != ''
         FROM models m JOIN libraries l ON l.id = m.library_id
         WHERE m.present = 0 AND m.trash_path IS NULL AND (?1 OR l.hidden = 0)
         ORDER BY m.missing_since DESC, m.folder COLLATE NOCASE"
    ))?;
    let rows: Vec<(i64, String, String, Option<i64>, i64, Option<String>, bool)> = stmt
        .query_map([include_hidden], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
        .collect::<Result<_, _>>()?;

    let mut best = conn.prepare(&format!(
        "SELECT p.model_id, l.name, pm.folder, COUNT(DISTINCT p.hash) AS n
         FROM files o
         JOIN files p ON p.hash = o.hash AND p.model_id != o.model_id
         JOIN models pm ON pm.id = p.model_id AND pm.present = 1
         JOIN libraries l ON l.id = pm.library_id
         WHERE o.model_id = ?1 AND o.hash IS NOT NULL AND o.kind IN {THREE_D} AND (?2 OR l.hidden = 0)
         GROUP BY p.model_id ORDER BY n DESC LIMIT 1"
    ))?;
    let mut out = Vec::new();
    for (id, library_name, folder, missing_since, three_d_count, tags, has_notes) in rows {
        let suggestion = best
            .query_row(params![id, include_hidden], |r| {
                Ok(Suggestion { model_id: r.get(0)?, library_name: r.get(1)?, folder: r.get(2)?, matched: r.get(3)? })
            })
            .optional()?
            .filter(|s| three_d_count > 0 && s.matched * 2 >= three_d_count);
        let mut tags: Vec<String> = tags.map(|t| t.split('\u{1f}').map(str::to_string).collect()).unwrap_or_default();
        tags.sort();
        out.push(Orphan { model_id: id, library_name, folder, missing_since, three_d_count, tags, has_notes, suggestion });
    }
    Ok(out)
}

/// Reattaches an orphan to a present model the person chose (or the suggestion): the orphan keeps
/// its identity and metadata and takes over that model's folder.
pub fn reattach(conn: &mut Connection, orphan: i64, target: i64) -> AppResult<()> {
    let is_orphan: bool = conn
        .query_row("SELECT 1 FROM models WHERE id = ?1 AND present = 0 AND trash_path IS NULL", [orphan], |_| Ok(()))
        .optional()?
        .is_some();
    if !is_orphan {
        return Err(msg("That isn't an orphaned model any more"));
    }
    merge_into(conn, orphan, target)
}

/// Forgets an orphan and its metadata.
pub fn drop_orphan(conn: &Connection, orphan: i64) -> AppResult<()> {
    let n = conn.execute("DELETE FROM models WHERE id = ?1 AND present = 0 AND trash_path IS NULL", [orphan])?;
    if n == 0 {
        return Err(msg("That isn't an orphaned model any more"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, ModelQuery};
    use crate::scan;
    use std::fs;
    use std::path::Path;

    fn write(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    fn setup() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "Minis/Goblin/body.stl", "solid body");
        write(r, "Minis/Goblin/base.stl", "solid base");
        write(r, "Minis/Goblin/photo.png", "png");
        write(r, "Tools/Crates/large.stl", "solid large");
        write(r, "Tools/Crates/small.stl", "solid small");
        write(r, "Tools/Clip/clip.stl", "solid clip");
        let mut conn = catalog::open_in_memory().unwrap();
        scan::scan(&mut conn, r, |_| {}).unwrap();
        (dir, conn)
    }

    fn id_of(conn: &Connection, folder: &str) -> Option<i64> {
        catalog::list_models(conn, &ModelQuery { include_hidden: true, ..Default::default() })
            .unwrap()
            .into_iter()
            .find(|m| m.folder == folder)
            .map(|m| m.id)
    }

    #[test]
    fn a_folder_renamed_or_moved_in_explorer_keeps_its_identity() {
        let (dir, mut conn) = setup();
        let r = dir.path();
        let goblin = id_of(&conn, "Goblin").unwrap();
        catalog::set_tags(&mut conn, goblin, &["dnd".into()]).unwrap();
        catalog::update_model_meta(&conn, goblin, &catalog::MetaPatch { notes: Some("0.1 mm".into()), ..Default::default() }).unwrap();

        fs::rename(r.join("Minis/Goblin"), r.join("Tools/Goblin warrior")).unwrap();
        let report = scan::scan(&mut conn, r, |_| {}).unwrap();
        assert_eq!(report.reattached, 1);
        assert_eq!(id_of(&conn, "Goblin warrior"), Some(goblin), "same row");
        let detail = catalog::get_model(&conn, goblin, true, &r.to_string_lossy()).unwrap().unwrap();
        assert_eq!(detail.library_name, "Tools");
        assert_eq!(detail.tags, vec!["dnd"]);
        assert_eq!(detail.notes, "0.1 mm");
        assert_eq!(detail.files.len(), 3);
        assert!(list_orphans(&conn, true).unwrap().is_empty());
    }

    #[test]
    fn a_partial_match_is_suggested_and_reattached_by_hand() {
        let (dir, mut conn) = setup();
        let r = dir.path();
        let crates = id_of(&conn, "Crates").unwrap();
        catalog::set_tags(&mut conn, crates, &["terrain".into()]).unwrap();
        fs::rename(r.join("Tools/Crates"), r.join("Tools/Crates new")).unwrap();
        fs::remove_file(r.join("Tools/Crates new/small.stl")).unwrap();
        write(r, "Tools/Crates new/lid.stl", "solid lid");
        scan::scan(&mut conn, r, |_| {}).unwrap();

        let orphans = list_orphans(&conn, true).unwrap();
        assert_eq!(orphans.len(), 1);
        let o = &orphans[0];
        assert_eq!(o.folder, "Crates");
        assert_eq!(o.tags, vec!["terrain"]);
        let s = o.suggestion.as_ref().expect("half the files match");
        assert_eq!((s.folder.as_str(), s.matched), ("Crates new", 1));

        reattach(&mut conn, crates, s.model_id).unwrap();
        assert_eq!(id_of(&conn, "Crates new"), Some(crates));
        assert!(list_orphans(&conn, true).unwrap().is_empty());
        let tags: i64 = conn.query_row("SELECT COUNT(*) FROM tags WHERE model_id = ?1", [crates], |r| r.get(0)).unwrap();
        assert_eq!(tags, 1);
    }

    #[test]
    fn a_deleted_folder_is_an_orphan_without_a_suggestion_and_can_be_dropped() {
        let (dir, mut conn) = setup();
        let r = dir.path();
        let clip = id_of(&conn, "Clip").unwrap();
        fs::remove_dir_all(r.join("Tools/Clip")).unwrap();
        scan::scan(&mut conn, r, |_| {}).unwrap();
        let orphans = list_orphans(&conn, true).unwrap();
        assert_eq!(orphans.len(), 1);
        assert!(orphans[0].suggestion.is_none());
        drop_orphan(&conn, clip).unwrap();
        assert!(list_orphans(&conn, true).unwrap().is_empty());
    }

    #[test]
    fn identical_copies_are_left_for_a_person() {
        let (dir, mut conn) = setup();
        let r = dir.path();
        // Two models with the same files both vanish; one folder with those files appears.
        write(r, "Tools/Clip copy/clip.stl", "solid clip");
        scan::scan(&mut conn, r, |_| {}).unwrap();
        fs::rename(r.join("Tools/Clip"), r.join("Clip-tmp")).unwrap();
        fs::remove_dir_all(r.join("Tools/Clip copy")).unwrap();
        fs::rename(r.join("Clip-tmp"), r.join("Minis/Clip moved")).unwrap();
        let report = scan::scan(&mut conn, r, |_| {}).unwrap();
        assert_eq!(report.reattached, 0, "two candidates: ambiguous");
        assert_eq!(list_orphans(&conn, true).unwrap().len(), 2);
    }
}
