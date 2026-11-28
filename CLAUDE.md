# CLAUDE.md

Guidance for Claude Code in this repository.

## What this is

3D Model Manager: a Windows desktop app (Tauri 2 + React + TypeScript, Rust backend) that files 3D models
from watched inboxes (Downloads) into a store on a server share, laid out as `Library\Model\`, and lets
you browse, search and preview them. One user, one PC.

`docs/spec.md` is the design and the source of truth for behaviour. Read the section for the area you
change (`grep -n "^##" docs/spec.md`). When a change alters behaviour, update the spec in the same commit.

```
app/                 the app
  src/               React frontend: api.ts (typed commands), store.ts (zustand), components/
  src-tauri/src/     Rust: commands.rs, catalog.rs (SQLite), scan.rs, orphans.rs, backup.rs, watch.rs,
                     tidy.rs, ops.rs, filing.rs, layout.rs, settings.rs, paths.rs
  scripts/           dev store generator, dev launcher, DevTools UI check
spikes/              throwaway proofs (spikes/drag-drop); findings live in the spec
docs/                spec.md, backlog.md
```

## Commands

From the repo root; every form works in PowerShell. Rust is in `~/.cargo/bin` (the dev launcher adds it to PATH).

```
npm --prefix app install
npm --prefix app run dev-store -- --fresh      # app/dev-data: a generated store, inbox and settings
npm --prefix app run app                       # tauri dev against app/dev-data, DevTools on port 9223
npm --prefix app run ui-check -- <shots-dir>   # drives the running app, checks, screenshots
node app/scripts/ui-first-run.mjs <shots-dir>  # first-run setup and the tidy-up offer
                                               # (start from dev-store -- --fresh --no-settings)
node app/scripts/ui-first-run.mjs <shots-dir> --expect-restore  # after ui-check and a normal close: delete
                                               # app/dev-data/appdata, relaunch; setup offers the backup
npm --prefix app run typecheck
cargo test --manifest-path app/src-tauri/Cargo.toml
npm --prefix app run tauri build               # the app and its installer (target/release/bundle/nsis)
npm --prefix app run demo-store -- --drive Z:  # the README screenshots' store; see scripts/readme-shots.mjs
```

CI (`.github/workflows/ci.yml`, every PR and push to main) builds the frontend, runs `cargo test` and builds
the installer. A `v<version>` tag matching `tauri.conf.json` runs `release.yml`: a draft GitHub release
with the installer. The version lives in `tauri.conf.json`, `package.json` and `Cargo.toml`; keep them equal.

## Never touch the real store or catalog in development

`npm --prefix app run app` sets `MM_DATA_DIR` to `app/dev-data/appdata`, so the catalog, settings and cache
are throwaway and the store is the generated `app/dev-data/store`; `MM_RECYCLE_DIR` sends recycled files to
`app/dev-data/recycle` instead of the real Recycle Bin. Never point a dev run at the user's
real share, and never run moves, the tidy-up or deletes against it without the user saying so.

## Verification

`tsc` and `cargo test` passing is not evidence the app works. After a UI or command change, run the app and
`ui-check` (it drives the real WebView2 over DevTools and saves screenshots; look at them). Extend
`ui-check.mjs` when you add a feature. OS-level drags (Explorer in, drag out) can't be scripted: give the
user concrete steps.

## Rules that span files

- **Model identity is the catalog row id, never the path.** A vanished folder keeps its row (present = 0)
  and its metadata until re-matched or dropped.
- **The scanner marks models missing only after a complete walk.** A share that drops mid-scan errors out
  first, so it never orphans the catalog (`scan::tests::unreachable_store_changes_nothing`).
- **Only 3D files are hashed**, and only when size or modified time changed.
- **The hidden library is filtered in SQL.** Every catalog query that lists models, tags or misfits takes
  `include_hidden`; the frontend's `showHidden` is in-memory only and off at launch.
- **`layout.rs` is the only place that decides** what a file kind is, which folders are reserved
  (`_`-prefixed; `_Hidden` is the one reserved folder that is a library), and which are inner folders
  (`is_inner_folder`, `counts_as_direct`: `files\`, `Supported\`, a same-named wrapper). Inner folders decide
  what is a model for both the scanner's misfits and the tidy-up, so the two agree; never which files the
  viewer or the slicer gets.
- **Drag and drop** (spec, "Drag and drop"): Explorer drops through Tauri's native drop, hit-tested with
  `elementFromPoint` after dividing by `devicePixelRatio`; drags inside the app use pointer events, never
  HTML5 drag and drop (broken with the native drop on), with their move and release listeners on the
  window; drag-out via our own `drag_out` (`dragout.rs`). Ignore native drop events while the app's own
  drag-out is in progress, and never file a file that is already in the store.
- **Drag-out never canonicalizes a path and never panics** (`dragout.rs`): the store is usually on a share,
  and `\\?\UNC\…` (what `canonicalize` makes of `\\server\share`) is a path the shell refuses. A panic there
  is on the main thread and closes the app, which is why `tauri-plugin-drag` was replaced.
- **Inbox parts** (a folder or file inside a folder item, `inboxParts.ts`) are paths the window builds.
  The backend accepts a path from the window only through `inbox::containing_inbox` (inside an inbox
  folder, no `..`): `inside_inbox` for recycling and previews, `inbox_item` (direct children) for Ignore.
  Filing or recycling a part prunes the folders it emptied (`inbox::prune_emptied`), never the inbox folder.
- **Moves from outside the store** copy, verify by hash, then delete the source; **moves inside the store**
  are renames. Filing writes only new files (`create_new`) and rolls back exactly what it created on any
  failure (`filing.rs`; its tests hold this).
- Settings and the catalog are written atomically (temp file + rename, SQLite WAL).
- **Thumbnails are cached by a key that doesn't see rendering code.** When you change how `src/preview/`
  renders, bump `THUMB_VERSION` in `preview.rs`, or old thumbnails keep showing.
- **A text field in the panel saves from a ref, by model id** (`useAutosave` in `ModelPanel.tsx`): debounced,
  on blur and on unmount. Store actions that finish after an `await` must check the panel still shows the
  same model before touching `detail`.
- **Free WebGL contexts** (`forceContextLoss`) when a viewer closes; Chromium keeps ~16 and drops the oldest.
- **Store operations are single folder renames** (`ops.rs`): rename on disk, then update the catalog, and undo
  the rename if the update fails. A trashed model keeps its row (`present = 0`, `trash_path` set); nothing
  may revive or orphan it. Operations add their model to `filed_during_scan` so a concurrent scan keeps it.
- **A merge or a split (`merge.rs`) are the store operations that move files, not a folder**: per-file renames
  with a journal, undone in reverse on any failure, including a failed catalog transaction. Duplicates are
  deleted and emptied folders removed only after the catalog commit. A split of every file is refused: the
  window does that as a move or a merge.
- **Fetching from a source page (`source.rs`) sends only the URL**, names the app in the user agent, and
  never works around a site that refuses it (no browser imitation, no TLS tricks). It saves nothing: the
  review dialog does, through the usual commands.
- **Scans go through `request_scan`** (`commands.rs`): a request while one runs sets `scan_again` and the
  running loop goes round once more. Never start a second scan thread. The store watcher is armed only after
  a successful scan, and ignores `_Backup`, `_Trash` and `.tmp` so the app's own writes don't trigger scans.
- **Re-matching keeps the old row** (`orphans.rs`): the new folder's row is merged into the missing one
  (`merge_into`) and deleted, so the id, tags and notes survive. Auto-reattach needs exactly one missing model
  with an identical, non-empty 3D hash set; anything less goes to Orphaned for a person.
- **Backups are never written in place on the share** (`backup.rs`): SQLite backup API into the local cache,
  copy to `_Backup` as `.tmp`, then rename. A restore saves the current catalog first, copies the pages into
  the live connection and re-runs `catalog::migrate`, so an old backup comes up to the current schema.
- **Commands that touch the store are `async`** so they run off the UI thread; a hanging share must never
  freeze the window. A new command that reads or writes the store follows suit.
- **The tidy-up (`tidy.rs`) plans from disk, never the catalog, and re-validates every move it gets back**
  from the window. It writes its `_Backup` log before moving anything, and deletes nothing but Windows clutter
  files and empty folders (`remove_dir`, which refuses anything with content). `run_tidy` holds the scan flag
  for the whole run, so watcher and timer requests wait, then rescans. Its catalog update drops or marks
  missing the gone grouping rows *before* indexing new models, and inserts a fresh row for each, so a reused
  folder name never revives an old row's metadata. `tidy::tests` hold all of this.
- **`observeVisible` (`preview/thumbs.ts`) uses the tile's scroll container as the observer root.** With the
  viewport as root, the grid clips its children first and the 300 px margin does nothing, so tiles below the
  fold never asked for a thumbnail until scrolled onto the screen. A new scrolling list of thumbnails must be
  added to its `closest(...)` selector.

## Docs

- Planned work lives in `docs/backlog.md`. Delete an item when it's done; don't mark it done.
- The spec describes the design as it is now: no dated change logs.
