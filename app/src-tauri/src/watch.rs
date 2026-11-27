// Watches the inbox folders while the app is open (docs/spec.md, "Inboxes") and emits
// "inbox-changed", debounced: a download or extraction fires many events, the frontend lists once.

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
