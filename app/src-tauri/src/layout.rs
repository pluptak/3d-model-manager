// The store's layout rules and the file-type table (docs/spec.md, "On-disk layout" and "File types").
// Everything that decides what a folder or file *is* lives here, so the scanner, filing and the
// tidy-up agree.

use serde::Serialize;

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
}
