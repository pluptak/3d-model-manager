// The settings file (docs/spec.md, "Settings"): plain JSON in the data folder, written atomically.

use crate::error::AppResult;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// The store root, usually a UNC path such as \\server\3d. None until first-run setup.
    pub store_root: Option<String>,
    /// Watched inbox folders, e.g. the Downloads folder.
    pub inboxes: Vec<String>,
    pub slicer_name: Option<String>,
    pub slicer_path: Option<String>,
    pub trash_days: u32,
    pub backups_kept: u32,
    pub rescan_minutes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            store_root: None,
            inboxes: Vec::new(),
            slicer_name: None,
            slicer_path: None,
            trash_days: 30,
            backups_kept: 5,
            rescan_minutes: 10,
        }
    }
}

/// A missing file is not an error: it means first run.
pub fn load(path: &Path) -> AppResult<Settings> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(e.into()),
    }
}

pub fn save(path: &Path, settings: &Settings) -> AppResult<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(settings)?)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let s = load(&dir.path().join("settings.json")).unwrap();
        assert_eq!(s, Settings::default());
        assert_eq!(s.trash_days, 30);
    }

    #[test]
    fn round_trips_and_fills_new_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut s = Settings::default();
        s.store_root = Some(r"\\server\3d".into());
        s.inboxes = vec![r"C:\Users\me\Downloads".into()];
        save(&path, &s).unwrap();
        assert_eq!(load(&path).unwrap(), s);

        // An older file without some fields still loads, with defaults for the rest.
        fs::write(&path, r#"{"storeRoot":"D:\\store"}"#).unwrap();
        let s = load(&path).unwrap();
        assert_eq!(s.store_root.as_deref(), Some(r"D:\store"));
        assert_eq!(s.backups_kept, 5);
    }
}
