// Drag-and-drop spike for 3D Model Manager (docs/spec.md, "Risks to prove early").
//
// The Rust side only lists the test folder, hands the page the drag icon's path, and appends
// every event the page reports to ../results.log, so a run can be read back after the window
// is closed. All the drag logic under test lives in src/App.tsx.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::{fs, io::Write, path::PathBuf};

fn spike_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri has a parent")
        .to_path_buf()
}

#[derive(Serialize)]
struct Entry {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
}

#[tauri::command]
fn test_folder() -> String {
    spike_dir().join("test-files").to_string_lossy().into_owned()
}

#[tauri::command]
fn drag_icon() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("icons")
        .join("128x128.png")
        .to_string_lossy()
        .into_owned()
}

#[tauri::command]
fn list_dir(path: String) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    for item in fs::read_dir(&path).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let meta = item.metadata().map_err(|e| e.to_string())?;
        out.push(Entry {
            name: item.file_name().to_string_lossy().into_owned(),
            path: item.path().to_string_lossy().into_owned(),
            is_dir: meta.is_dir(),
            size: meta.len(),
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

#[tauri::command]
fn append_log(line: String) -> Result<(), String> {
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(spike_dir().join("results.log"))
        .map_err(|e| e.to_string())?;
    writeln!(f, "{line}").map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_drag::init())
        .invoke_handler(tauri::generate_handler![test_folder, drag_icon, list_dir, append_log])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
