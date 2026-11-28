// The catalog (docs/spec.md, "The catalog"): a local SQLite database holding the index of the store
// (libraries, models, files, misfits, rebuilt by every scan) and the metadata that lives only here
// (tags, notes, source URL, designer).
//
// A model is a row id, never a path: its library and folder are only where it was last seen, and a
// model whose folder disappears is kept with present = 0 so its metadata survives until it is
// re-matched or dropped.
//
// The hidden library is filtered here, in SQL, by every query that takes `include_hidden`, so the
// frontend cannot leak it by forgetting a filter (docs/spec.md, "The hidden library").

use crate::error::AppResult;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, time::Duration};

const SCHEMA_V1: &str = r#"
CREATE TABLE libraries (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  hidden INTEGER NOT NULL DEFAULT 0,
  present INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE models (
  id INTEGER PRIMARY KEY,
  library_id INTEGER NOT NULL REFERENCES libraries(id),
  folder TEXT NOT NULL,
  present INTEGER NOT NULL DEFAULT 1,
  issue TEXT,
  notes TEXT NOT NULL DEFAULT '',
  source_url TEXT NOT NULL DEFAULT '',
  designer TEXT NOT NULL DEFAULT '',
  cover TEXT,
  added_at INTEGER NOT NULL,
  missing_since INTEGER
);
CREATE INDEX models_library ON models(library_id, folder);
CREATE UNIQUE INDEX models_present_path ON models(library_id, folder COLLATE NOCASE) WHERE present = 1;
CREATE TABLE files (
  id INTEGER PRIMARY KEY,
  model_id INTEGER NOT NULL REFERENCES models(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  kind TEXT NOT NULL,
  hash TEXT,
  UNIQUE (model_id, rel_path)
);
CREATE INDEX files_hash ON files(hash);
CREATE TABLE tags (
  model_id INTEGER NOT NULL REFERENCES models(id) ON DELETE CASCADE,
  tag TEXT NOT NULL,
  PRIMARY KEY (model_id, tag)
);
CREATE TABLE misfits (
  rel_path TEXT PRIMARY KEY,
  reason TEXT NOT NULL,
  size INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE scans (
  id INTEGER PRIMARY KEY,
  started_at INTEGER NOT NULL,
  finished_at INTEGER,
  store_root TEXT NOT NULL,
  ok INTEGER,
  summary TEXT
);
"#;

/// Inbox items the person chose to ignore, by path and content fingerprint (docs/spec.md, "Inboxes").
const SCHEMA_V2: &str = r#"
CREATE TABLE inbox_ignores (
  path_key TEXT PRIMARY KEY,
  path TEXT NOT NULL,
  fingerprint TEXT NOT NULL,
  ignored_at INTEGER NOT NULL
);
"#;

/// Per-file unit overrides for OBJ files, which carry no unit (docs/spec.md, "The 3D viewer").
/// Keyed by path, not file row: file rows are replaced on every scan.
const SCHEMA_V3: &str = r#"
CREATE TABLE file_units (
  model_id INTEGER NOT NULL REFERENCES models(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL,
  unit TEXT NOT NULL,
  PRIMARY KEY (model_id, rel_path)
);
"#;

/// The trash (docs/spec.md, "Deleting and the trash"): a trashed model keeps its row, with present = 0
/// and its folder's path under _Trash, so its metadata comes back on restore.
const SCHEMA_V4: &str = r#"
ALTER TABLE models ADD COLUMN trash_path TEXT;
ALTER TABLE models ADD COLUMN trashed_at INTEGER;
"#;

pub const UNITS: &[&str] = &["mm", "cm", "m", "in"];

const THREE_D_KINDS: &str = "('mesh','gcode','cad','source')";

/// Per model: each file as "rel|size|hash-or-mtime", joined by \x1e, for the thumbnail key.
const FILE_SIGNATURE: &str =
    "(SELECT GROUP_CONCAT(f.rel_path || '|' || f.size || '|' || COALESCE(f.hash, f.mtime), char(30)) FROM files f WHERE f.model_id = m.id)";

pub fn open(path: &Path) -> AppResult<Connection> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let conn = Connection::open(path)?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

#[cfg(test)]
pub fn open_in_memory() -> AppResult<Connection> {
    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> AppResult<()> {
    conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(())
}

pub fn migrate(conn: &Connection) -> AppResult<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 1 {
        conn.execute_batch(SCHEMA_V1)?;
        conn.pragma_update(None, "user_version", 1)?;
    }
    if version < 2 {
        conn.execute_batch(SCHEMA_V2)?;
        conn.pragma_update(None, "user_version", 2)?;
    }
    if version < 3 {
        conn.execute_batch(SCHEMA_V3)?;
        conn.pragma_update(None, "user_version", 3)?;
    }
    if version < 4 {
        conn.execute_batch(SCHEMA_V4)?;
        conn.pragma_update(None, "user_version", 4)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Ignored inbox items

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IgnoredItem {
    pub path: String,
    pub ignored_at: i64,
}

pub fn ignore_map(conn: &Connection) -> AppResult<std::collections::HashMap<String, String>> {
    let mut stmt = conn.prepare("SELECT path_key, fingerprint FROM inbox_ignores")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn add_ignore(conn: &Connection, path_key: &str, path: &str, fingerprint: &str) -> AppResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO inbox_ignores (path_key, path, fingerprint, ignored_at) VALUES (?1, ?2, ?3, ?4)",
        params![path_key, path, fingerprint, now_secs()],
    )?;
    Ok(())
}

pub fn list_ignored(conn: &Connection) -> AppResult<Vec<IgnoredItem>> {
    let mut stmt = conn.prepare("SELECT path, ignored_at FROM inbox_ignores ORDER BY ignored_at DESC")?;
    let rows = stmt.query_map([], |r| Ok(IgnoredItem { path: r.get(0)?, ignored_at: r.get(1)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn remove_ignore(conn: &Connection, path_key: &str) -> AppResult<()> {
    conn.execute("DELETE FROM inbox_ignores WHERE path_key = ?1", [path_key])?;
    Ok(())
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Libraries

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRow {
    pub id: i64,
    pub name: String,
    pub hidden: bool,
    pub model_count: i64,
}

pub fn list_libraries(conn: &Connection, include_hidden: bool) -> AppResult<Vec<LibraryRow>> {
    let mut stmt = conn.prepare(
        "SELECT l.id, l.name, l.hidden,
                (SELECT COUNT(*) FROM models m WHERE m.library_id = l.id AND m.present = 1)
         FROM libraries l
         WHERE l.present = 1 AND (?1 OR l.hidden = 0)
         ORDER BY l.hidden, l.name COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([include_hidden], |r| {
        Ok(LibraryRow { id: r.get(0)?, name: r.get(1)?, hidden: r.get(2)?, model_count: r.get(3)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// ---------------------------------------------------------------------------------------------
// Models

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelQuery {
    pub library_id: Option<i64>,
    pub search: Option<String>,
    pub tag: Option<String>,
    pub kind: Option<String>,
    pub include_hidden: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCard {
    pub id: i64,
    pub library_id: i64,
    pub library_name: String,
    pub folder: String,
    pub issue: Option<String>,
    pub file_count: i64,
    pub three_d_count: i64,
    pub kinds: Vec<String>,
    pub tags: Vec<String>,
    /// Changes whenever the files or the pinned cover change (preview::thumb_key).
    pub thumb_key: String,
}

fn like_pattern(term: &str) -> String {
    let escaped = term.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{escaped}%")
}

fn split_list(value: Option<String>, sep: char) -> Vec<String> {
    let mut items: Vec<String> = value
        .map(|v| v.split(sep).filter(|s| !s.is_empty()).map(str::to_string).collect())
        .unwrap_or_default();
    items.sort();
    items
}

pub fn list_models(conn: &Connection, q: &ModelQuery) -> AppResult<Vec<ModelCard>> {
    let mut sql = format!(
        "SELECT m.id, m.library_id, l.name, m.folder, m.issue,
                (SELECT COUNT(*) FROM files f WHERE f.model_id = m.id),
                (SELECT COUNT(*) FROM files f WHERE f.model_id = m.id AND f.kind IN {THREE_D_KINDS}),
                (SELECT GROUP_CONCAT(DISTINCT f.kind) FROM files f WHERE f.model_id = m.id),
                (SELECT GROUP_CONCAT(t.tag, char(31)) FROM tags t WHERE t.model_id = m.id),
                m.cover, {FILE_SIGNATURE}
         FROM models m JOIN libraries l ON l.id = m.library_id
         WHERE m.present = 1 AND l.present = 1 AND (? OR l.hidden = 0)"
    );
    let mut args: Vec<rusqlite::types::Value> = vec![q.include_hidden.into()];

    if let Some(lib) = q.library_id {
        sql.push_str(" AND m.library_id = ?");
        args.push(lib.into());
    }
    if let Some(tag) = q.tag.as_deref().filter(|t| !t.is_empty()) {
        sql.push_str(" AND EXISTS (SELECT 1 FROM tags t WHERE t.model_id = m.id AND t.tag = ?)");
        args.push(tag.to_string().into());
    }
    if let Some(kind) = q.kind.as_deref().filter(|k| !k.is_empty()) {
        sql.push_str(" AND EXISTS (SELECT 1 FROM files f WHERE f.model_id = m.id AND f.kind = ?)");
        args.push(kind.to_string().into());
    }
    // Every word must match somewhere: name, file names, tags, notes, source URL or designer.
    for word in q.search.as_deref().unwrap_or("").split_whitespace() {
        let pattern = like_pattern(word);
        sql.push_str(
            " AND (m.folder LIKE ?1 ESCAPE '\\' OR m.notes LIKE ?1 ESCAPE '\\'
                   OR m.source_url LIKE ?1 ESCAPE '\\' OR m.designer LIKE ?1 ESCAPE '\\'
                   OR EXISTS (SELECT 1 FROM tags t WHERE t.model_id = m.id AND t.tag LIKE ?1 ESCAPE '\\')
                   OR EXISTS (SELECT 1 FROM files f WHERE f.model_id = m.id AND f.rel_path LIKE ?1 ESCAPE '\\'))"
                .replace("?1", "?")
                .as_str(),
        );
        for _ in 0..6 {
            args.push(pattern.clone().into());
        }
    }
    sql.push_str(" ORDER BY m.folder COLLATE NOCASE, l.name COLLATE NOCASE");

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(args.iter()), |r| {
        Ok(ModelCard {
            id: r.get(0)?,
            library_id: r.get(1)?,
            library_name: r.get(2)?,
            folder: r.get(3)?,
            issue: r.get(4)?,
            file_count: r.get(5)?,
            three_d_count: r.get(6)?,
            kinds: split_list(r.get(7)?, ','),
            tags: split_list(r.get(8)?, '\u{1f}'),
            thumb_key: crate::preview::thumb_key_from_signature(
                r.get::<_, Option<String>>(9)?.as_deref(),
                r.get::<_, Option<String>>(10)?.as_deref(),
            ),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// What the cover choice needs for one model: its location, pinned cover and files.
pub struct PreviewFiles {
    pub library: String,
    pub folder: String,
    pub cover: Option<String>,
    pub files: Vec<crate::preview::FileInfo>,
}

pub fn preview_files(conn: &Connection, id: i64) -> AppResult<Option<PreviewFiles>> {
    let head = conn
        .query_row(
            "SELECT l.name, m.folder, m.cover FROM models m JOIN libraries l ON l.id = m.library_id
             WHERE m.id = ?1 AND m.present = 1",
            [id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)),
        )
        .optional()?;
    let Some((library, folder, cover)) = head else { return Ok(None) };
    let mut stmt = conn.prepare("SELECT rel_path, size, COALESCE(hash, mtime) FROM files WHERE model_id = ?1")?;
    let files = stmt
        .query_map([id], |r| {
            let rel: String = r.get(0)?;
            Ok(crate::preview::FileInfo {
                kind: crate::layout::kind_of(rel.rsplit('/').next().unwrap_or(&rel)),
                rel,
                size: r.get(1)?,
                stamp: r.get::<_, rusqlite::types::Value>(2).map(|v| match v {
                    rusqlite::types::Value::Text(s) => s,
                    rusqlite::types::Value::Integer(i) => i.to_string(),
                    _ => String::new(),
                })?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(PreviewFiles { library, folder, cover, files }))
}

pub fn has_file(conn: &Connection, id: i64, rel: &str) -> AppResult<bool> {
    Ok(conn
        .query_row("SELECT 1 FROM files WHERE model_id = ?1 AND rel_path = ?2", params![id, rel], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Pins a file as the model's cover, or clears the pin with None.
pub fn set_cover(conn: &Connection, id: i64, rel: Option<&str>) -> AppResult<()> {
    if let Some(rel) = rel {
        if !has_file(conn, id, rel)? {
            return Err(crate::error::msg("That file isn't part of this model"));
        }
    }
    conn.execute("UPDATE models SET cover = ?2 WHERE id = ?1", params![id, rel])?;
    Ok(())
}

/// Sets an OBJ file's unit (mm, cm, m, in); None goes back to mm.
pub fn set_file_unit(conn: &Connection, id: i64, rel: &str, unit: Option<&str>) -> AppResult<()> {
    match unit.filter(|u| *u != "mm") {
        Some(u) if UNITS.contains(&u) => {
            conn.execute(
                "INSERT OR REPLACE INTO file_units (model_id, rel_path, unit) VALUES (?1, ?2, ?3)",
                params![id, rel, u],
            )?;
        }
        Some(u) => return Err(crate::error::msg(format!("Unknown unit {u}"))),
        None => {
            conn.execute("DELETE FROM file_units WHERE model_id = ?1 AND rel_path = ?2", params![id, rel])?;
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRow {
    pub rel_path: String,
    pub size: i64,
    pub mtime: i64,
    pub kind: String,
    /// An OBJ unit override; None means millimetres.
    pub unit: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDetail {
    pub id: i64,
    pub library_id: i64,
    pub library_name: String,
    pub hidden: bool,
    pub folder: String,
    pub path: String,
    pub issue: Option<String>,
    pub notes: String,
    pub source_url: String,
    pub designer: String,
    pub cover: Option<String>,
    pub tags: Vec<String>,
    pub files: Vec<FileRow>,
}

pub fn get_model(conn: &Connection, id: i64, include_hidden: bool, store_root: &str) -> AppResult<Option<ModelDetail>> {
    let head = conn
        .query_row(
            "SELECT m.id, m.library_id, l.name, l.hidden, m.folder, m.issue, m.notes, m.source_url, m.designer, m.cover
             FROM models m JOIN libraries l ON l.id = m.library_id
             WHERE m.id = ?1 AND m.present = 1 AND (?2 OR l.hidden = 0)",
            params![id, include_hidden],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, bool>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                ))
            },
        )
        .optional()?;
    let Some((id, library_id, library_name, hidden, folder, issue, notes, source_url, designer, cover)) = head else {
        return Ok(None);
    };

    let mut stmt = conn.prepare(
        "SELECT f.rel_path, f.size, f.mtime, f.kind, u.unit FROM files f
         LEFT JOIN file_units u ON u.model_id = f.model_id AND u.rel_path = f.rel_path
         WHERE f.model_id = ?1 ORDER BY f.rel_path COLLATE NOCASE",
    )?;
    let files = stmt
        .query_map([id], |r| {
            Ok(FileRow { rel_path: r.get(0)?, size: r.get(1)?, mtime: r.get(2)?, kind: r.get(3)?, unit: r.get(4)? })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut tag_stmt = conn.prepare("SELECT tag FROM tags WHERE model_id = ?1 ORDER BY tag")?;
    let tags = tag_stmt.query_map([id], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;

    let path = Path::new(store_root).join(&library_name).join(&folder).to_string_lossy().into_owned();
    Ok(Some(ModelDetail { id, library_id, library_name, hidden, folder, path, issue, notes, source_url, designer, cover, tags, files }))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MetaPatch {
    pub notes: Option<String>,
    pub source_url: Option<String>,
    pub designer: Option<String>,
}

pub fn update_model_meta(conn: &Connection, id: i64, patch: &MetaPatch) -> AppResult<()> {
    conn.execute(
        "UPDATE models SET notes = COALESCE(?2, notes), source_url = COALESCE(?3, source_url),
                           designer = COALESCE(?4, designer)
         WHERE id = ?1",
        params![id, patch.notes, patch.source_url.as_deref().map(str::trim), patch.designer.as_deref().map(str::trim)],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Tags

/// Tags are free-form but normalised: lowercase, no leading '#', no commas, inner spaces become '-'.
pub fn normalize_tag(raw: &str) -> Option<String> {
    let t = raw.trim().trim_start_matches('#').replace(',', " ").to_lowercase();
    let t = t.split_whitespace().collect::<Vec<_>>().join("-");
    (!t.is_empty()).then_some(t)
}

pub fn set_tags(conn: &mut Connection, id: i64, tags: &[String]) -> AppResult<Vec<String>> {
    let mut clean: Vec<String> = tags.iter().filter_map(|t| normalize_tag(t)).collect();
    clean.sort();
    clean.dedup();
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM tags WHERE model_id = ?1", [id])?;
    for tag in &clean {
        tx.execute("INSERT INTO tags (model_id, tag) VALUES (?1, ?2)", params![id, tag])?;
    }
    tx.commit()?;
    Ok(clean)
}

#[derive(Debug, Serialize)]
pub struct TagCount {
    pub tag: String,
    pub count: i64,
}

pub fn list_tags(conn: &Connection, include_hidden: bool) -> AppResult<Vec<TagCount>> {
    let mut stmt = conn.prepare(
        "SELECT t.tag, COUNT(*) FROM tags t
         JOIN models m ON m.id = t.model_id JOIN libraries l ON l.id = m.library_id
         WHERE m.present = 1 AND l.present = 1 AND (?1 OR l.hidden = 0)
         GROUP BY t.tag ORDER BY t.tag",
    )?;
    let rows = stmt.query_map([include_hidden], |r| Ok(TagCount { tag: r.get(0)?, count: r.get(1)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// ---------------------------------------------------------------------------------------------
// Things that don't fit the layout

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Misfit {
    pub rel_path: String,
    pub reason: String,
    pub size: i64,
    /// Set when the misfit is a model folder (e.g. a grouping folder), so the UI can open it.
    pub model_id: Option<i64>,
}

pub fn list_misfits(conn: &Connection, include_hidden: bool) -> AppResult<Vec<Misfit>> {
    let hidden_prefix = format!("{}/%", crate::layout::HIDDEN_LIBRARY);
    let mut out = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT rel_path, reason, size FROM misfits WHERE (?1 OR rel_path NOT LIKE ?2) ORDER BY rel_path COLLATE NOCASE",
    )?;
    for row in stmt.query_map(params![include_hidden, hidden_prefix], |r| {
        Ok(Misfit { rel_path: r.get(0)?, reason: r.get(1)?, size: r.get(2)?, model_id: None })
    })? {
        out.push(row?);
    }
    let mut stmt = conn.prepare(
        "SELECT l.name || '/' || m.folder, m.issue, m.id FROM models m JOIN libraries l ON l.id = m.library_id
         WHERE m.present = 1 AND l.present = 1 AND m.issue IS NOT NULL AND (?1 OR l.hidden = 0)
         ORDER BY l.name COLLATE NOCASE, m.folder COLLATE NOCASE",
    )?;
    for row in stmt.query_map([include_hidden], |r| {
        Ok(Misfit { rel_path: r.get(0)?, reason: r.get(1)?, size: 0, model_id: Some(r.get(2)?) })
    })? {
        out.push(row?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Scans

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastScan {
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub ok: Option<bool>,
    pub summary: Option<String>,
}

pub fn last_scan(conn: &Connection) -> AppResult<Option<LastScan>> {
    Ok(conn
        .query_row(
            "SELECT started_at, finished_at, ok, summary FROM scans ORDER BY id DESC LIMIT 1",
            [],
            |r| Ok(LastScan { started_at: r.get(0)?, finished_at: r.get(1)?, ok: r.get(2)?, summary: r.get(3)? }),
        )
        .optional()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_normalised() {
        assert_eq!(normalize_tag("  #DnD "), Some("dnd".into()));
        assert_eq!(normalize_tag("Cable  Management"), Some("cable-management".into()));
        assert_eq!(normalize_tag("a,b"), Some("a-b".into()));
        assert_eq!(normalize_tag(" # "), None);
    }

    #[test]
    fn like_patterns_escape_wildcards() {
        assert_eq!(like_pattern("50%_off"), "%50\\%\\_off%");
    }
}
