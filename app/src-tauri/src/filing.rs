// Filing (docs/spec.md, "Filing"): moving an inbox item (or anything dropped from Explorer) into the
// store as a new model, or into an existing model.
//
// The order is the safety guarantee:
//   1. every file is written as a *new* file (create_new: nothing in the store is ever overwritten),
//      hashing the source while copying, then read back and verified against that hash;
//   2. if anything fails, every file and folder this run created is removed and the source is
//      left untouched;
//   3. only when all files are verified is the source removed: a loose file or folder is deleted
//      (a verified copy exists), a zip goes to the Recycle Bin.
//
// Name clashes are decided by the caller (the frontend asks): merge into the existing model, or
// save as "Name (2)". Inside a merge, an identical file is skipped and a different one with the
// same name is saved as "name (2).ext".

use crate::error::{msg, AppResult};
use crate::inbox::{self, InboxItem, ItemKind};
use crate::layout;
use crate::scan::{self, hash_file};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Target {
    Library { id: i64 },
    Model { id: i64 },
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ClashChoice {
    Merge,
    Suffix,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRequest {
    pub path: String,
    pub target: Target,
    pub on_clash: Option<ClashChoice>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub path: String,
    pub name: String,
    pub library_name: String,
    pub model_name: String,
    /// True when a model folder with that name already exists in the target library.
    pub clash: bool,
    /// Set when the item can't be filed at all (no 3D files, already in the store, …).
    pub error: Option<String>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileOutcome {
    pub path: String,
    pub ok: bool,
    pub model_id: Option<i64>,
    pub library_name: Option<String>,
    pub model_folder: Option<String>,
    pub copied: usize,
    pub skipped: usize,
    pub warning: Option<String>,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Names

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Makes a name safe as a Windows file or folder name: characters Windows refuses become '_',
/// trailing dots and spaces go, and device names (CON, NUL, …) get a leading '_'.
pub fn sanitize_name(raw: &str) -> String {
    let replaced: String = raw.chars().map(|c| if c < ' ' || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let trimmed = replaced.trim().trim_end_matches(['.', ' ']);
    let mut name = if trimmed.is_empty() { "model".to_string() } else { trimmed.to_string() };
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        name.insert(0, '_');
    }
    name
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, ext),
        _ => (name, ""),
    }
}

/// "Name" → "Name (2)", "Name (3)", … : the first that doesn't exist in `dir`.
pub fn next_free_folder(dir: &Path, name: &str) -> String {
    (2..).map(|n| format!("{name} ({n})")).find(|candidate| !dir.join(candidate).exists()).unwrap()
}

/// "dir/name.stl" → "dir/name (2).stl", … : the first that doesn't exist.
pub fn next_free_file(path: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or(Path::new(""));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (stem, ext) = split_ext(&name);
    (2..)
        .map(|n| dir.join(if ext.is_empty() { format!("{stem} ({n})") } else { format!("{stem} ({n}).{ext}") }))
        .find(|candidate| !candidate.exists())
        .unwrap()
}

/// The model folder name an item gets: the file or zip name without its extension, or the folder's name.
pub fn model_name_for(item: &InboxItem) -> String {
    let base = match item.kind {
        ItemKind::Folder => item.name.as_str(),
        ItemKind::File | ItemKind::Zip => split_ext(&item.name).0,
    };
    sanitize_name(base)
}

/// When every entry of a zip sits inside one top-level folder, that wrapper is dropped, so
/// `goblin.zip` → `Goblin\goblin.stl`, not `Goblin\goblin\goblin.stl`.
pub fn strip_wrapper(rels: &[String]) -> Vec<String> {
    let first = rels.first().and_then(|r| r.split_once('/')).map(|(top, _)| top.to_string());
    match first {
        Some(top) if rels.iter().all(|r| r.split_once('/').map(|(t, _)| t == top).unwrap_or(false)) => {
            rels.iter().map(|r| r[top.len() + 1..].to_string()).collect()
        }
        _ => rels.to_vec(),
    }
}

// ---------------------------------------------------------------------------------------------
// Where things go

fn library_name(conn: &Connection, id: i64) -> AppResult<String> {
    conn.query_row("SELECT name FROM libraries WHERE id = ?1 AND present = 1", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| msg("That library no longer exists; rescan the store"))
}

fn model_location(conn: &Connection, id: i64) -> AppResult<(String, String)> {
    conn.query_row(
        "SELECT l.name, m.folder FROM models m JOIN libraries l ON l.id = m.library_id WHERE m.id = ?1 AND m.present = 1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| msg("That model no longer exists; rescan the store"))
}

fn is_inside(path: &Path, root: &Path) -> bool {
    let p = path.to_string_lossy().to_lowercase().replace('/', "\\");
    let r = root.to_string_lossy().to_lowercase().replace('/', "\\");
    let r = r.trim_end_matches('\\');
    p == r || p.starts_with(&format!("{r}\\"))
}

/// Describes a source and refuses what can't be filed.
fn describe_source(root: &Path, path: &Path) -> AppResult<InboxItem> {
    if is_inside(path, root) {
        return Err(msg("This is already in the store"));
    }
    if !path.exists() {
        return Err(msg(format!("{} is gone", path.display())));
    }
    inbox::describe(path)?.ok_or_else(|| msg(format!("No 3D files in {}", path.display())))
}

pub fn plan(conn: &Connection, root: &Path, paths: &[String], target: &Target) -> AppResult<Vec<PlanItem>> {
    let mut out = Vec::new();
    for path in paths {
        let p = Path::new(path);
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let item = describe_source(root, p);
        let (library, model, clash) = match target {
            Target::Library { id } => {
                let lib = library_name(conn, *id)?;
                let model = item.as_ref().map(model_name_for).unwrap_or_default();
                let clash = !model.is_empty() && root.join(&lib).join(&model).exists();
                (lib, model, clash)
            }
            Target::Model { id } => {
                let (lib, folder) = model_location(conn, *id)?;
                (lib, folder, false)
            }
        };
        out.push(PlanItem {
            path: path.clone(),
            name,
            library_name: library,
            model_name: model,
            clash: clash && item.is_ok(),
            error: item.err().map(|e| e.to_string()),
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Doing it

enum Origin {
    File(PathBuf),
    Zip(usize),
}

struct Entry {
    rel: String,
    origin: Origin,
}

fn source_entries(item: &InboxItem) -> AppResult<Vec<Entry>> {
    let path = Path::new(&item.path);
    Ok(match item.kind {
        ItemKind::File => vec![Entry { rel: item.name.clone(), origin: Origin::File(path.to_path_buf()) }],
        ItemKind::Folder => WalkDir::new(path)
            .min_depth(1)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file() && !layout::is_ignored_file(&e.file_name().to_string_lossy()))
            .map(|e| Entry {
                rel: e.path().strip_prefix(path).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default(),
                origin: Origin::File(e.path().to_path_buf()),
            })
            .collect(),
        ItemKind::Zip => {
            let entries = inbox::zip_entries(path)?;
            let rels = strip_wrapper(&entries.iter().map(|e| e.rel.clone()).collect::<Vec<_>>());
            entries.into_iter().zip(rels).map(|(e, rel)| Entry { rel, origin: Origin::Zip(e.index) }).collect()
        }
    })
}

/// Hashes what is read through it, so the copy and its source hash come from one pass.
struct HashingReader<R: Read> {
    inner: R,
    hasher: blake3::Hasher,
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
}

type Archive = zip::ZipArchive<fs::File>;

fn open_origin<'a>(origin: &Origin, zip: &'a mut Option<Archive>) -> AppResult<Box<dyn Read + 'a>> {
    match origin {
        Origin::File(p) => Ok(Box::new(fs::File::open(p)?)),
        Origin::Zip(index) => {
            let archive = zip.as_mut().ok_or_else(|| msg("zip not open"))?;
            Ok(Box::new(archive.by_index(*index).map_err(|e| msg(format!("zip: {e}")))?))
        }
    }
}

fn hash_origin(origin: &Origin, zip: &mut Option<Archive>) -> AppResult<String> {
    let mut reader = HashingReader { inner: open_origin(origin, zip)?, hasher: blake3::Hasher::new() };
    io::copy(&mut reader, &mut io::sink())?;
    Ok(reader.hasher.finalize().to_hex().to_string())
}

/// What this run created, so a failure can remove exactly that and nothing else.
#[derive(Default)]
struct Created {
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl Created {
    fn ensure_dir(&mut self, dir: &Path) -> io::Result<()> {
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

    fn rollback(&self) {
        for f in self.files.iter().rev() {
            let _ = fs::remove_file(f);
        }
        for d in self.dirs.iter().rev() {
            let _ = fs::remove_dir(d);
        }
    }
}

struct Dest {
    library_name: String,
    folder: String,
    dir: PathBuf,
}

pub type Recycler<'a> = &'a dyn Fn(&Path) -> io::Result<()>;
/// Called right after the source has been removed, before the new model is indexed.
pub type AfterRemoved<'a> = &'a dyn Fn();

pub fn file_item(conn: &mut Connection, root: &Path, req: &FileRequest, recycle: Recycler, after_removed: AfterRemoved) -> FileOutcome {
    let mut out = FileOutcome { path: req.path.clone(), ..Default::default() };
    match file_item_inner(conn, root, req, recycle, after_removed, &mut out) {
        Ok(()) => out.ok = true,
        Err(e) => out.error = Some(e.to_string()),
    }
    out
}

fn file_item_inner(
    conn: &mut Connection,
    root: &Path,
    req: &FileRequest,
    recycle: Recycler,
    after_removed: AfterRemoved,
    out: &mut FileOutcome,
) -> AppResult<()> {
    if !root.is_dir() {
        return Err(msg("Store unavailable"));
    }
    let src = PathBuf::from(&req.path);
    let item = describe_source(root, &src)?;

    let dest = match &req.target {
        Target::Library { id } => {
            let library_name = library_name(conn, *id)?;
            let lib_dir = root.join(&library_name);
            if !lib_dir.is_dir() {
                return Err(msg(format!("The library folder {} is missing", lib_dir.display())));
            }
            let folder = model_name_for(&item);
            if lib_dir.join(&folder).exists() {
                match req.on_clash {
                    None => return Err(msg(format!("A model named {folder} already exists in {library_name}"))),
                    Some(ClashChoice::Merge) => Dest { dir: lib_dir.join(&folder), library_name, folder },
                    Some(ClashChoice::Suffix) => {
                        let folder = next_free_folder(&lib_dir, &folder);
                        Dest { dir: lib_dir.join(&folder), library_name, folder }
                    }
                }
            } else {
                Dest { dir: lib_dir.join(&folder), library_name, folder }
            }
        }
        Target::Model { id } => {
            let (library_name, folder) = model_location(conn, *id)?;
            let dir = root.join(&library_name).join(&folder);
            if !dir.is_dir() {
                return Err(msg(format!("The model folder {} is missing; rescan the store", dir.display())));
            }
            Dest { library_name, folder, dir }
        }
    };

    let entries = source_entries(&item)?;
    if entries.is_empty() {
        return Err(msg("Nothing to copy"));
    }
    let mut created = Created::default();
    if let Err(e) = copy_all(&item, &entries, &dest, &mut created, out) {
        created.rollback();
        out.copied = 0;
        out.skipped = 0;
        return Err(e);
    }

    // Everything is verified in the store; now the original can go.
    let removed = match item.kind {
        ItemKind::File => fs::remove_file(&src),
        ItemKind::Folder => fs::remove_dir_all(&src),
        ItemKind::Zip => recycle(&src),
    };
    after_removed();
    if let Err(e) = removed {
        out.warning = Some(format!("Filed, but the original couldn't be removed: {e}"));
    }

    out.model_id = Some(scan::index_model(conn, root, &dest.library_name, &dest.folder)?);
    out.library_name = Some(dest.library_name);
    out.model_folder = Some(dest.folder);
    Ok(())
}

fn copy_all(item: &InboxItem, entries: &[Entry], dest: &Dest, created: &mut Created, out: &mut FileOutcome) -> AppResult<()> {
    let mut zip: Option<Archive> = match item.kind {
        ItemKind::Zip => Some(
            zip::ZipArchive::new(fs::File::open(&item.path)?).map_err(|e| msg(format!("Can't read {}: {e}", item.name)))?,
        ),
        _ => None,
    };
    created.ensure_dir(&dest.dir)?;

    for entry in entries {
        let rel: PathBuf = entry.rel.split('/').filter(|c| !c.is_empty()).map(sanitize_name).collect();
        let mut target = dest.dir.join(rel);

        if target.exists() {
            // Only possible when merging: skip an identical file, keep both when they differ.
            let existing = hash_file(&target).map_err(|e| msg(format!("Can't compare with {}: {e}", target.display())))?;
            if existing == hash_origin(&entry.origin, &mut zip)? {
                out.skipped += 1;
                continue;
            }
            target = next_free_file(&target);
        }
        if let Some(parent) = target.parent() {
            created.ensure_dir(parent)?;
        }

        let file = fs::OpenOptions::new().write(true).create_new(true).open(&target)?;
        created.files.push(target.clone());
        let mut reader = HashingReader { inner: open_origin(&entry.origin, &mut zip)?, hasher: blake3::Hasher::new() };
        let mut writer = BufWriter::with_capacity(1 << 20, file);
        io::copy(&mut reader, &mut writer)?;
        writer.flush()?;
        drop(writer);

        let expected = reader.hasher.finalize().to_hex().to_string();
        let actual = hash_file(&target)?;
        if actual != expected {
            return Err(msg(format!("The copy of {} didn't verify", entry.rel)));
        }
        out.copied += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, ModelQuery};
    use crate::inbox::tests::{write_old, write_zip};

    struct World {
        _dirs: (tempfile::TempDir, tempfile::TempDir, tempfile::TempDir),
        root: PathBuf,
        inbox: PathBuf,
        recycled: PathBuf,
        conn: Connection,
    }

    fn world() -> World {
        let (store, inbox, bin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = store.path().to_path_buf();
        fs::create_dir_all(root.join("Tools/Cable clip")).unwrap();
        fs::write(root.join("Tools/Cable clip/clip.stl"), "solid clip").unwrap();
        fs::create_dir_all(root.join("Miniatures")).unwrap();
        let mut conn = catalog::open_in_memory().unwrap();
        scan::scan(&mut conn, &root, |_| {}).unwrap();
        World {
            root,
            inbox: inbox.path().to_path_buf(),
            recycled: bin.path().to_path_buf(),
            conn,
            _dirs: (store, inbox, bin),
        }
    }

    impl World {
        fn library(&self, name: &str) -> Target {
            let id = catalog::list_libraries(&self.conn, true).unwrap().into_iter().find(|l| l.name == name).unwrap().id;
            Target::Library { id }
        }
        fn model(&self, folder: &str) -> Target {
            let id = catalog::list_models(&self.conn, &ModelQuery { include_hidden: true, ..Default::default() })
                .unwrap()
                .into_iter()
                .find(|m| m.folder == folder)
                .unwrap()
                .id;
            Target::Model { id }
        }
        fn file(&mut self, name: &str, target: Target, on_clash: Option<ClashChoice>) -> FileOutcome {
            let bin = self.recycled.clone();
            let recycle = move |p: &Path| fs::rename(p, bin.join(p.file_name().unwrap()));
            let req = FileRequest { path: self.inbox.join(name).to_string_lossy().into_owned(), target, on_clash };
            file_item(&mut self.conn, &self.root, &req, &recycle, &|| ())
        }
    }

    fn listing(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = WalkDir::new(dir)
            .min_depth(1)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .map(|e| e.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(sanitize_name("Goblin: v2?"), "Goblin_ v2_");
        assert_eq!(sanitize_name("trailing dots... "), "trailing dots");
        assert_eq!(sanitize_name("CON"), "_CON");
        assert_eq!(sanitize_name("con.stl"), "_con.stl");
        assert_eq!(sanitize_name("   "), "model");
        assert_eq!(sanitize_name("Hogwarts+SnowGlobe"), "Hogwarts+SnowGlobe");
    }

    #[test]
    fn wrapper_folders_are_dropped() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(strip_wrapper(&s(&["g/a.stl", "g/sub/b.stl"])), s(&["a.stl", "sub/b.stl"]));
        assert_eq!(strip_wrapper(&s(&["g/a.stl", "h/b.stl"])), s(&["g/a.stl", "h/b.stl"]));
        assert_eq!(strip_wrapper(&s(&["a.stl", "g/b.stl"])), s(&["a.stl", "g/b.stl"]));
    }

    #[test]
    fn a_loose_file_becomes_a_model_folder() {
        let mut w = world();
        write_old(&w.inbox.join("benchy.stl"), b"solid benchy");
        let target = w.library("Miniatures");
        let out = w.file("benchy.stl", target, None);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(listing(&w.root.join("Miniatures/benchy")), vec!["benchy.stl"]);
        assert!(!w.inbox.join("benchy.stl").exists());
        assert_eq!(out.model_folder.as_deref(), Some("benchy"));
        let found = catalog::list_models(&w.conn, &ModelQuery { search: Some("benchy".into()), ..Default::default() }).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].three_d_count, 1);
    }

    #[test]
    fn a_zip_is_extracted_without_its_wrapper_and_recycled() {
        let mut w = world();
        write_zip(&w.inbox.join("goblin-v2.zip"), &[("goblin-v2/goblin.stl", "solid g"), ("goblin-v2/img/photo.png", "png")]);
        let target = w.library("Miniatures");
        let out = w.file("goblin-v2.zip", target, None);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(listing(&w.root.join("Miniatures/goblin-v2")), vec!["goblin.stl", "img/photo.png"]);
        assert!(!w.inbox.join("goblin-v2.zip").exists());
        assert!(w.recycled.join("goblin-v2.zip").exists());
    }

    #[test]
    fn a_folder_moves_with_its_structure() {
        let mut w = world();
        write_old(&w.inbox.join("phone-stand/stand.stl"), b"solid s");
        write_old(&w.inbox.join("phone-stand/supported/stand_sup.stl"), b"solid t");
        let target = w.library("Tools");
        let out = w.file("phone-stand", target, None);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(listing(&w.root.join("Tools/phone-stand")), vec!["stand.stl", "supported/stand_sup.stl"]);
        assert!(!w.inbox.join("phone-stand").exists());
    }

    #[test]
    fn clashes_need_a_choice_then_merge_or_suffix() {
        let mut w = world();
        write_old(&w.inbox.join("Cable clip.stl"), b"solid other clip");

        let lib = w.library("Tools");
        let plan = plan(&w.conn, &w.root, &[w.inbox.join("Cable clip.stl").to_string_lossy().into_owned()], &lib).unwrap();
        assert!(plan[0].clash);

        let refused = w.file("Cable clip.stl", lib.clone(), None);
        assert!(!refused.ok);
        assert!(w.inbox.join("Cable clip.stl").exists(), "source untouched");

        let suffixed = w.file("Cable clip.stl", lib.clone(), Some(ClashChoice::Suffix));
        assert!(suffixed.ok, "{:?}", suffixed.error);
        assert_eq!(suffixed.model_folder.as_deref(), Some("Cable clip (2)"));
        assert_eq!(listing(&w.root.join("Tools/Cable clip (2)")), vec!["Cable clip.stl"]);
    }

    #[test]
    fn merging_skips_identical_files_and_keeps_both_when_different() {
        let mut w = world();
        write_old(&w.inbox.join("clip-update/clip.stl"), b"solid clip"); // identical to the store's
        write_old(&w.inbox.join("clip-update/clip_v2.stl"), b"solid v2");
        write_old(&w.inbox.join("clip-update/notes/clip.stl"), b"different"); // different path, new
        let target = w.model("Cable clip");
        let out = w.file("clip-update", target, None);
        assert!(out.ok, "{:?}", out.error);
        assert_eq!(out.skipped, 1);
        assert_eq!(listing(&w.root.join("Tools/Cable clip")), vec!["clip.stl", "clip_v2.stl", "notes/clip.stl"]);

        write_old(&w.inbox.join("clip.stl"), b"solid clip, changed");
        let target = w.model("Cable clip");
        let out = w.file("clip.stl", target, None);
        assert!(out.ok, "{:?}", out.error);
        assert!(w.root.join("Tools/Cable clip/clip (2).stl").exists());
    }

    #[test]
    fn a_failure_removes_everything_this_run_created() {
        let mut w = world();
        // b.stl collides with a *folder* of that name in the model: comparing it fails mid-run.
        fs::create_dir_all(w.root.join("Tools/Cable clip/b.stl")).unwrap();
        write_old(&w.inbox.join("pair/a.stl"), b"solid a");
        write_old(&w.inbox.join("pair/b.stl"), b"solid b");
        write_old(&w.inbox.join("pair/sub/c.stl"), b"solid c");
        let before = listing(&w.root);
        let target = w.model("Cable clip");
        let out = w.file("pair", target, None);
        assert!(!out.ok);
        assert_eq!(listing(&w.root), before, "nothing new left in the store");
        assert!(!w.root.join("Tools/Cable clip/sub").exists());
        assert_eq!(listing(&w.inbox.join("pair")), vec!["a.stl", "b.stl", "sub/c.stl"], "source untouched");
    }

    #[test]
    fn store_files_and_non_3d_items_are_refused() {
        let mut w = world();
        write_old(&w.inbox.join("manual.pdf"), b"pdf");
        let target = w.library("Tools");
        assert!(!w.file("manual.pdf", target.clone(), None).ok);
        let req = FileRequest {
            path: w.root.join("Tools/Cable clip/clip.stl").to_string_lossy().into_owned(),
            target,
            on_clash: None,
        };
        let out = file_item(&mut w.conn, &w.root.clone(), &req, &|_| Ok(()), &|| ());
        assert_eq!(out.error.as_deref(), Some("This is already in the store"));
    }
}
