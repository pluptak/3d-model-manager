// The store's layout rules and the file-type table (docs/spec.md, "On-disk layout" and "File types").
// Everything that decides what a folder or file *is* lives here, so the scanner, filing and the
// tidy-up agree.

use serde::Serialize;
use std::fs;
use std::io;
use std::path::Path;

pub const HIDDEN_LIBRARY: &str = "_Hidden";
pub const UNSORTED_LIBRARY: &str = "Unsorted";
pub const TRASH_DIR: &str = "_Trash";
pub const BACKUP_DIR: &str = "_Backup";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    Mesh,
    Gcode,
    Cad,
    Source,
    Image,
    Other,
}

impl FileKind {
    /// 3D files make a folder a model and an inbox entry an item; images and the rest are attachments.
    pub fn is_3d(self) -> bool {
        matches!(self, FileKind::Mesh | FileKind::Gcode | FileKind::Cad | FileKind::Source)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            FileKind::Mesh => "mesh",
            FileKind::Gcode => "gcode",
            FileKind::Cad => "cad",
            FileKind::Source => "source",
            FileKind::Image => "image",
            FileKind::Other => "other",
        }
    }
}

pub fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub fn kind_of(name: &str) -> FileKind {
    match extension(name).as_str() {
        "stl" | "obj" | "3mf" => FileKind::Mesh,
        "gcode" => FileKind::Gcode,
        "step" | "stp" | "f3d" => FileKind::Cad,
        "blend" | "scad" => FileKind::Source,
        "jpg" | "jpeg" | "png" | "webp" => FileKind::Image,
        _ => FileKind::Other,
    }
}

/// Files the scanner never records: Windows and macOS folder clutter.
pub fn is_ignored_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(lower.as_str(), "desktop.ini" | "thumbs.db" | ".ds_store")
}

/// A top-level folder in the store is a library, unless it is reserved (starts with `_`).
/// `_Hidden` is the one reserved folder that is a library.
pub fn is_library_dir(name: &str) -> bool {
    !name.starts_with('_') || is_hidden_library(name)
}

pub fn is_hidden_library(name: &str) -> bool {
    name.eq_ignore_ascii_case(HIDDEN_LIBRARY)
}

/// Usual names for the folder a download keeps a model's own files in (docs/spec.md, "Tidying up the
/// existing store", inner folders).
const INNER_FOLDER_NAMES: &[&str] = &[
    "files", "stl", "stls", "stl files", "3mf", "obj", "step", "models", "model", "parts", "print files", "printfiles",
    "gcode", "g-code", "supported", "unsupported", "presupported", "pre-supported", "pre supported", "lychee", "chitubox",
];

/// An inner folder belongs to the folder it's in and is never a model of its own: one with the same
/// name as its parent (a download's wrapper, `Goblin\Goblin\`), or one with a usual name for a
/// model's files (`Goblin\files\`, `Goblin\Supported\`).
pub fn is_inner_folder(name: &str, parent: &str) -> bool {
    let n = name.trim().to_lowercase();
    n == parent.trim().to_lowercase() || INNER_FOLDER_NAMES.contains(&n.as_str())
}

/// Whether a file at `rel` (relative to a model folder named `model`, '/'-separated) counts as
/// directly in the model: in the folder itself, or only inside inner folders.
pub fn counts_as_direct(model: &str, rel: &str) -> bool {
    let mut parent = model;
    let mut dirs: Vec<&str> = rel.split('/').collect();
    dirs.pop(); // the file's own name
    for dir in dirs {
        if !is_inner_folder(dir, parent) {
            return false;
        }
        parent = dir;
    }
    true
}

/// True when the folder holds nothing but Windows clutter and folders that are empty the same way.
pub fn is_empty_tree(dir: &Path) -> bool {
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
            Ok(ft) if ft.is_file() && is_ignored_file(&name) => {}
            _ => return false,
        }
    }
    true
}

/// Removes an empty tree bottom-up. Only clutter files are deleted, and folders go with
/// remove_dir, which refuses one that isn't empty. Returns how many folders went.
pub fn remove_empty_tree(dir: &Path) -> io::Result<usize> {
    let mut removed = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        if ft.is_dir() {
            removed += remove_empty_tree(&entry.path())?;
        } else if ft.is_file() && is_ignored_file(&entry.file_name().to_string_lossy()) {
            fs::remove_file(entry.path())?;
        } else {
            return Err(io::Error::other("not empty"));
        }
    }
    fs::remove_dir(dir)?;
    Ok(removed + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_follow_the_file_type_table() {
        assert_eq!(kind_of("Goblin.STL"), FileKind::Mesh);
        assert_eq!(kind_of("a.obj"), FileKind::Mesh);
        assert_eq!(kind_of("plate.3mf"), FileKind::Mesh);
        assert_eq!(kind_of("benchy_0.2mm.gcode"), FileKind::Gcode);
        assert_eq!(kind_of("part.STEP"), FileKind::Cad);
        assert_eq!(kind_of("part.stp"), FileKind::Cad);
        assert_eq!(kind_of("design.f3d"), FileKind::Cad);
        assert_eq!(kind_of("scene.blend"), FileKind::Source);
        assert_eq!(kind_of("box.scad"), FileKind::Source);
        assert_eq!(kind_of("photo.JPEG"), FileKind::Image);
        assert_eq!(kind_of("readme.txt"), FileKind::Other);
        assert_eq!(kind_of(".stl"), FileKind::Other);
        assert_eq!(kind_of("noext"), FileKind::Other);
        assert!(FileKind::Gcode.is_3d());
        assert!(!FileKind::Image.is_3d());
    }

    #[test]
    fn reserved_folders_are_not_libraries_except_hidden() {
        assert!(is_library_dir("Miniatures"));
        assert!(is_library_dir("_Hidden"));
        assert!(is_library_dir("_hidden"));
        assert!(!is_library_dir("_Trash"));
        assert!(!is_library_dir("_Backup"));
        assert!(!is_library_dir("_anything"));
    }

    #[test]
    fn inner_folders_belong_to_the_model() {
        assert!(counts_as_direct("Goblin", "goblin.stl"));
        assert!(counts_as_direct("Goblin", "files/goblin.stl"));
        assert!(counts_as_direct("Goblin", "Supported/goblin.stl"));
        assert!(counts_as_direct("Goblin", "STL/Supported/goblin.stl"));
        assert!(counts_as_direct("Goblin", "goblin/goblin.stl"), "a wrapper with the same name");
        assert!(!counts_as_direct("DnD", "Monsters/Orc/orc.stl"));
        assert!(!counts_as_direct("Goblin", "v2/goblin.stl"));
        assert!(!counts_as_direct("Goblin", "files/v2/goblin.stl"));
    }
}
