# Backlog

The v1 milestones still to build, in order (docs/spec.md, "v1 and later"). Each ends with the app
running against the dev store and `ui-check` extended to cover it. Delete a milestone when it's done.

## Milestone 2: inbox and filing

- Inbox scan of each inbox folder's direct children: 3D files, folders with 3D files, zips with 3D files
  (listed from inside, in memory). Skip partial downloads and files whose size is still changing.
- Inbox view: newest first, thumbnail placeholder, name, type, size, date; zips and folders expand.
- Recycle (Windows Recycle Bin, `trash` crate) and Ignore (remembered by path + hash; listed in settings).
- Filing by pointer drag onto a library (new model) or a model tile (add to it), and by Explorer drop
  (native drop, hit-tested). One model per item; zip extraction with the wrapper-folder rule; name
  sanitising; the name-clash prompt with "do this for the remaining clashes"; per-file collisions.
- Moves: copy → verify hash → delete source; zips to the Recycle Bin; failures roll back the partial copy.
- Watch inbox folders while the app is open (`notify`).

## Milestone 3: previews

- Thumbnail pipeline in the frontend: three.js offscreen renders of the largest mesh, photo resize, 3MF
  embedded thumbnail, G-code/`.f3d`/`.blend` embedded thumbnails; cached by content hash in the cache dir.
- Cover order and pinning.
- 3D viewer in the model panel: STL/OBJ/3MF, all parts side by side, bounding box in mm, OBJ unit override.
- G-code info parser (first and last 1 MB; per-slicer key table).

## Milestone 4: store operations

- Libraries: create, rename, delete (empty only).
- Models: rename, move between libraries (drag tile onto a library), Hide, delete to `_Trash`.
- Trash view: restore (clash prompt), empty now, auto-empty after `trashDays` on launch.
- Open in slicer, drag out (handle and hand-off at the window edge), ignoring the app's own drags coming back in.

## Milestone 5: keeping in step

- Store watcher plus periodic rescan every `rescanMinutes`.
- Re-matching renamed or moved folders by 3D-file hash set; the Orphaned list (reattach / drop).
- Catalog backup to `_Backup` on close (keep `backupsKept`), restore from backup in settings and on first run.
- "Store unavailable" state with Retry; filing disabled while unreachable.

## Milestone 6: tidy-up

- Rule-based proposals (spec, "Tidying up the existing store"), the before → after review with checkboxes,
  running the moves as renames, tags from in-between folders, the CSV move log in `_Backup`.
