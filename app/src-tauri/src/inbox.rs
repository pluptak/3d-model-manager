// Inbox folders (docs/spec.md, "Inboxes"): what in a watched folder counts as an item, and how it
// is described for the tray and for filing.
//
// An item is a direct child of an inbox folder that is a 3D file, a folder with a 3D file anywhere
// inside, or a .zip with a 3D file anywhere inside (read from the zip's directory, never extracted
// to list it). Partial downloads and anything modified in the last 2 seconds are skipped and
// counted as pending, so the caller can look again shortly.

use crate::error::{msg, AppResult};
use crate::layout::{self, FileKind};
use crate::scan::hash_file;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

/// How long a file's modified time must be in the past before it counts (docs/spec.md, "Inboxes").
pub const STABLE_MS: i64 = 2000;

/// A partial download untouched this long is a cancelled one and no longer counts as pending.
const ABANDONED_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    File,
    Folder,
    Zip,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InnerFile {
    pub rel_path: String,
    pub size: u64,
    pub kind: FileKind,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub path: String,
    pub name: String,
    pub kind: ItemKind,
    pub size: u64,
    /// Newest modified time inside the item, in ms since the epoch.
    pub modified: i64,
    /// The 3D files in the item, for display.
    pub files: Vec<InnerFile>,
}

/// A file entry inside a zip: its index in the archive and its safe relative path.
#[derive(Debug, Clone)]
pub struct ZipEntry {
    pub index: usize,
    pub rel: String,
    pub size: u64,
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn mtime_ms(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn is_partial_download(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".crdownload", ".part", ".partial", ".tmp", ".download", ".opdownload"].iter().any(|s| lower.ends_with(s))
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Case-insensitive key for a path, used for the ignore list.
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Describes one path as an item, or None when it holds no 3D files.
pub fn describe(path: &Path) -> AppResult<Option<InboxItem>> {
    let meta = fs::metadata(path)?;
    let name = file_name(path);
    if meta.is_dir() {
        return describe_folder(path, name, &meta);
    }
    if layout::extension(&name) == "zip" {
        return describe_zip(path, name, &meta);
    }
    let kind = layout::kind_of(&name);
    if !kind.is_3d() {
        return Ok(None);
    }
    Ok(Some(InboxItem {
        path: path.to_string_lossy().into_owned(),
        files: vec![InnerFile { rel_path: name.clone(), size: meta.len(), kind }],
        name,
        kind: ItemKind::File,
        size: meta.len(),
        modified: mtime_ms(&meta),
    }))
}

fn describe_folder(path: &Path, name: String, meta: &fs::Metadata) -> AppResult<Option<InboxItem>> {
    let mut files = Vec::new();
    let mut size = 0;
    let mut newest = mtime_ms(meta);
    for entry in WalkDir::new(path).min_depth(1).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }
        let entry_name = entry.file_name().to_string_lossy().into_owned();
        if layout::is_ignored_file(&entry_name) {
            continue;
        }
        let Ok(md) = entry.metadata() else { continue };
        size += md.len();
        // A partial download inside means the folder is still arriving.
        newest = newest.max(if is_partial_download(&entry_name) { now_ms() } else { mtime_ms(&md) });
        let kind = layout::kind_of(&entry_name);
        if kind.is_3d() {
            let rel = entry.path().strip_prefix(path).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or(entry_name);
            files.push(InnerFile { rel_path: rel, size: md.len(), kind });
        }
    }
    if files.is_empty() {
        return Ok(None);
    }
    files.sort_by(|a, b| a.rel_path.to_lowercase().cmp(&b.rel_path.to_lowercase()));
    Ok(Some(InboxItem { path: path.to_string_lossy().into_owned(), name, kind: ItemKind::Folder, size, modified: newest, files }))
}

fn describe_zip(path: &Path, name: String, meta: &fs::Metadata) -> AppResult<Option<InboxItem>> {
    let files: Vec<InnerFile> = zip_entries(path)?
        .into_iter()
        .filter_map(|e| {
            let kind = layout::kind_of(e.rel.rsplit('/').next().unwrap_or(&e.rel));
            kind.is_3d().then_some(InnerFile { rel_path: e.rel, size: e.size, kind })
        })
        .collect();
    if files.is_empty() {
        return Ok(None);
    }
    Ok(Some(InboxItem {
        path: path.to_string_lossy().into_owned(),
        name,
        kind: ItemKind::Zip,
        size: meta.len(),
        modified: mtime_ms(meta),
        files,
    }))
}

/// The file entries of a zip that are safe to extract: no directories, no macOS clutter, and no
/// path that escapes the destination (zip-slip entries are dropped).
pub fn zip_entries(path: &Path) -> AppResult<Vec<ZipEntry>> {
    let file = fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| msg(format!("Can't read {}: {e}", path.display())))?;
    let mut out = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|e| msg(format!("Can't read {}: {e}", path.display())))?;
        if entry.is_dir() {
            continue;
        }
        let Some(rel) = entry.enclosed_name() else {
            eprintln!("inbox: skipping unsafe zip entry {:?} in {}", entry.name(), path.display());
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let last = rel.rsplit('/').next().unwrap_or(&rel);
        if rel.starts_with("__MACOSX/") || layout::is_ignored_file(last) {
            continue;
        }
        out.push(ZipEntry { index, rel, size: entry.size() });
    }
    Ok(out)
}

/// Every file of an item (not just 3D files), as (relative path, size, modified ms), for previews.
pub fn all_files(path: &Path) -> AppResult<Vec<(String, u64, i64)>> {
    let meta = fs::metadata(path)?;
    if meta.is_dir() {
        return Ok(WalkDir::new(path)
            .min_depth(1)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file() && !layout::is_ignored_file(&e.file_name().to_string_lossy()))
            .filter_map(|e| {
                let md = e.metadata().ok()?;
                let rel = e.path().strip_prefix(path).ok()?.to_string_lossy().replace('\\', "/");
                Some((rel, md.len(), mtime_ms(&md)))
            })
            .collect());
    }
    if layout::extension(&file_name(path)) == "zip" {
        let modified = mtime_ms(&meta);
        return Ok(zip_entries(path)?.into_iter().map(|e| (e.rel, e.size, modified)).collect());
    }
    Ok(vec![(file_name(path), meta.len(), mtime_ms(&meta))])
}

/// A content fingerprint for the ignore list: the file's hash, or for a folder a hash over its
/// files' relative paths and hashes.
pub fn fingerprint(path: &Path) -> AppResult<String> {
    if path.is_dir() {
        let mut parts: Vec<(String, String)> = Vec::new();
        for entry in WalkDir::new(path).min_depth(1).into_iter().filter_map(Result::ok) {
            if entry.file_type().is_file() {
                let rel = entry.path().strip_prefix(path).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
                parts.push((rel, hash_file(entry.path())?));
            }
        }
        parts.sort();
        let mut hasher = blake3::Hasher::new();
        for (rel, hash) in parts {
            hasher.update(rel.as_bytes());
            hasher.update(b"\0");
            hasher.update(hash.as_bytes());
            hasher.update(b"\n");
        }
        Ok(hasher.finalize().to_hex().to_string())
    } else {
        Ok(hash_file(path)?)
    }
}

pub struct Listing {
    pub items: Vec<InboxItem>,
    /// Entries skipped because they are still arriving; worth looking at again shortly.
    pub pending: usize,
}

/// Lists one inbox folder, newest first. `ignores` maps path_key → fingerprint; an ignored path
/// shows again only if its content changed.
pub fn list_folder(dir: &Path, ignores: &HashMap<String, String>) -> AppResult<Listing> {
    list_folder_at(dir, ignores, now_ms())
}

/// `list_folder` as of `now` (ms). A folder counts as modified when it or anything in it was, so a
/// folder still being extracted waits too.
pub fn list_folder_at(dir: &Path, ignores: &HashMap<String, String>, now: i64) -> AppResult<Listing> {
    let entries: Vec<PathBuf> = fs::read_dir(dir)?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    let names: HashSet<String> = entries.iter().map(|p| file_name(p).to_lowercase()).collect();
    let mut items = Vec::new();
    let mut pending = 0;
    for path in entries {
        let name = file_name(&path);
        if is_partial_download(&name) {
            // Untouched for 10 minutes means abandoned (a cancelled download), not arriving.
            let age = fs::metadata(&path).map(|m| now - mtime_ms(&m)).unwrap_or(0);
            if age < ABANDONED_MS {
                pending += 1;
            }
            continue;
        }
        // Firefox writes `x.zip` as a placeholder next to `x.zip.part` while downloading.
        if names.contains(&format!("{}.part", name.to_lowercase())) {
            pending += 1;
            continue;
        }
        let item = match describe(&path) {
            Ok(Some(item)) => item,
            Ok(None) => continue,
            Err(e) => {
                eprintln!("inbox: skipping {}: {e}", path.display());
                continue;
            }
        };
        if now - item.modified < STABLE_MS {
            pending += 1;
            continue;
        }
        if let Some(ignored) = ignores.get(&path_key(&path)) {
            if fingerprint(&path).ok().as_deref() == Some(ignored.as_str()) {
                continue;
            }
        }
        items.push(item);
    }
    items.sort_by(|a, b| b.modified.cmp(&a.modified));
    Ok(Listing { items, pending })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{Duration, SystemTime};

    pub fn write_old(path: &Path, content: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        age(path);
    }

    /// Backdates a file so it counts as stable.
    pub fn age(path: &Path) {
        let f = fs::File::options().write(true).open(path).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
    }

    pub fn write_zip(path: &Path, entries: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, content) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        age(path);
    }

    #[test]
    fn lists_files_folders_and_zips_with_3d_content() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        write_old(&d.join("cube.stl"), b"solid cube");
        write_old(&d.join("notes.txt"), b"not 3d");
        write_old(&d.join("stand/stand.stl"), b"solid stand");
        write_old(&d.join("stand/photo.png"), b"png");
        write_old(&d.join("photos/a.png"), b"png");
        write_zip(&d.join("goblin.zip"), &[("goblin/goblin.stl", "solid g"), ("goblin/readme.txt", "hi")]);
        write_zip(&d.join("docs.zip"), &[("manual.pdf", "pdf")]);
        write_old(&d.join("big.zip.crdownload"), b"partial");

        // A few seconds on, so the just-created folders count as settled.
        let listing = list_folder_at(d, &HashMap::new(), now_ms() + 5000).unwrap();
        let mut names: Vec<_> = listing.items.iter().map(|i| (i.name.as_str(), i.kind)).collect();
        names.sort_by_key(|(n, _)| n.to_string());
        assert_eq!(names, vec![("cube.stl", ItemKind::File), ("goblin.zip", ItemKind::Zip), ("stand", ItemKind::Folder)]);
        assert_eq!(listing.pending, 1);

        let zip = listing.items.iter().find(|i| i.kind == ItemKind::Zip).unwrap();
        assert_eq!(zip.files.iter().map(|f| f.rel_path.as_str()).collect::<Vec<_>>(), vec!["goblin/goblin.stl"]);
    }

    #[test]
    fn fresh_files_wait_until_stable() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("new.stl"), b"solid").unwrap();
        let listing = list_folder(dir.path(), &HashMap::new()).unwrap();
        assert!(listing.items.is_empty());
        assert_eq!(listing.pending, 1);
        age(&dir.path().join("new.stl"));
        assert_eq!(list_folder(dir.path(), &HashMap::new()).unwrap().items.len(), 1);
    }

    #[test]
    fn ignored_items_stay_hidden_until_their_content_changes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("cube.stl");
        write_old(&p, b"solid one");
        let mut ignores = HashMap::new();
        ignores.insert(path_key(&p), fingerprint(&p).unwrap());
        assert!(list_folder(dir.path(), &ignores).unwrap().items.is_empty());
        write_old(&p, b"solid two");
        assert_eq!(list_folder(dir.path(), &ignores).unwrap().items.len(), 1);
    }

    #[test]
    fn zip_slip_entries_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("evil.zip");
        write_zip(&p, &[("../../evil.stl", "x"), ("ok/fine.stl", "y")]);
        let entries = zip_entries(&p).unwrap();
        assert_eq!(entries.iter().map(|e| e.rel.as_str()).collect::<Vec<_>>(), vec!["ok/fine.stl"]);
    }
}
