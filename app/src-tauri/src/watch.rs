// Watches the inbox folders while the app is open (docs/spec.md, "Inboxes") and emits
// "inbox-changed", debounced: a download or extraction fires many events, the frontend lists once.
//
// Also watches the store (docs/spec.md, "Keeping the catalog in step with the store") and asks for
// a rescan after 3 s of quiet. Changes in _Backup and _Trash, and Windows clutter files, are
// ignored. Watching an SMB share misses events, so the periodic rescan stays the safety net.

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

pub struct InboxWatcher {
    tx: Sender<()>,
    watcher: Mutex<Option<RecommendedWatcher>>,
}

impl InboxWatcher {
    pub fn new(app: AppHandle) -> Self {
        let (tx, rx) = channel::<()>();
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                // Wait for 400 ms of quiet before telling the frontend.
                while rx.recv_timeout(Duration::from_millis(400)).is_ok() {}
                let _ = app.emit("inbox-changed", ());
            }
        });
        Self { tx, watcher: Mutex::new(None) }
    }

    /// Replaces whatever was watched with these folders. A folder that can't be watched (e.g. it
    /// doesn't exist) is skipped; the inbox shows it as unreachable.
    pub fn watch(&self, dirs: &[String]) {
        let tx = self.tx.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if res.is_ok() {
                let _ = tx.send(());
            }
        });
        let mut watcher = match watcher {
            Ok(w) => w,
            Err(e) => {
                eprintln!("watch: can't create a watcher: {e}");
                return;
            }
        };
        for dir in dirs {
            if let Err(e) = watcher.watch(Path::new(dir), RecursiveMode::Recursive) {
                eprintln!("watch: can't watch {dir}: {e}");
            }
        }
        *self.watcher.lock().unwrap() = Some(watcher);
    }
}

pub struct StoreWatcher {
    tx: Sender<()>,
    watcher: Mutex<Option<(String, RecommendedWatcher)>>,
}

/// Whether a change at `path` can matter to the catalog.
fn relevant(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else { return true };
    let mut parts = rel.components();
    let first = parts.next().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).unwrap_or_default();
    if first == "_backup" || first == "_trash" {
        return false;
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    !crate::layout::is_ignored_file(&name) && !name.ends_with(".tmp")
}

impl StoreWatcher {
    /// `on_quiet` runs after 3 s without relevant changes, e.g. to request a scan.
    pub fn new(on_quiet: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = channel::<()>();
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                while rx.recv_timeout(Duration::from_secs(3)).is_ok() {}
                on_quiet();
            }
        });
        Self { tx, watcher: Mutex::new(None) }
    }

    /// Watches `root`, unless it already is. Returns false when it can't (e.g. the share is down);
    /// call again later.
    pub fn watch(&self, root: &str) -> bool {
        let mut current = self.watcher.lock().unwrap();
        if current.as_ref().map(|(r, _)| r == root).unwrap_or(false) {
            return true;
        }
        *current = None;
        let tx = self.tx.clone();
        let root_path = std::path::PathBuf::from(root);
        let filter_root = root_path.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res {
                if event.paths.is_empty() || event.paths.iter().any(|p| relevant(&filter_root, p)) {
                    let _ = tx.send(());
                }
            }
        });
        match watcher {
            Ok(mut w) => match w.watch(&root_path, RecursiveMode::Recursive) {
                Ok(()) => {
                    *current = Some((root.to_string(), w));
                    true
                }
                Err(e) => {
                    eprintln!("watch: can't watch the store {root}: {e}");
                    false
                }
            },
            Err(e) => {
                eprintln!("watch: can't create a store watcher: {e}");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::relevant;
    use std::path::Path;

    #[test]
    fn backup_trash_and_clutter_are_ignored() {
        let root = Path::new(r"\server\3d");
        assert!(relevant(root, &root.join(r"Tools\Clip\clip.stl")));
        assert!(!relevant(root, &root.join(r"_Backup\catalog-1.sqlite")));
        assert!(!relevant(root, &root.join(r"_trash\Tools\Clip")));
        assert!(!relevant(root, &root.join(r"Tools\Clip\desktop.ini")));
        assert!(!relevant(root, &root.join(r"_Backup")));
        assert!(relevant(root, &root.join(r"_Hidden\Secret\a.stl")));
    }
}
