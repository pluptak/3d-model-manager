// The tidy-up (docs/spec.md, "Tidying up the existing store").
//
// `plan` walks the store on disk (not the catalog, which may be stale) and proposes the moves that
// bring it to Library\Model\. `run` carries out the moves a person kept ticked:
//
// - Each move is a rename on the share. Loose files get a new model folder and one rename per file,
//   undone together if one fails, so nothing is ever half-moved.
// - A move whose name is still taken by a folder another move empties waits for the others; if the
//   name is still taken then, the next free "Name (n)" is used and reported.
// - Folders a move leaves empty (nothing but Windows clutter and empty folders) are removed, never
//   anything else: removal is remove_dir, which refuses a folder with something in it.
// - Every move is appended to _Backup\tidy-up-<UTC stamp>.csv as it happens. If the log can't be
//   created, nothing moves.
//
// The catalog follows: each new model gets a fresh row with the in-between folder names as tags,
// plus the tags of the grouping folder it came out of. Rows of grouping folders that are gone are
// dropped, unless they hold notes, a source or a designer: those are marked missing, and the
// Orphaned list offers them.

use crate::backup::utc_stamp;
use crate::catalog::{self, now_secs};
use crate::error::{msg, AppError, AppResult};
use crate::filing::{next_free_folder, sanitize_name};
use crate::layout::{self, BACKUP_DIR, UNSORTED_LIBRARY};
use crate::scan;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MoveKind {
    /// A model folder below a grouping folder moves up into its library.
    Nested,
    /// Loose 3D files in a library get a model folder of their own.
    Loose,
    /// 3D files in the store root go to Unsorted.
    Root,
    /// A top-level folder that looks like a model, not a library, goes to Unsorted (flagged).
    LibraryModel,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TidyMove {
    pub kind: MoveKind,
    /// Store-relative, '/'-separated: the folder that moves (Nested, LibraryModel), or the folder
    /// the loose files are in (Loose: the library; Root: "").
    pub from: String,
    /// Loose and Root: the files that move together, a 3D file and its same-named companions.
    #[serde(default)]
    pub files: Vec<String>,
    /// Where it goes: `<library>\<folder>`.
    pub library: String,
    pub folder: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// The natural name was taken, so `folder` has a " (n)" suffix.
    #[serde(default)]
    pub renamed: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TidyPlan {
    pub moves: Vec<TidyMove>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TidyFailure {
    pub from: String,
    pub error: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TidyRenamed {
    pub from: String,
    pub library: String,
    pub folder: String,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TidyResult {
    pub moved: usize,
    pub failed: Vec<TidyFailure>,
    /// Moves that got another name than the one reviewed, because it was still taken.
    pub renamed: Vec<TidyRenamed>,
    pub removed_folders: usize,
    /// The log, relative to the store root.
    pub log: String,
    /// The log or the catalog couldn't be kept up (the moves themselves are done).
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------------------------------------
// Planning

/// A folder as read from disk.
struct Node {
    name: String,
    /// Not counting Windows clutter.
    files: Vec<String>,
    dirs: Vec<Node>,
    /// Couldn't be listed: nothing in it is proposed, and it's never counted as emptied.
    unreadable: bool,
    /// Holds something that's neither a file nor a folder (a link), so it's never emptied.
    others: bool,
}

fn read_node(path: &Path, name: String) -> Node {
    let mut node = Node { name, files: Vec::new(), dirs: Vec::new(), unreadable: false, others: false };
    let Ok(entries) = fs::read_dir(path) else {
        node.unreadable = true;
        return node;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            node.unreadable = true;
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        match entry.file_type() {
            Ok(ft) if ft.is_dir() => node.dirs.push(read_node(&entry.path(), name)),
            Ok(ft) if ft.is_file() => {
                if !layout::is_ignored_file(&name) {
                    node.files.push(name);
                }
            }
            _ => node.others = true,
        }
    }
    node.files.sort_by_key(|n| n.to_lowercase());
    node.dirs.sort_by_key(|d| d.name.to_lowercase());
    node
}

impl Node {
    fn has_3d_file(&self) -> bool {
        self.files.iter().any(|f| layout::kind_of(f).is_3d())
    }

    /// A model: it holds a 3D file itself or inside its inner folders.
    fn is_model(&self) -> bool {
        self.has_3d_file() || self.dirs.iter().any(|d| layout::is_inner_folder(&d.name, &self.name) && d.is_model())
    }

    fn has_3d_anywhere(&self) -> bool {
        self.has_3d_file() || self.dirs.iter().any(|d| d.has_3d_anywhere())
    }

    /// Has 3D files below it other than in its inner folders.
    fn has_3d_outside_inner(&self) -> bool {
        self.dirs.iter().any(|d| {
            if layout::is_inner_folder(&d.name, &self.name) {
                d.has_3d_outside_inner()
            } else {
                d.has_3d_anywhere()
            }
        })
    }

    /// Every name in the folder, lowercased.
    fn names(&self) -> HashSet<String> {
        self.files.iter().map(|f| f.to_lowercase()).chain(self.dirs.iter().map(|d| d.name.to_lowercase())).collect()
    }
}

fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s,
        _ => name,
    }
}

/// Loose 3D files grouped with the other files of the same name (`goblin.stl`, `goblin.3mf`,
/// `goblin.jpg`): (model folder name, files, 3D files first).
fn loose_groups(files: &[String]) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for f in files.iter().filter(|f| layout::kind_of(f).is_3d()) {
        let key = stem(f).to_lowercase();
        match index.get(&key) {
            Some(&i) => groups[i].1.push(f.clone()),
            None => {
                index.insert(key, groups.len());
                groups.push((sanitize_name(stem(f)), vec![f.clone()]));
            }
        }
    }
    for f in files.iter().filter(|f| !layout::kind_of(f).is_3d()) {
        if let Some(&i) = index.get(&stem(f).to_lowercase()) {
            groups[i].1.push(f.clone());
        }
    }
    // The 3D files first: the first one names the move in the review and the summary.
    for g in &mut groups {
        g.1.sort_by_key(|n| (!layout::kind_of(n).is_3d(), n.to_lowercase()));
    }
    groups
}

/// The in-between folder names as tags, without one that only repeats the model's own name.
fn tags_from(chain: &[String], model: &str) -> Vec<String> {
    let own = catalog::normalize_tag(model);
    let mut out: Vec<String> = Vec::new();
    for t in chain.iter().filter_map(|c| catalog::normalize_tag(c)) {
        if Some(&t) != own.as_ref() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

struct Proposal {
    kind: MoveKind,
    from: String,
    files: Vec<String>,
    library: String,
    natural: String,
    tags: Vec<String>,
    /// Nested: the grouping folder directly in the library that the model is in. It's still there
    /// when the model moves out, so its name always counts as taken.
    own_top: Option<String>,
}

/// Proposes each model inside a grouping folder. Returns whether the moves leave it empty.
fn walk_grouping(library: &str, dir: &Node, chain: &[String], rel: &str, top: &str, out: &mut Vec<Proposal>) -> bool {
    if dir.unreadable {
        return false;
    }
    // A grouping folder holds no 3D files itself, so any file left in it keeps it.
    let mut emptied = dir.files.is_empty() && !dir.others;
    for c in &dir.dirs {
        let c_rel = format!("{rel}/{}", c.name);
        if c.unreadable {
            emptied = false;
        } else if c.is_model() {
            out.push(Proposal {
                kind: MoveKind::Nested,
                from: c_rel,
                files: Vec::new(),
                library: library.to_string(),
                natural: c.name.clone(),
                tags: tags_from(chain, &c.name),
                own_top: Some(top.to_string()),
            });
        } else {
            let mut next = chain.to_vec();
            next.push(c.name.clone());
            if !walk_grouping(library, c, &next, &c_rel, top, out) {
                emptied = false;
            }
        }
    }
    emptied
}

/// The moves that bring the store to Library\Model\ (docs/spec.md, "How it proposes moves"). The
/// hidden library is only looked at when `include_hidden`.
pub fn plan(root: &Path, include_hidden: bool) -> AppResult<TidyPlan> {
    let entries = fs::read_dir(root).map_err(|e| msg(format!("Store unavailable: {} ({e})", root.display())))?;
    let mut root_files = Vec::new();
    let mut tops = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            if layout::is_library_dir(&name) && (include_hidden || !layout::is_hidden_library(&name)) {
                tops.push(read_node(&entry.path(), name));
            }
        } else if ft.is_file() && !layout::is_ignored_file(&name) {
            root_files.push(name);
        }
    }
    root_files.sort_by_key(|n| n.to_lowercase());
    tops.sort_by_key(|t| t.name.to_lowercase());
    let unsorted = tops
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(UNSORTED_LIBRARY))
        .map(|t| t.name.clone())
        .unwrap_or_else(|| UNSORTED_LIBRARY.to_string());

    let mut proposals = Vec::new();
    // Folders directly in a library that the moves leave empty, by library (lowercased).
    let mut emptied: HashMap<String, HashSet<String>> = HashMap::new();

    for (name, files) in loose_groups(&root_files) {
        proposals.push(Proposal { kind: MoveKind::Root, from: String::new(), files, library: unsorted.clone(), natural: name, tags: Vec::new(), own_top: None });
    }
    for top in &tops {
        if top.unreadable {
            continue;
        }
        let ours = top.name.eq_ignore_ascii_case(UNSORTED_LIBRARY) || layout::is_hidden_library(&top.name);
        if !ours && top.is_model() && !top.has_3d_outside_inner() {
            proposals.push(Proposal {
                kind: MoveKind::LibraryModel,
                from: top.name.clone(),
                files: Vec::new(),
                library: unsorted.clone(),
                natural: sanitize_name(&top.name),
                tags: Vec::new(),
                own_top: None,
            });
            continue;
        }
        for (name, files) in loose_groups(&top.files) {
            proposals.push(Proposal { kind: MoveKind::Loose, from: top.name.clone(), files, library: top.name.clone(), natural: name, tags: Vec::new(), own_top: None });
        }
        for d in &top.dirs {
            if d.is_model() {
                continue; // already a model directly in its library
            }
            let rel = format!("{}/{}", top.name, d.name);
            if walk_grouping(&top.name, d, std::slice::from_ref(&d.name), &rel, &d.name, &mut proposals) {
                emptied.entry(top.name.to_lowercase()).or_default().insert(d.name.to_lowercase());
            }
        }
    }

    // Names: what's in each destination library now, less the folders the moves empty, plus each
    // name given out so far.
    let mut taken: HashMap<String, HashSet<String>> = HashMap::new();
    let mut moves = Vec::with_capacity(proposals.len());
    for p in proposals {
        let key = p.library.to_lowercase();
        let names = taken.entry(key.clone()).or_insert_with(|| {
            let mut names = tops.iter().find(|t| t.name.to_lowercase() == key).map(Node::names).unwrap_or_default();
            if let Some(gone) = emptied.get(&key) {
                names.retain(|n| !gone.contains(n));
            }
            names
        });
        let is_taken = |n: &str| {
            let n = n.to_lowercase();
            names.contains(&n) || p.own_top.as_deref().is_some_and(|o| o.to_lowercase() == n)
        };
        let folder = if is_taken(&p.natural) {
            (2..).map(|k| format!("{} ({k})", p.natural)).find(|c| !is_taken(c)).unwrap()
        } else {
            p.natural.clone()
        };
        names.insert(folder.to_lowercase());
        moves.push(TidyMove { kind: p.kind, from: p.from, files: p.files, library: p.library, renamed: folder != p.natural, folder, tags: p.tags });
    }
    moves.sort_by(|a, b| {
        (a.library.to_lowercase(), a.from.to_lowercase(), a.files.first().map(|f| f.to_lowercase()))
            .cmp(&(b.library.to_lowercase(), b.from.to_lowercase(), b.files.first().map(|f| f.to_lowercase())))
    });
    Ok(TidyPlan { moves })
}

// ---------------------------------------------------------------------------------------------
// Running

/// A store-relative path as people see it: backslashes.
fn shown(rel: &str) -> String {
    rel.replace('/', "\\")
}

fn join_rel(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// What a move takes, as shown in progress and in the summary.
fn source_label(m: &TidyMove) -> String {
    match m.kind {
        MoveKind::Nested | MoveKind::LibraryModel => shown(&m.from),
        MoveKind::Loose | MoveKind::Root => shown(&join_rel(&m.from, m.files.first().map(String::as_str).unwrap_or(""))),
    }
}

fn csv(s: &str) -> String {
    if s.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// The move log in _Backup (docs/spec.md, "Review and run"): one row per folder or file moved,
/// written as it happens, so a run that stops halfway still says what it did.
struct Log {
    file: fs::File,
    rel: String,
    error: Option<String>,
}

impl Log {
    fn create(root: &Path) -> AppResult<Log> {
        let refuse = |e: io::Error| msg(format!("Couldn't write the tidy-up log in {BACKUP_DIR} ({e}), so nothing was moved"));
        let dir = root.join(BACKUP_DIR);
        fs::create_dir_all(&dir).map_err(refuse)?;
        let stamp = utc_stamp(now_secs());
        for n in 1..100 {
            let name = if n == 1 { format!("tidy-up-{stamp}.csv") } else { format!("tidy-up-{stamp}-{n}.csv") };
            match fs::OpenOptions::new().write(true).create_new(true).open(dir.join(&name)) {
                Ok(mut file) => {
                    // A BOM so Excel reads non-English names right.
                    file.write_all("\u{FEFF}from,to,result\r\n".as_bytes()).map_err(refuse)?;
                    return Ok(Log { file, rel: format!("{BACKUP_DIR}\\{name}"), error: None });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(refuse(e)),
            }
        }
        Err(msg("Couldn't pick a name for the tidy-up log, so nothing was moved"))
    }

    fn row(&mut self, from: &str, to: &str, result: &str) {
        let line = format!("{},{},{}\r\n", csv(from), csv(to), csv(result));
        if let Err(e) = self.file.write_all(line.as_bytes()) {
            self.error.get_or_insert_with(|| format!("The tidy-up log {} is incomplete: {e}", self.rel));
        }
    }
}

/// Checks a move against the tidy-up's rules before running it: what came back from the window
/// must still describe a move the plan could have proposed.
fn validate(root: &Path, m: &TidyMove) -> AppResult<()> {
    let comps: Vec<&str> = if m.from.is_empty() { Vec::new() } else { m.from.split('/').collect() };
    let bad_part = |c: &str| c.is_empty() || c == "." || c == ".." || c.contains(['\\', ':']);
    if comps.iter().any(|c| bad_part(c)) || m.files.iter().any(|f| bad_part(f) || f.contains('/')) {
        return Err(msg("That isn't a path in the store"));
    }
    if m.folder.is_empty() || m.folder != sanitize_name(&m.folder) || m.folder.contains(['/', '\\']) {
        return Err(msg(format!("\"{}\" can't be a folder name", m.folder)));
    }
    let to_unsorted = m.library.eq_ignore_ascii_case(UNSORTED_LIBRARY);
    let files_here = |dir: &Path| {
        !m.files.is_empty() && m.files.iter().any(|f| layout::kind_of(f).is_3d()) && m.files.iter().all(|f| dir.join(f).is_file())
    };
    let exists = match m.kind {
        MoveKind::Nested | MoveKind::LibraryModel => root.join(&m.from).is_dir() && m.files.is_empty(),
        MoveKind::Loose => files_here(&root.join(&m.from)),
        MoveKind::Root => files_here(root),
    };
    if !exists {
        return Err(msg("It's no longer there"));
    }
    let fits = match m.kind {
        MoveKind::Nested => comps.len() >= 3 && layout::is_library_dir(comps[0]) && comps[0] == m.library,
        MoveKind::LibraryModel => {
            comps.len() == 1
                && layout::is_library_dir(comps[0])
                && !comps[0].eq_ignore_ascii_case(UNSORTED_LIBRARY)
                && !layout::is_hidden_library(comps[0])
                && to_unsorted
        }
        MoveKind::Loose => comps.len() == 1 && layout::is_library_dir(comps[0]) && comps[0] == m.library,
        MoveKind::Root => comps.is_empty() && to_unsorted,
    };
    if !fits {
        return Err(msg("That isn't a move the tidy-up makes"));
    }
    Ok(())
}

/// Windows refuses to move a file that's open elsewhere (a slicer); say so.
fn move_error(e: io::Error, what: &str) -> AppError {
    match e.raw_os_error() {
        Some(5) | Some(32) | Some(33) => msg(format!("Couldn't move {what}: a file in it is open in another program (the slicer?)")),
        _ => msg(format!("Couldn't move {what}: {e}")),
    }
}

/// Moves loose files into a new model folder; if one can't move, the others go back and the folder
/// is removed again.
fn move_files(src: &Path, files: &[String], dest: &Path) -> AppResult<()> {
    fs::create_dir(dest).map_err(|e| msg(format!("Couldn't create {}: {e}", dest.display())))?;
    let mut moved: Vec<&String> = Vec::new();
    for f in files {
        // The folder is new and the names are distinct, so nothing is replaced.
        if let Err(e) = fs::rename(src.join(f), dest.join(f)) {
            for g in moved.iter().rev() {
                let _ = fs::rename(dest.join(g), src.join(g));
            }
            let _ = fs::remove_dir(dest);
            return Err(move_error(e, f));
        }
        moved.push(f);
    }
    Ok(())
}

/// True when the folder holds nothing but Windows clutter and folders that are empty the same way.
fn is_empty_tree(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else { return false };
    for entry in entries {
        let Ok(entry) = entry else { return false };
        let name = entry.file_name().to_string_lossy().into_owned();
        match entry.file_type() {
            Ok(ft) if ft.is_dir() => {
                if !is_empty_tree(&entry.path()) {
                    return false;
                }
            }
            Ok(ft) if ft.is_file() && layout::is_ignored_file(&name) => {}
            _ => return false,
        }
    }
    true
}

/// Removes an empty tree bottom-up. Only clutter files are deleted, and folders go with
/// remove_dir, which refuses one that isn't empty. Returns how many folders went.
fn remove_empty_tree(dir: &Path) -> io::Result<usize> {
    let mut removed = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        if ft.is_dir() {
            removed += remove_empty_tree(&entry.path())?;
        } else if ft.is_file() && layout::is_ignored_file(&entry.file_name().to_string_lossy()) {
            fs::remove_file(entry.path())?;
        } else {
            return Err(io::Error::other("not empty"));
        }
    }
    fs::remove_dir(dir)?;
    Ok(removed + 1)
}

/// After a model moved out of `start`, removes the folders it left empty, up to (not including)
/// `stop`, the library. Returns the store-relative paths removed.
fn prune_empty(root: &Path, start: &Path, stop: &Path, result: &mut TidyResult) -> Vec<String> {
    let mut removed = Vec::new();
    let mut dir = start.to_path_buf();
    while dir != stop && dir.starts_with(stop) {
        if !is_empty_tree(&dir) {
            break;
        }
        match remove_empty_tree(&dir) {
            Ok(n) => {
                result.removed_folders += n;
                removed.push(dir.strip_prefix(root).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default());
            }
            Err(_) => break,
        }
        if !dir.pop() {
            break;
        }
    }
    removed
}

/// A catalog row the moves take models out of: a grouping folder, or a folder inside a top-level
/// folder that moves whole.
struct SourceRow {
    id: i64,
    library: String,
    folder: String,
    tags: Vec<String>,
    /// Notes, a source or a designer: worth keeping for the Orphaned list.
    keep: bool,
}

fn rows_where(conn: &Connection, filter: &str, args: &[&str]) -> AppResult<Vec<SourceRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT m.id, l.name, m.folder, (m.notes != '' OR m.source_url != '' OR m.designer != '')
         FROM models m JOIN libraries l ON l.id = m.library_id WHERE m.present = 1 AND {filter}"
    ))?;
    let rows: Vec<(i64, String, String, bool)> =
        stmt.query_map(rusqlite::params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (id, library, folder, keep) in rows {
        let mut tags_stmt = conn.prepare("SELECT tag FROM tags WHERE model_id = ?1 ORDER BY tag")?;
        let tags = tags_stmt.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        out.push(SourceRow { id, library, folder, tags, keep });
    }
    Ok(out)
}

fn source_rows(conn: &Connection, m: &TidyMove) -> AppResult<Vec<SourceRow>> {
    let comps: Vec<&str> = m.from.split('/').collect();
    match m.kind {
        MoveKind::Nested => rows_where(conn, "l.name = ?1 COLLATE NOCASE AND m.folder = ?2 COLLATE NOCASE", &[comps[0], comps[1]]),
        MoveKind::LibraryModel => rows_where(conn, "l.name = ?1 COLLATE NOCASE", &[comps[0]]),
        MoveKind::Loose | MoveKind::Root => Ok(Vec::new()),
    }
}

/// A move that ran: where it went, and the rows it took models out of.
struct Done {
    library: String,
    folder: String,
    tags: Vec<String>,
    sources: Vec<usize>,
}

/// Runs the moves (docs/spec.md, "Review and run"). `on_progress(done, total, current)`.
pub fn run(conn: &mut Connection, root: &Path, moves: &[TidyMove], mut on_progress: impl FnMut(usize, usize, &str)) -> AppResult<TidyResult> {
    if !root.is_dir() {
        return Err(msg("The store is unavailable, so nothing can be changed right now"));
    }
    let mut log = Log::create(root)?;
    let mut result = TidyResult { log: log.rel.clone(), ..Default::default() };

    let mut rows: Vec<SourceRow> = Vec::new();
    let mut valid: Vec<(usize, Vec<usize>)> = Vec::new();
    for (i, m) in moves.iter().enumerate() {
        match validate(root, m) {
            Ok(()) => {
                let mut mine = Vec::new();
                for row in source_rows(conn, m)? {
                    let at = rows.iter().position(|r| r.id == row.id).unwrap_or_else(|| {
                        rows.push(row);
                        rows.len() - 1
                    });
                    mine.push(at);
                }
                valid.push((i, mine));
            }
            Err(e) => {
                log.row(&source_label(m), "", &format!("not moved: {e}"));
                result.failed.push(TidyFailure { from: source_label(m), error: e.to_string() });
            }
        }
    }

    // Folders (store-relative, lowercased) that are gone: removed as empty, or moved whole.
    let mut gone: HashSet<String> = HashSet::new();
    let mut done: Vec<Done> = Vec::new();
    let total = valid.len();
    let mut count = 0;

    // Moves whose name is free go first; the rest wait for the folders those moves empty.
    let mut deferred = Vec::new();
    for (i, sources) in valid {
        let m = &moves[i];
        if root.join(&m.library).join(&m.folder).exists() {
            deferred.push((i, sources));
            continue;
        }
        on_progress(count, total, &source_label(m));
        count += 1;
        execute(root, m, &m.folder, sources, &mut log, &mut result, &mut gone, &mut done);
    }
    for (i, sources) in deferred {
        let m = &moves[i];
        on_progress(count, total, &source_label(m));
        count += 1;
        let lib_dir = root.join(&m.library);
        let folder = if lib_dir.join(&m.folder).exists() {
            let base = if m.renamed { m.folder.rsplit_once(" (").map(|(b, _)| b).unwrap_or(&m.folder) } else { &m.folder };
            next_free_folder(&lib_dir, base)
        } else {
            m.folder.clone()
        };
        if execute(root, m, &folder, sources, &mut log, &mut result, &mut gone, &mut done) && folder != m.folder {
            result.renamed.push(TidyRenamed { from: source_label(m), library: m.library.clone(), folder });
        }
    }
    on_progress(total, total, "");

    if let Err(e) = update_catalog(conn, root, &rows, &gone, &done) {
        result.warnings.push(format!("The catalog wasn't fully updated ({e}); the next scan picks up the new folders, without their tags"));
    }
    if let Some(e) = log.error.take() {
        result.warnings.push(e);
    }
    Ok(result)
}

/// Runs one move and logs it. Returns whether it moved.
#[allow(clippy::too_many_arguments)]
fn execute(
    root: &Path,
    m: &TidyMove,
    folder: &str,
    sources: Vec<usize>,
    log: &mut Log,
    result: &mut TidyResult,
    gone: &mut HashSet<String>,
    done: &mut Vec<Done>,
) -> bool {
    let lib_dir = root.join(&m.library);
    let to_rel = format!("{}/{folder}", m.library);
    let outcome = (|| -> AppResult<()> {
        if !lib_dir.is_dir() {
            if !m.library.eq_ignore_ascii_case(UNSORTED_LIBRARY) {
                return Err(msg(format!("The {} folder is missing", m.library)));
            }
            fs::create_dir(&lib_dir)?;
        }
        match m.kind {
            MoveKind::Nested | MoveKind::LibraryModel => {
                fs::rename(root.join(&m.from), lib_dir.join(folder)).map_err(|e| move_error(e, "the folder"))
            }
            MoveKind::Loose | MoveKind::Root => move_files(&root.join(&m.from), &m.files, &lib_dir.join(folder)),
        }
    })();
    if let Err(e) = outcome {
        log.row(&source_label(m), &shown(&to_rel), &format!("not moved: {e}"));
        result.failed.push(TidyFailure { from: source_label(m), error: e.to_string() });
        return false;
    }

    match m.kind {
        MoveKind::Nested | MoveKind::LibraryModel => log.row(&shown(&m.from), &shown(&to_rel), "moved"),
        MoveKind::Loose | MoveKind::Root => {
            for f in &m.files {
                log.row(&shown(&join_rel(&m.from, f)), &shown(&join_rel(&to_rel, f)), "moved");
            }
        }
    }
    result.moved += 1;
    match m.kind {
        MoveKind::Nested => {
            let from = root.join(&m.from);
            let start = from.parent().map(Path::to_path_buf).unwrap_or_else(|| root.to_path_buf());
            for rel in prune_empty(root, &start, &lib_dir_of(root, &m.from), result) {
                log.row(&shown(&rel), "", "removed: left empty");
                gone.insert(rel.to_lowercase());
            }
        }
        MoveKind::LibraryModel => {
            gone.insert(m.from.to_lowercase());
        }
        _ => {}
    }
    done.push(Done { library: m.library.clone(), folder: folder.to_string(), tags: m.tags.clone(), sources });
    true
}

fn lib_dir_of(root: &Path, from: &str) -> PathBuf {
    root.join(from.split('/').next().unwrap_or(""))
}

fn library_id(conn: &Connection, name: &str) -> AppResult<i64> {
    conn.execute(
        "INSERT INTO libraries (name, hidden, present) VALUES (?1, ?2, 1)
         ON CONFLICT(name) DO UPDATE SET present = 1",
        params![name, layout::is_hidden_library(name)],
    )?;
    Ok(conn.query_row("SELECT id FROM libraries WHERE name = ?1", [name], |r| r.get(0))?)
}

/// Brings the catalog along. Rows of folders that are gone are dropped or, with notes, a source
/// or a designer, marked missing; this goes first, so a new model that takes a removed folder's
/// name gets a row of its own. Each new model is then indexed with its tags.
fn update_catalog(conn: &mut Connection, root: &Path, rows: &[SourceRow], gone: &HashSet<String>, done: &[Done]) -> AppResult<()> {
    let now = now_secs();
    let used: HashSet<usize> = done.iter().flat_map(|d| d.sources.iter().copied()).collect();
    for (i, row) in rows.iter().enumerate() {
        let path = format!("{}/{}", row.library, row.folder).to_lowercase();
        let is_gone = gone.contains(&path) || gone.contains(&row.library.to_lowercase());
        if !used.contains(&i) || !is_gone {
            continue;
        }
        if row.keep {
            conn.execute("UPDATE models SET present = 0, missing_since = ?2 WHERE id = ?1", params![row.id, now])?;
        } else {
            conn.execute("DELETE FROM models WHERE id = ?1", [row.id])?;
        }
    }
    for d in done {
        let library_id = library_id(conn, &d.library)?;
        let existing: Option<i64> = conn
            .query_row(
                "SELECT id FROM models WHERE library_id = ?1 AND folder = ?2 COLLATE NOCASE AND present = 1",
                params![library_id, d.folder],
                |r| r.get(0),
            )
            .optional()?;
        if existing.is_none() {
            conn.execute("INSERT INTO models (library_id, folder, added_at) VALUES (?1, ?2, ?3)", params![library_id, d.folder, now])?;
        }
        let id = scan::index_model(conn, root, &d.library, &d.folder)?;
        let mut tags: Vec<String> = {
            let mut stmt = conn.prepare("SELECT tag FROM tags WHERE model_id = ?1")?;
            let v = stmt.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
            v
        };
        tags.extend(d.tags.iter().cloned());
        for &s in &d.sources {
            tags.extend(rows[s].tags.iter().cloned());
        }
        catalog::set_tags(conn, id, &tags)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ModelQuery;

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    fn store(files: &[(&str, &str)]) -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        for (rel, body) in files {
            write(dir.path(), rel, body);
        }
        let mut conn = catalog::open_in_memory().unwrap();
        scan::scan(&mut conn, dir.path(), |_| {}).unwrap();
        (dir, conn)
    }

    fn messy() -> (tempfile::TempDir, Connection) {
        store(&[
            ("Miniatures/Goblin/goblin.stl", "solid g"), // fits, with a variant folder
            ("Miniatures/Goblin/supported/goblin_s.stl", "solid gs"),
            ("Miniatures/DnD/Monsters/Orc/orc.stl", "solid o"),
            ("Miniatures/DnD/Heroes/Ranger/ranger.stl", "solid r"),
            ("Miniatures/DnD/Heroes/desktop.ini", "x"), // clutter doesn't keep a folder
            ("Miniatures/wolf.stl", "solid w"),
            ("Miniatures/wolf.jpg", "jpg"),
            ("Miniatures/readme.txt", "stays"),
            ("Tools/Clip/clip.stl", "solid c"),
            ("Tools/Storage/Clip/clip2.stl", "solid c2"),
            ("Tools/Storage/notes.txt", "keeps Storage"),
            ("Tools/Lamp/files/lamp.stl", "solid l"), // a download's files folder: fits
            ("Keychain/keychain.stl", "solid k"),
            ("Keychain/photos/k.jpg", "jpg"),
            ("stray.stl", "solid s"),
            ("_Hidden/Old/Deep/deep.stl", "solid d"),
            ("Unsorted/Spool/spool.gcode", "; g"),
        ])
    }

    fn summary(m: &TidyMove) -> String {
        let files = if m.files.is_empty() { String::new() } else { format!(" [{}]", m.files.join(", ")) };
        let tags = if m.tags.is_empty() { String::new() } else { format!(" #{}", m.tags.join(" #")) };
        format!("{:?} {}{} -> {}/{}{}", m.kind, m.from, files, m.library, m.folder, tags)
    }

    fn model_tags(conn: &Connection, lib: &str, folder: &str) -> Vec<String> {
        let m = catalog::list_models(conn, &ModelQuery { include_hidden: true, ..Default::default() })
            .unwrap()
            .into_iter()
            .find(|m| m.library_name == lib && m.folder == folder)
            .unwrap_or_else(|| panic!("no {lib}/{folder} in the catalog"));
        catalog::get_model(conn, m.id, true, "").unwrap().unwrap().tags
    }

    #[test]
    fn proposes_the_spec_rules() {
        let (dir, _) = messy();
        let plan = plan(dir.path(), false).unwrap();
        let got: Vec<String> = plan.moves.iter().map(summary).collect();
        assert_eq!(
            got,
            vec![
                "Loose Miniatures [wolf.stl, wolf.jpg] -> Miniatures/wolf",
                "Nested Miniatures/DnD/Heroes/Ranger -> Miniatures/Ranger #dnd #heroes",
                "Nested Miniatures/DnD/Monsters/Orc -> Miniatures/Orc #dnd #monsters",
                "Nested Tools/Storage/Clip -> Tools/Clip (2) #storage",
                "Root  [stray.stl] -> Unsorted/stray",
                "LibraryModel Keychain -> Unsorted/Keychain",
            ],
            "{got:#?}"
        );
        assert!(plan.moves.iter().find(|m| m.folder == "Clip (2)").unwrap().renamed);

        let with_hidden = super::plan(dir.path(), true).unwrap();
        assert!(with_hidden.moves.iter().any(|m| m.from == "_Hidden/Old/Deep" && m.folder == "Deep" && m.tags == ["old"]));
    }

    #[test]
    fn runs_the_ticked_moves_logs_them_and_brings_the_catalog() {
        let (dir, mut conn) = messy();
        let root = dir.path();
        // The grouping folder has a tag (carried to its models) and notes (kept for Orphaned).
        let dnd = catalog::list_models(&conn, &ModelQuery { search: Some("DnD".into()), ..Default::default() }).unwrap()[0].id;
        catalog::set_tags(&mut conn, dnd, &["rpg".into()]).unwrap();
        conn.execute("UPDATE models SET notes = 'campaign' WHERE id = ?1", [dnd]).unwrap();

        let plan = plan(root, false).unwrap();
        let ticked: Vec<TidyMove> = plan.moves.iter().filter(|m| m.kind != MoveKind::LibraryModel).cloned().collect();
        let mut seen = Vec::new();
        let result = run(&mut conn, root, &ticked, |done, total, _| seen.push((done, total))).unwrap();

        assert_eq!(result.moved, 5, "{result:?}");
        assert!(result.failed.is_empty() && result.renamed.is_empty() && result.warnings.is_empty(), "{result:?}");
        assert_eq!(seen.last(), Some(&(5, 5)));
        for rel in [
            "Miniatures/Orc/orc.stl",
            "Miniatures/Ranger/ranger.stl",
            "Miniatures/wolf/wolf.stl",
            "Miniatures/wolf/wolf.jpg",
            "Miniatures/readme.txt",
            "Tools/Clip (2)/clip2.stl",
            "Tools/Storage/notes.txt",
            "Unsorted/stray/stray.stl",
            "Keychain/keychain.stl", // unticked: untouched
        ] {
            assert!(root.join(rel).is_file(), "{rel}");
        }
        assert!(!root.join("Miniatures/DnD").exists(), "the emptied grouping folder is removed");
        assert_eq!(result.removed_folders, 3); // Heroes, Monsters, DnD

        let log = fs::read_to_string(root.join(result.log.replace('\\', "/"))).unwrap();
        assert!(log.contains("Miniatures\\DnD\\Monsters\\Orc,Miniatures\\Orc,moved"), "{log}");
        assert!(log.contains("Miniatures\\wolf.jpg,Miniatures\\wolf\\wolf.jpg,moved"), "{log}");
        assert!(log.contains("Miniatures\\DnD,,removed: left empty"), "{log}");

        assert_eq!(model_tags(&conn, "Miniatures", "Orc"), vec!["dnd", "monsters", "rpg"]);
        assert_eq!(model_tags(&conn, "Tools", "Clip (2)"), vec!["storage"]);
        let orphans = crate::orphans::list_orphans(&conn, false).unwrap();
        assert_eq!(orphans.iter().map(|o| o.folder.as_str()).collect::<Vec<_>>(), vec!["DnD"], "kept for its notes");

        // The rescan afterwards finds everything where the catalog says, and only misfits the
        // tidy-up was told to leave.
        let report = scan::scan(&mut conn, root, |_| {}).unwrap();
        assert_eq!(report.missing, 0, "DnD was already marked missing");
        assert_eq!(crate::orphans::list_orphans(&conn, false).unwrap().len(), 1);
        let mut misfits: Vec<String> = catalog::list_misfits(&conn, false).unwrap().into_iter().map(|m| m.rel_path).collect();
        misfits.sort();
        assert_eq!(misfits, vec!["Keychain/keychain.stl", "Keychain/photos", "Tools/Storage"]);
        assert_eq!(model_tags(&conn, "Miniatures", "Orc"), vec!["dnd", "monsters", "rpg"]);
    }

    #[test]
    fn a_name_freed_by_another_move_is_used_and_rows_without_notes_go() {
        let (dir, mut conn) = store(&[
            ("Lib/Orc/Inner/x.stl", "solid x"), // Orc is a grouping folder the moves empty
            ("Lib/A/Orc/orc.stl", "solid o"),   // so this can be Lib/Orc
            ("Bench/bench.stl", "solid b"),     // a model at the top level
            ("Bench/extras/readme.txt", "r"),
            ("Unsorted/Spool/spool.gcode", "; g"),
        ]);
        let root = dir.path();
        let plan = plan(root, false).unwrap();
        let got: Vec<String> = plan.moves.iter().map(summary).collect();
        assert_eq!(
            got,
            vec!["Nested Lib/A/Orc -> Lib/Orc #a", "Nested Lib/Orc/Inner -> Lib/Inner #orc", "LibraryModel Bench -> Unsorted/Bench"],
        );
        let result = run(&mut conn, root, &plan.moves, |_, _, _| {}).unwrap();
        assert_eq!(result.moved, 3, "{result:?}");
        assert!(result.renamed.is_empty(), "{result:?}");
        assert!(root.join("Lib/Orc/orc.stl").is_file());
        assert!(root.join("Lib/Inner/x.stl").is_file());
        assert!(!root.join("Lib/A").exists());
        assert!(root.join("Unsorted/Bench/extras/readme.txt").is_file());

        // The old grouping rows had nothing worth keeping; Lib/Orc is a new row with its own tags.
        assert_eq!(model_tags(&conn, "Lib", "Orc"), vec!["a"]);
        assert!(crate::orphans::list_orphans(&conn, false).unwrap().is_empty());
        let report = scan::scan(&mut conn, root, |_| {}).unwrap();
        assert_eq!(report.missing, 0);
        assert!(catalog::list_misfits(&conn, false).unwrap().is_empty());
    }

    #[test]
    fn an_open_file_stops_only_its_own_move() {
        use std::os::windows::fs::OpenOptionsExt;
        let (dir, mut conn) = messy();
        let root = dir.path();
        let plan = plan(root, false).unwrap();
        // Like a slicer: open without sharing delete access.
        let _orc = fs::OpenOptions::new().read(true).share_mode(1).open(root.join("Miniatures/DnD/Monsters/Orc/orc.stl")).unwrap();
        // The photo moves second, so the model file has to go back.
        let _wolf = fs::OpenOptions::new().read(true).share_mode(1).open(root.join("Miniatures/wolf.jpg")).unwrap();
        let result = run(&mut conn, root, &plan.moves, |_, _, _| {}).unwrap();

        assert_eq!(result.moved, 4, "{result:?}");
        let failed: Vec<&str> = result.failed.iter().map(|f| f.from.as_str()).collect();
        assert_eq!(failed, vec!["Miniatures\\wolf.stl", "Miniatures\\DnD\\Monsters\\Orc"]);
        assert!(result.failed.iter().all(|f| f.error.contains("open in another program")), "{result:?}");
        // Nothing half-moved: the model file went back, the new folder is gone.
        assert!(root.join("Miniatures/wolf.stl").is_file());
        assert!(root.join("Miniatures/wolf.jpg").is_file());
        assert!(!root.join("Miniatures/wolf").exists());
        assert!(root.join("Miniatures/DnD/Monsters/Orc/orc.stl").is_file());
        assert!(root.join("Miniatures/Ranger/ranger.stl").is_file());
        let log = fs::read_to_string(root.join(result.log.replace('\\', "/"))).unwrap();
        assert!(log.contains("Miniatures\\wolf.stl,Miniatures\\wolf,not moved:"), "{log}");
    }

    #[test]
    fn moves_that_changed_since_the_plan_are_refused() {
        let (dir, mut conn) = messy();
        let root = dir.path();
        let mut plan = plan(root, false).unwrap();
        plan.moves[0].from = "Miniatures/../../elsewhere".into();
        plan.moves[1].folder = "a\\b".into();
        fs::remove_file(root.join("stray.stl")).unwrap();
        let result = run(&mut conn, root, &plan.moves, |_, _, _| {}).unwrap();
        assert_eq!(result.failed.len(), 3, "{result:?}");
        assert_eq!(result.moved, plan.moves.len() - 3);
        assert!(root.join("Miniatures/DnD/Heroes/Ranger/ranger.stl").is_file());
    }
}
