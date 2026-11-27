// Sending files to the Windows Recycle Bin (Recycle in the inbox, and zips after filing).
//
// MM_RECYCLE_DIR redirects it to a plain folder, so development runs (scripts/dev.mjs) never fill
// the person's real Recycle Bin with test files.

use crate::filing::next_free_file;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub fn recycle(path: &Path) -> io::Result<()> {
    if let Some(dir) = std::env::var_os("MM_RECYCLE_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir)?;
        let mut dest = dir.join(path.file_name().unwrap_or_default());
        if dest.exists() {
            dest = next_free_file(&dest);
        }
        return fs::rename(path, dest);
    }
    trash::delete(path).map_err(|e| io::Error::other(e.to_string()))
}
