# Backlog

The v1 milestones still to build, in order (docs/spec.md, "v1 and later"). Each ends with the app
running against the dev store and `ui-check` extended to cover it. Delete a milestone when it's done.

## Milestone 5: keeping in step

- Store watcher plus periodic rescan every `rescanMinutes`.
- Re-matching renamed or moved folders by 3D-file hash set; the Orphaned list (reattach / drop). Trashed
  models (`trash_path` set) are neither missing nor orphans.
- Catalog backup to `_Backup` on close (keep `backupsKept`), restore from backup in settings and on first run.
- "Store unavailable" state with Retry; filing disabled while unreachable.

## Milestone 6: tidy-up

- Rule-based proposals (spec, "Tidying up the existing store"), the before → after review with checkboxes,
  running the moves as renames, tags from in-between folders, the CSV move log in `_Backup`.
