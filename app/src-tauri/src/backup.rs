// Catalog backups (docs/spec.md, "The catalog").
//
// The catalog is the only home of tags, notes and the rest, so it is copied to the store's _Backup
// folder when the app closes (and on demand), keeping the newest `backups_kept`. A backup is made
// with SQLite's backup API into a local temp file (SQLite on a network share is unreliable), then
// copied to the share under a temporary name and renamed into place.
//
// Restoring copies a backup's pages into the live connection, then upgrades its schema if it is
// older. A catalog that has models is first saved as a "before-restore" backup.

use crate::error::{msg, AppResult};
use crate::layout::BACKUP_DIR;
use rusqlite::{backup::Backup, Connection};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

const PREFIX: &str = "catalog-";
const BEFORE_RESTORE: &str = "catalog-before-restore-";
const BEFORE_RESTORE_KEPT: usize = 2;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub name: String,
    pub size: u64,
    /// Seconds since the epoch.
    pub modified: i64,
}

/// Days since 1970-01-01 → (year, month, day); Howard Hinnant's civil_from_days.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// "20261128-143005Z": sorts by time, and is safe in a file name.
pub fn utc_stamp(secs: i64) -> String {
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}Z", t / 3600, t % 3600 / 60, t % 60)
}

fn is_backup_name(name: &str) -> bool {
    name.starts_with(PREFIX) && name.ends_with(".sqlite") && !name.contains(['/', '\\']) && !name.contains("..")
}

pub fn list_backups(root: &Path) -> AppResult<Vec<BackupInfo>> {
    let dir = root.join(BACKUP_DIR);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_backup_name(&name) {
            continue;
        }
        let meta = entry.metadata()?;
        let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
        out.push(BackupInfo { name, size: meta.len(), modified });
    }
    out.sort_by(|a, b| b.name.cmp(&a.name).then(b.modified.cmp(&a.modified)));
    Ok(out)
}

/// Keeps the newest `keep` ordinary backups and the newest two before-restore ones.
fn prune(root: &Path, keep: usize) -> AppResult<()> {
    let all = list_backups(root)?;
    let (before, ordinary): (Vec<_>, Vec<_>) = all.into_iter().partition(|b| b.name.starts_with(BEFORE_RESTORE));
    for b in ordinary.iter().skip(keep.max(1)).chain(before.iter().skip(BEFORE_RESTORE_KEPT)) {
        let _ = fs::remove_file(root.join(BACKUP_DIR).join(&b.name));
    }
    Ok(())
}

fn copy_db(from: &Connection, to: &mut Connection) -> AppResult<()> {
    Backup::new(from, to)?.run_to_completion(512, Duration::ZERO, None)?;
    Ok(())
}

fn write_named(conn: &Connection, root: &Path, name: &str) -> AppResult<PathBuf> {
    if !root.is_dir() {
        return Err(msg("Store unavailable: can't write a catalog backup"));
    }
    let dir = root.join(BACKUP_DIR);
    fs::create_dir_all(&dir)?;
    let local = crate::paths::cache_dir().join("catalog-backup.tmp");
    fs::create_dir_all(local.parent().unwrap())?;
    let _ = fs::remove_file(&local);
    copy_db(conn, &mut Connection::open(&local)?)?;
    let target = dir.join(name);
    let tmp = dir.join(format!("{name}.tmp"));
    fs::copy(&local, &tmp)?;
    fs::rename(&tmp, &target)?;
    let _ = fs::remove_file(&local);
    Ok(target)
}

/// Writes a backup to _Backup and prunes old ones. Returns its path.
pub fn write_backup(conn: &Connection, root: &Path, keep: usize) -> AppResult<PathBuf> {
    let now = crate::catalog::now_secs();
    let path = write_named(conn, root, &format!("{PREFIX}{}.sqlite", utc_stamp(now)))?;
    prune(root, keep)?;
    Ok(path)
}

/// Replaces the live catalog with a backup, saving the current one first if it has any models.
pub fn restore(conn: &mut Connection, root: &Path, name: &str) -> AppResult<()> {
    if !is_backup_name(name) {
        return Err(msg("That isn't a catalog backup"));
    }
    let source = root.join(BACKUP_DIR).join(name);
    if !source.is_file() {
        return Err(msg(format!("{name} isn't in the store's _Backup folder")));
    }
    let models: i64 = conn.query_row("SELECT COUNT(*) FROM models", [], |r| r.get(0))?;
    if models > 0 {
        write_named(conn, root, &format!("{BEFORE_RESTORE}{}.sqlite", utc_stamp(crate::catalog::now_secs())))?;
    }
    let local = crate::paths::cache_dir().join("catalog-restore.tmp");
    fs::create_dir_all(local.parent().unwrap())?;
    fs::copy(&source, &local)?;
    {
        let src = Connection::open(&local)?;
        copy_db(&src, conn)?;
    }
    let _ = fs::remove_file(&local);
    crate::catalog::migrate(conn)?;
    prune(root, usize::MAX)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    #[test]
    fn stamps_are_utc_and_sortable() {
        assert_eq!(utc_stamp(0), "19700101-000000Z");
        assert_eq!(utc_stamp(951_782_400), "20000229-000000Z"); // leap day
        assert_eq!(utc_stamp(1_795_876_205), "20261128-143005Z");
    }

    #[test]
    fn backups_are_written_pruned_and_restored() {
        let store = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        // Use a throwaway cache folder for the local temp copies.
        std::env::set_var("MM_DATA_DIR", cache.path());
        let root = store.path();
        fs::create_dir_all(root.join("Tools/Clip")).unwrap();
        fs::write(root.join("Tools/Clip/clip.stl"), "solid c").unwrap();
        let mut conn = catalog::open_in_memory().unwrap();
        crate::scan::scan(&mut conn, root, |_| {}).unwrap();
        let clip: i64 = conn.query_row("SELECT id FROM models", [], |r| r.get(0)).unwrap();
        catalog::set_tags(&mut conn, clip, &["original".into()]).unwrap();

        let first = write_backup(&conn, root, 2).unwrap();
        assert!(first.is_file());
        // Two more with distinct names; only the newest two ordinary backups stay.
        for i in 0..2 {
            fs::copy(&first, root.join(BACKUP_DIR).join(format!("catalog-2099010{i}-000000Z.sqlite"))).unwrap();
        }
        prune(root, 2).unwrap();
        let names: Vec<String> = list_backups(root).unwrap().into_iter().map(|b| b.name).collect();
        assert_eq!(names, vec!["catalog-20990101-000000Z.sqlite", "catalog-20990100-000000Z.sqlite"]);

        // Change a tag, then restore: the backup's tag comes back, and the changed catalog was saved first.
        catalog::set_tags(&mut conn, clip, &["changed".into()]).unwrap();
        restore(&mut conn, root, "catalog-20990101-000000Z.sqlite").unwrap();
        let tag: String = conn.query_row("SELECT tag FROM tags WHERE model_id = ?1", [clip], |r| r.get(0)).unwrap();
        assert_eq!(tag, "original");
        assert!(list_backups(root).unwrap().iter().any(|b| b.name.starts_with(BEFORE_RESTORE)));

        assert!(restore(&mut conn, root, "../settings.json").is_err());
    }
}
