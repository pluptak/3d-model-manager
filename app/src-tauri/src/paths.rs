// Where the app keeps its own files (docs/spec.md, "The catalog").
//
// The catalog and settings live in %APPDATA%\3d-model-manager, the thumbnail cache in
// %LOCALAPPDATA%\3d-model-manager. MM_DATA_DIR overrides both, so development runs
// (scripts/dev.mjs) use a throwaway folder and never touch the real catalog.

use std::path::PathBuf;

const APP_DIR: &str = "3d-model-manager";

fn override_dir() -> Option<PathBuf> {
    std::env::var_os("MM_DATA_DIR").map(PathBuf::from)
}

pub fn data_dir() -> PathBuf {
    override_dir().unwrap_or_else(|| {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(APP_DIR)
    })
}

pub fn cache_dir() -> PathBuf {
    match override_dir() {
        Some(dir) => dir.join("cache"),
        None => std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(APP_DIR),
    }
}

pub fn settings_file() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn catalog_file() -> PathBuf {
    data_dir().join("catalog.sqlite")
}
