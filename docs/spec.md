# 3D Model Manager — specification

A Windows desktop app for one person on one PC that gets 3D files out of Downloads and into a tidy store on a
server share, and lets you find, preview and open any model without starting a slicer.

Everything here was decided in a design interview. Items marked *(default)* were chosen without asking:
change them freely.

## Goals and non-goals

Goals:

- File a downloaded model into the store in one drag.
- Browse, search and preview the whole store, including 3D previews, without opening a slicer.
- Keep the store a plain folder tree that still makes sense in Explorer.
- Tidy the existing, messy store into that tree once.

Not goals:

- Several users or several PCs. There is no sync and no sharing of the catalog.
- Secrecy. The hidden library keeps models out of the way; it does not protect them.
- Slicing, toolpath previews or printer control.
- Previews inside Explorer (a shell thumbnail handler).
- Rendering STEP files.

## Vocabulary

| Term | Meaning |
|---|---|
| **Store** | One root folder on the server share (a UNC path, e.g. `\\server\3d`). It holds the libraries. |
| **Library** | A top-level folder in the store. Libraries are flat: there are no sub-libraries. |
| **Model** | A folder directly inside a library. The unit of everything: filing, tags, notes, thumbnails, delete. |
| **Hidden library** | The one built-in library that doesn't appear in the app unless "Show hidden" is on. |
| **Inbox** | A watched folder outside the store, such as Downloads, whose items wait to be filed. |
| **Inbox item** | Something directly inside an inbox folder that is, or contains, a 3D file. |
| **Filing** | Moving an inbox item into the store, where it becomes a model or joins one. |
| **Catalog** | The app's local SQLite database: an index of the store, plus the metadata that lives only there. |
| **3D file** | A file with one of the extensions in the table below. Images, PDFs and text files are attachments, not 3D files. |

## File types

| Extension | Kind | Thumbnail | 3D viewer | Extra |
|---|---|---|---|---|
| `.stl` | mesh | rendered | yes | |
| `.obj` | mesh | rendered | yes | assumed to be in mm; you can set cm, m or inch per file |
| `.3mf` | mesh / slicer project | embedded thumbnail, else rendered | yes | uses the unit the file declares |
| `.gcode` | print file | the slicer's embedded thumbnail | no | print time, filament, layer height, printer, material |
| `.step`, `.stp` | CAD | file-type icon | no | |
| `.f3d` | CAD (Fusion) | the PNG preview inside it, else icon | no | an `.f3d` is a zip; the preview sits in a `Previews` folder |
| `.blend` | source (Blender) | embedded thumbnail where present, else icon | no | |
| `.scad` | source (OpenSCAD) | file-type icon | no | |
| anything else in a model folder | attachment | photos can be the model's cover | no | |

Only 3D files make something an inbox item or a model. A folder holding nothing but photos is neither.

## On-disk layout

```
\\server\3d\                      the store
├─ Miniatures\                    a library
│  ├─ Goblin\                     a model
│  │  ├─ goblin_body.stl
│  │  ├─ goblin_base.stl
│  │  ├─ goblin.3mf
│  │  ├─ goblin_0.2mm_PLA.gcode
│  │  ├─ supported\               subfolders belong to the model
│  │  └─ photo.jpg
│  └─ Benchy\
├─ Tools\
├─ Unsorted\                      an ordinary library; the tidy-up's catch-all
├─ _Hidden\                       the hidden library
├─ _Trash\                        deleted models (not a library)
└─ _Backup\                       catalog backups and tidy-up logs (not a library)
```

- Folders whose names start with `_` are reserved. Only `_Hidden` is a library. *(default names)*
- Everything inside a model folder belongs to that model, subfolders included.
- A file directly inside a library, or directly in the store root, doesn't fit the layout. The app flags it,
  and the tidy-up proposes a model folder for it.
- The app writes nothing else to the store. There are no sidecar files in model folders: metadata lives in
  the catalog.

## The catalog

- A local SQLite database at `%APPDATA%\3d-model-manager\catalog.sqlite`. Thumbnails are cached in
  `%LOCALAPPDATA%\3d-model-manager\thumbs\`, keyed by content hash. *(default)*
- **The index**, rebuildable from the store at any time: libraries, models with their paths, and files with
  path, size, modified time and hash.
- **The metadata**, which exists only in the catalog, so the catalog is its source of truth: tags, notes,
  source URL, designer, the pinned cover, OBJ unit overrides, collections (later), the inbox's ignore list,
  and source URLs
  waiting for confirmation (later).
- **Backup.** When the app closes (if the store is reachable), it copies the catalog to
  `_Backup\catalog-YYYYMMDD-HHMMSSZ.sqlite` (UTC) and keeps the last 5 copies. *(default)* Settings lists the
  backups, with "Back up now" and a Restore button on each. The copy is made with SQLite's backup API into the
  local cache, then copied to the share as a `.tmp` file and renamed, so `_Backup` never holds half a backup.
- **Restore** replaces the catalog with the backup and rescans the store. It first saves the catalog it
  replaces as `catalog-before-restore-….sqlite` (unless it holds no models), and keeps the last 2 of those
  apart from the ordinary backups. It isn't allowed while a scan is running.
- **First run** on a store whose `_Backup` already has backups (another PC, a reinstall) asks "This store has
  catalog backups": Restore brings back the newest ordinary backup before the first scan; "Start empty"
  scans the files into an empty catalog.
- **Identity.** A model is a catalog id, never a path. Its path is only where it was last seen.

### Keeping the catalog in step with the store

- On launch, the app rescans the whole store: a directory listing compared by size and modified time, with
  only changed files re-hashed. The store is under 50 GB, so even the first full hash takes minutes.
- While the app is open, a filesystem watcher on the store picks up changes, and a full rescan runs every
  10 minutes as a safety net, because watchers on SMB shares miss events. *(default interval)*
- **The watcher** is armed after each successful scan, so a store that comes back gets it again. It ignores
  `_Backup`, `_Trash`, Windows clutter and `.tmp` files (the app's own writes), and asks for a rescan once
  changes have been quiet for 3 seconds.
- **The periodic rescan** counts from the start of the last scan, whatever started it, so a watcher rescan
  resets the clock.
- **One scan at a time.** A scan asked for while one runs (the watcher, the timer, Rescan) runs once more
  when it ends, however many asked; it never runs two at once or drops the request.
- Hashes are BLAKE3 of the file content. *(default)*

### Renames and moves done in Explorer

On a rescan, a model whose folder is gone is *missing*, and a folder with no catalog entry is *new*.

1. A new folder whose set of 3D-file hashes equals a missing model's set is that model. It is reattached
   automatically: it keeps its id, tags and notes, and its path and library are updated. Only when exactly
   one missing model has that set: two missing models with the same files are left to a person.
2. A new folder holding at least half of a missing model's 3D files *(default threshold)* is listed under
   **Orphaned** with the suggested match. One click reattaches it.
3. A missing model with no match goes to Orphaned. You reattach it to a model you pick ("Reattach to…",
   searchable), or forget it, which drops its metadata.
4. A new folder with no match becomes a new model with no metadata.

**Reattaching** merges the folder's model into the orphan: the orphan keeps its id and takes the folder's
place, files and library; tags and OBJ units are combined; notes, source and designer are taken from the
folder's model only where the orphan's are empty; the orphan's pinned cover stays if that file is in the
folder. The folder's own row is then deleted.

**Orphaned** is in the sidebar under Store, with a count, only while there are orphans. Each shows its tags,
whether it had notes, and how long it has been gone. Hidden models' orphans show only with "Show hidden". A
model in the trash is neither missing nor an orphan.

A rename or move done in the app never goes through these steps: the app updates the catalog as it moves.

## Libraries

- Create one (the + next to "Libraries" in the sidebar; the app makes the folder), rename one (right-click it;
  the app renames the folder), delete one (right-click). Deleting works only on an empty library; otherwise
  the app says to move or delete its models first. *(default)* Windows clutter such as `desktop.ini` doesn't
  count as content. Library names can't start with `_`.
- Every change inside the store is one rename of a folder, which either happens or doesn't. When a file in
  the folder is open in another program (usually the slicer), Windows refuses, the app says so, and nothing
  changes.
- `Unsorted` is created on first run and is an ordinary library.
- For grouping finer than libraries, use tags (and collections, later).

## The hidden library

- One built-in library, in the folder `_Hidden`.
- A "Show hidden" toggle. It is off on every launch, and once turned on it stays on until the app closes.
- While it is off, hidden models appear nowhere: not in the sidebar, grids, search results, tag counts,
  collections, the Orphaned list or the trash. The inbox's duplicate badge (later) says "Already in store"
  without naming the library.
- **Hiding a model:** its context menu has "Hide", which moves it to the hidden library. This works while the
  toggle is off, and the model disappears from view. If the name is taken in the hidden library, it's numbered
  "(2)" without asking, since asking would show what's hidden.
- **Un-hiding:** with the toggle on, drag the model to another library, or use "Move out of Hidden" in its menu.
- The hidden library can't be renamed or deleted.
- This is not a security feature. The folder stays visible in Explorer, and there is no password or
  encryption.

## Inboxes

- Any number of folders outside the store, e.g. `%USERPROFILE%\Downloads`.
- Scanned on launch and watched only while the app is open.
- **What counts as an item.** Inbox items are the direct children of the inbox folder that are:
  - a 3D file;
  - a folder with a 3D file anywhere inside it;
  - a `.zip` with a 3D file anywhere inside it. Its contents are previewed from inside the zip, read in
    memory, without extracting to disk.
- **What is skipped.** Partial downloads (`.crdownload`, `.part`, `.tmp`, …) and the placeholder Firefox
  writes next to a `.part` file are skipped and shown as "still downloading"; the inbox looks again 2.5
  seconds later. An item counts once it, or anything inside it, has been unmodified for 2 seconds, so a
  folder still being extracted waits too. *(default)* A partial download untouched for 10 minutes is a
  cancelled one and stops counting. Only `.zip` counts as an archive: `.rar` and `.7z` are skipped, and
  you extract those yourself.
- **The tray.** The inbox is a tray docked under the model grid, so its items can be dragged onto a library
  in the sidebar, onto the open library's grid, or onto a model tile above it. The grid fills the space
  above the tray however few models it shows, so the tray always sits at the bottom of the window. Its top
  edge drags to make it taller or shorter (the grid keeps at least 160 px), double-click gives the usual
  height back, and the height is remembered on this PC. The sidebar's Inbox entry shows the item count and opens
  or closes the tray. It lists everything that's there, newest first by modified time. There is no "only
  new" filter: the backlog is work to clear.
- Each item shows a thumbnail, name, type, size and date. Zips and folders open to show their 3D files as a
  tree of the folders and files inside. Click selects, Ctrl+click and Shift+click select more, and dragging a
  selected item drags them all.
- **A closer look.** A plain click on an item, or on a part of one (a zip's parts too), also shows it in the
  side panel, where a model would be: the 3D viewer with its meshes side by side (the first 12; the rest one at
  a time from the file list), each one's size, and its 3D files. "Show in Explorer" opens its folder with it
  selected. Nothing there files or changes anything: it's dragged from the tray as usual. Selecting a model
  takes the panel back.
- **Parts of a folder.** A download often holds several unrelated models. Inside an opened folder item,
  every folder and file is a *part*: it has its own thumbnail, and is selected (Shift+click picks a range
  among its siblings) and dragged like an item, so it is filed as a model of its own (a folder like a folder
  item, a file like a loose file) while the rest stays in the inbox. A part and the item or folder it's in
  are never selected together. Parts can be recycled but not ignored: Ignore is for whole items. A zip's parts
  are listed but can't be filed on their own, since they aren't files on disk yet; extract the zip in Explorer
  first and its folder shows up as an item.
- **Other actions besides filing:**
  - **Recycle** sends the item to the Windows Recycle Bin.
  - **Ignore** leaves it on disk but drops it from the inbox for good. It is remembered by path and hash,
    so a new download that reuses the name with different content shows up again. Settings lists ignored
    items so you can un-ignore them. *(default)*
- **Later:** a badge on items that are already in the store. "Already in Library\Model" means every 3D file
  matches by hash; "Partly in store" means some do.

## Filing

### Dropping an item on a library makes a new model

| Item | Model folder name | What goes in it |
|---|---|---|
| a loose file `benchy.stl` | `benchy` | the file |
| a folder `Goblin` | `Goblin` | the folder's contents, structure kept |
| a zip `goblin-v2.zip` | `goblin-v2` | the extracted contents; then the zip goes to the Recycle Bin |

- If everything in a zip sits inside one top-level folder, that wrapper folder is dropped, so you don't get
  `goblin-v2\goblin-v2\`. *(default)*
- Characters Windows doesn't allow in names become `_`, and trailing dots and spaces are trimmed. *(default)*
  You rename the model later in the app.
- Dragging several items at once makes one model per item. To make one model from several loose files, put
  them in a folder first.

### Dropping an item on a model adds to it

- A loose file goes into the model folder.
- A folder's contents are merged into the model folder.
- A zip is extracted into the model folder (with the same wrapper rule), and the zip goes to the Recycle Bin.
- When a file of the same name already exists: identical content is skipped, and different content is saved
  as `name (2).ext`. *(default)*

### Name clashes

Dropping on a library that already has a model folder of that name asks:

- **Add into existing model** (merged as above),
- **Save as `<name> (2)`**,
- **Cancel**.

With several items, the prompt offers "Do this for the remaining clashes". *(default)*

### How a move runs

- **From outside the store** (inbox or Explorer): copy to the store, verify the copy by hash, then remove the
  source. Moved files are deleted once the copy is verified; only zips go to the Recycle Bin.
- **Inside the store** (rename, moving between libraries, hide, trash, tidy-up): a rename on the share, not a
  copy.
- **A part of an inbox folder** is removed like an item once filed (or recycled). The folders above it that
  are left with nothing but empty folders and Windows clutter (`Thumbs.db`, `desktop.ini`) are removed too,
  up to the item itself, so a download leaves the inbox folder with its last part. Anything else left in it,
  a readme or a photo, keeps the folder on disk; with no 3D files left, it drops out of the inbox.
- If anything fails (the share drops, a file is locked), the partial copy is removed and the source is left
  untouched. The item stays in the inbox with the error shown.
- A new model is indexed and its thumbnail rendered right away. When a single item was filed, its model
  opens in the panel, ready for tags and notes.
- A scan that runs while you file never marks the just-filed model as missing.
- Filing is disabled while the store is unreachable.

### Dragging in from Explorer

Files and folders dropped from any Explorer window onto a library or a model are filed exactly like inbox
items: moved, not copied (copy → verify → delete the original).

### Details from the source URL

- Next to the source URL in the model panel, **Fetch details** reads the page for the model's title, designer,
  tags and description. *(default)*
- Printables and MakerWorld are read through their public APIs, which give all four. Any other page is read
  for its schema.org data and meta tags (`og:title`, `og:description`, `author`); Thingiverse gives the title,
  designer and description this way, but no tags.
- The app names itself to the site. A site that refuses apps (Thingiverse often does) is reported as such, and
  you fill the fields in by hand; it's never worked around.
- What it found is shown for review, and nothing is saved until **Save**: rename the model to the title
  (editable), the designer, each tag (click to leave one out), and the description added to the notes. What
  would replace something already typed, such as a different designer, starts unticked. Tags are normalised
  as when typed, and the description is cut at about 2000 characters.

### Source URL detection (later)

- When a filed file or zip carries a `Zone.Identifier` stream (Windows writes one on download), the app
  takes `ReferrerUrl`, which is usually the model's page, falling back to `HostUrl`.
- Title and designer come from 3MF metadata where present (MakerWorld and Bambu Studio projects).
- Nothing is saved silently. The new model shows a bar, "Source detected: printables.com/model/… — Keep /
  Edit / Discard". Filing isn't held up, and unanswered ones wait under a "Source to confirm" filter.
- Until then, you paste the source URL yourself, and "Fetch details" fills in the rest.

## Browsing the store

- **Sidebar:** Inbox (with its item count; opens the tray), Libraries, Collections (later), Orphaned (only when not empty),
  Trash, "Doesn't fit the layout" (only when not empty), and tags with their counts. The hidden library is
  listed only while "Show hidden" is on.
- **Doesn't fit the layout:** loose 3D files in the store root or a library, model folders with no 3D files,
  and grouping folders (3D files only in subfolders, not counting inner folders: see the tidy-up). Each says
  why; "Tidy up…" at the top opens the tidy-up, which proposes where they go.
- **Main area:** a thumbnail grid of models, for the library, collection or search you picked, with the
  inbox tray under it. With a library open, the whole grid is a drop target for that library: inbox items
  and Explorer files dropped on the empty grid or between tiles are filed into it, as on its sidebar entry,
  and a tile still takes drops of its own.
- **Search:** model name, file names, tags, notes, source URL and designer. Filters: library, tag and file
  type. *(default)*
- **Model panel:** the 3D viewer, tags, source URL, designer, notes, G-code info for G-code files, the file
  list, and actions. Source URL, designer and notes save 0.8 s after you stop typing, when you leave the
  field, and when you switch to another model, so an edit is never lost.
- **Model actions:** open in slicer, open the folder in Explorer *(default)*, rename (renames the folder), move
  to another library, hide, delete. They're on a tile's right-click menu and the panel's "…" button; "Open in
  slicer" and "Open folder" are also buttons in the panel. Dragging a tile onto a library moves it there. When
  the name is taken in the target library, the app asks before moving it as "Name (2)". Dragging a tile onto
  another tile merges it into that model (see "Merging models"). Files dragged out of the panel's file list
  split a model (see "Splitting a model").

### Merging models

Two models that are really one, say two halves of a download filed apart, are merged by dragging one tile
onto the other. The app asks first.

- The model dropped on keeps its name, folder and library; the dragged one's files move into it with their
  folder structure, wherever the two models are. Both are in the store, so each file is a rename on the share,
  never a copy.
- A file whose path is taken is compared by hash: an identical one is kept once (the dragged model's copy is
  deleted at the end), and a different one is saved as `name (2).ext`.
- Tags are combined. Source URL, designer and cover are taken from the dragged model where the kept one has
  none. Its notes are added under "From <name>:", along with a source or designer that differs from the kept
  one's, so nothing typed is lost. Per-file OBJ units come along.
- The dragged model's emptied folder is removed (clutter like `Thumbs.db` with it), and its catalog row is
  deleted; the kept model is indexed again and opens in the panel.
- If any rename fails (a file open in the slicer), the ones already done are undone and nothing changes. There
  is no Undo afterwards.

### Splitting a model

The reverse of a merge, for files grouped wrongly: some of a model's files are dragged out of its file list
in the side panel. A merge isn't remembered, so a split picks files rather than undoing one.

- Each file row has a tick box (shown on hover, and on every row once one is ticked). Dragging a ticked row
  drags every ticked file; dragging an unticked row drags that file alone. A note above the list says how
  many are picked and what dragging them does.
- **Onto a library** (the model's own or another): they become a new model there. If they all sit in one
  top folder, the model is named after it and gets that folder's contents; otherwise it's named after the
  first 3D file (or the first file), keeping their paths. A taken name gets "(2)". Nothing typed is copied
  (a split-off part is often another model); the cover goes along if it's one of the files.
- **Onto another model's tile:** they move into it, keeping their paths.
- The merge's rules hold: renames, never copies; an identical file already there is kept once, a different
  one is saved as `name (2).ext`; per-file OBJ units follow their files; a failure puts every file back.
  Subfolders the files leave empty are removed; the model they left is indexed again and stays in the panel.
- The app asks first. Picking every file is the model itself moving or merging, and is done as dragging its
  tile would (the move, or the merge with its question).
- **Out of the window**, the same drag copies the files into Explorer or the slicer instead.
- **Toasts** show at most four at a time. Deleting a model shows one with Undo.
- **Tags:** free-form, with autocomplete from tags already used.

## Preview

### Thumbnails

A model's cover is the first of these that exists:

1. a photo in the model folder (`.jpg`, `.jpeg`, `.png`, `.webp`), the largest if there are several *(default)*;
2. a 3MF's embedded thumbnail;
3. a render of the largest STL, OBJ or 3MF;
4. an embedded thumbnail from a G-code, `.f3d` or `.blend` file;
5. a file-type icon.

You can pin any image or 3D file as the cover instead (the pin on a file row in the model panel; a G-code,
`.f3d` or `.blend` file only when it has an embedded picture).

- **How thumbnails are made.** The app decides the cover; the window renders it: meshes with three.js in a
  neutral clay, photos cropped to fill the tile, embedded pictures shown whole. The 400 × 300 PNG is cached in
  the local cache folder.
- **The cache key** is a hash of the model's file list (path, size, and content hash or modified time) and its
  pinned cover. A changed file or a new pin gives a new key and a new thumbnail; moving or renaming the model
  keeps its thumbnail. The key also carries a renderer version, bumped whenever rendering changes.
- **Only what's on screen** (and 300 px beyond it, measured in the grid or inbox list that scrolls) asks for a
  thumbnail, newest request first, one render at a time; a render that takes over 20 seconds is given up and
  the tile keeps its icon.
- **STL normals** in the file are ignored and recomputed from the triangles: some exporters write zero normals,
  which would render black.
- **Inbox items** get thumbnails the same way, from the files inside the item, zips included.
- `.f3d` previews are read from the PNG in the file's `Previews` folder. `.blend` thumbnails are read from
  uncompressed files only; a compressed `.blend` shows the icon.

### The 3D viewer

- three.js with its STL, OBJ and 3MF loaders, and orbit controls (rotate, zoom, pan). The same viewer shows an
  inbox item in the side panel (see "Inboxes"), read from the inbox or from inside its zip.
- Shows every 3D part directly in the model folder, laid out side by side on a grid. Clicking a file in the file
  list highlights it in the accent colour; files in subfolders show when you click them. *(default)*
- STL and 3MF are Z-up (the print bed) and are stood upright; OBJ is Y-up by convention.
- Shows each part's size as width × depth × height in mm.
- OBJ files are read as mm. When the dimensions look wrong, you set that file's unit to cm, m or inch next to
  its size, and the catalog keeps the choice.
- Each viewer frees its WebGL context when it closes: Chromium allows about 16 and would otherwise drop the
  thumbnail renderer's after enough models were opened.

### G-code

- The thumbnail is the largest of the slicer's embedded `; thumbnail begin … ; thumbnail end` blocks. Most
  are PNG; some slicers write JPG or QOI, and QOI is converted to PNG.
- Info comes from the comment header and footer: estimated print time, filament used (g and m), layer height,
  printer model, filament type and the slicer. PrusaSlicer, OrcaSlicer, Bambu Studio and Cura use different
  keys, so each field has a list of keys in order of preference.
- Only the first and last 1 MB of the file are read, because the PrusaSlicer family writes its settings at
  the end. *(default)*
- No toolpath render.

## Opening in the slicer

- In settings, you pick the slicer: a name and the path to its program (Bambu Studio, OrcaSlicer,
  PrusaSlicer, Cura, or any other).
- "Open in slicer" opens the file selected in the panel, or else the model's default files: its meshes directly
  in the folder (STL, OBJ, 3MF), or if it has none its G-code, or failing that every 3D file.
- You can also drag files out of the app into the slicer or into Explorer, always as a copy: a file row in the
  panel drags that file; a tile dragged past the window's edge drags the model's default files.
- Files the slicer saves straight into a model folder are picked up by the watcher or the next rescan.

## Deleting and the trash

- The store is on a network share, which has no Recycle Bin, so deleting a model moves its folder to
  `_Trash\<Library>\<Model>` (with a `(2)` suffix if that name is taken). The catalog remembers the original
  path and the date.
- The model keeps its catalog entry, so its tags, notes, source and pinned cover come back when it's restored.
  A scan never mistakes a new folder with the same name for the deleted model.
- **The Trash view** (in the sidebar, with a count) lists deleted models, where they came from and when.
  Deleting also shows a toast with Undo.
- **Restore** puts it back in its original library (recreating that library's folder if it was deleted),
  asking before using "Name (2)" if the name is taken.
- **Emptying:** on launch, models deleted more than 30 days ago are removed for good *(default)*. "Empty trash
  now" asks first, saying it can't be undone. With "Show hidden" off it leaves hidden models' entries alone.
- Inbox items you recycle go to the Windows Recycle Bin instead.

## Tidying up the existing store

Runs when you start it ("Tidy up…" on the "Doesn't fit the layout" list). The first run offers it after the
first scan when there is something to move ("Tidy up the store?", with "Review the tidy-up" and "Not now").
It reads the store on disk, not the catalog. The hidden library is included only while "Show hidden" is on.

**Inner folders.** A folder named like the folder it's in (a download's wrapper, `Goblin\Goblin\`), or with
a usual name for a model's own files, belongs to the folder it's in and is never a model of its own. The
names are `files`, `stl`, `stls`, `stl files`, `3mf`, `obj`, `step`, `models`, `model`, `parts`,
`print files`, `printfiles`, `gcode`, `g-code`, `supported`, `unsupported`, `presupported`, `pre-supported`,
`pre supported`, `lychee` and `chitubox` *(default list)*. So a Thingiverse download (`Goblin\files\`,
`Goblin\images\`) or a miniature with `Supported\` and `Unsupported\` folders stays one model where it is.
The "Doesn't fit the layout" list counts them the same way. Inner folders only decide what is a model: the
3D viewer and "Open in slicer" still use the files directly in the folder.

**How it proposes moves:**

1. Each top-level folder is a library, except the reserved `_` folders.
2. A model is the shallowest folder on a path that holds a 3D file directly or in its inner folders.
   Everything below it stays inside that model: the tidy-up never splits a folder up. A folder that holds
   loose 3D files *and* model-like subfolders is therefore one model.
3. A model folder that is already directly in a library isn't moved.
4. A deeper model folder moves up to `<Library>\<its name>`. The folder names in between become tags,
   lowercased, leaving out one that only repeats the model's name. For example,
   `Miniatures\DnD\Monsters\Goblin\` becomes `Miniatures\Goblin\` with the tags `dnd` and `monsters`.
5. A loose 3D file directly in a library gets its own model folder named after the file. Other files with
   the same name (`goblin.jpg` or `goblin.3mf` next to `goblin.stl`) go with it. *(default)*
6. 3D files directly in the store root go to `Unsorted\<name>\` the same way.
7. A top-level folder that holds 3D files directly or in inner folders, but none anywhere else below it, is
   probably a model, not a library. It is proposed as `Unsorted\<name>\` and flagged for review. `Unsorted`
   and `_Hidden` are never proposed this way.
8. Name clashes get a ` (2)` suffix (or the next free number), shown as "name taken". A grouping folder the
   moves leave empty doesn't count as taken, except the one the model itself is in.
9. Folders left empty afterwards are removed: ones holding nothing but Windows clutter and empty folders.
   Nothing else is ever deleted.

**Review and run:**

- A before → after list, grouped by the library each move goes to, with the tags each model will get and a
  checkbox on every move, all ticked. You untick what you disagree with, then run it.
- Moves are renames on the share, with progress shown over the whole window. The summary at the end says how
  many moved, which couldn't and why, any saved under another name, and how many empty folders went.
- **Nothing half-moved.** Loose files move as a new folder and one rename per file; if one can't move (open
  in the slicer), the others go back and the folder is removed. A folder that can't be renamed stays as it
  was. Either way the other moves go ahead.
- A move whose name is still taken by a folder that another move empties runs after the others. If the name
  is still taken then (that move was unticked), it gets the next free number, and the summary says so.
- Every move (from, to, result) and every folder removed is logged to `_Backup\tidy-up-YYYYMMDD-HHMMSSZ.csv`
  (UTC) as it happens. *(default)* If the log can't be created, nothing moves.
- No scan runs while it works (the watcher's and the timer's requests wait), and filing waits. A rescan
  follows.
- **The catalog.** Each moved model gets a new entry, with the in-between tags plus the tags of the grouping
  folder it came out of. A grouping folder's entry whose folder is gone is dropped, unless it has notes, a
  source or a designer: then it goes to Orphaned, where it can be reattached.

## When the store is unreachable

- **v1:** the store shows "Store unavailable", naming the path, with Retry and Settings buttons, in place of
  the models; the sidebar's store line turns red. The app checks again every 15 seconds and picks up with a
  rescan when the share is back. Inboxes keep working, but filing is refused with a message. Scans that find
  the store unreachable don't raise a toast each time.
- Commands that touch the share run off the window's thread, so a share that hangs doesn't freeze the window.
- **Later:** you can still browse and search from the catalog with cached thumbnails. Opening files, the 3D
  viewer and moves stay disabled until the share is back.

## Explorer integration

- **v1:** dragging in from Explorer (see Filing).
- **Later:** a right-click "Open in 3D Model Manager" entry for files and folders, registered per user. It
  opens the app on that item, ready to file. If the app is already running, the running copy takes the path.
- **Not planned:** previews inside Explorer.

## Collections (later)

- Named lists you order by hand. A model can be in any number of them.
- Listed in the sidebar under the libraries. You add models by dragging them in.
- Stored in the catalog only. Hidden models are left out while "Show hidden" is off.

## Settings

- Store root (a UNC path)
- Inboxes (add, remove)
- Slicer (name and program path)
- Trash retention (30 days)
- Catalog backups kept (5)
- Rescan interval (10 minutes)
- Ignored inbox items
- Catalog backups: the list, "Back up now", and Restore on each

## Tech stack

- Tauri 2, Windows only. It runs only while open: no tray icon, no autostart, no background service.
- **Frontend:** React and TypeScript, with three.js for the viewer and the thumbnail renders (STL, OBJ and
  3MF loaders, orbit controls).
- **Backend (Rust):** file operations; watching (`notify`); SQLite (`rusqlite`); reading and extracting zips,
  which also reads `.f3d` previews (`zip`); hashing (`blake3`); the Recycle Bin (`trash`); reading
  `Zone.Identifier` streams; dragging files out (`tauri-plugin-drag`).
- **Installing:** a per-user NSIS installer (no admin rights), which fetches WebView2 if it's missing. It
  isn't code-signed. GitHub Actions builds it on every pull request, and attaches it to a draft release when
  a `v<version>` tag is pushed.

### Drag and drop

Proven in `spikes/drag-drop` (Tauri 2.12, WebView2 158, Windows 11 at 125% display scaling), with every case
logged and confirmed by a person, and the in-app drags also checked by script:

- **From Explorer:** Tauri's native file drop (`dragDropEnabled`). Its positions are physical pixels relative
  to the webview, so the app divides them by `devicePixelRatio` and finds the library or model under the
  cursor with `elementFromPoint`. The highlight follows the cursor, and drops land on the library or model
  tile the person let go on.
- **Inside the app:** pointer events with pointer capture, not HTML5 drag and drop. With the native drop on,
  HTML5 drag and drop is broken on Windows: `dragstart` fires, but `dragover` and `drop` never reach the page.
- **Out to Explorer or the slicer:** the app's own `drag_out` command (`dragout.rs`): the shell's data object
  for the files (`SHCreateShellItemArrayFromIDLists`, `BHID_DataObject`) and `DoDragDrop` in copy mode, on
  the main thread. Drops into an Explorer folder and onto the slicer's window both work. It replaced
  `tauri-plugin-drag`, which canonicalized every path first: a store on a share became `\\?\UNC\…`, which
  the shell can't make an item from, and the plugin unwrapped that failure on the main thread, so a drag-out
  from a share closed the app. Paths now go to the shell as the store has them, and every failure comes back
  as an error. If the button is already up when the drag would start, it's a cancel, not a drop wherever
  the cursor is.
- **One gesture for both:** an in-app drag that leaves the window becomes an OS drag. Pointer capture keeps
  reporting moves up to the window's edge, and starting the OS drag there, with the button still held,
  carries on as an ordinary drag into Explorer or the slicer.
- **In-app drags listen on the window**, not the element they started on: a re-render can replace that
  element mid-drag, and the release must still end the drag. Text selection is off while the button is down,
  and cleared when a drag starts: a press on selected text starts the browser's own text drag, which cancels
  the pointer drag.
- **The app's own drags come back in.** A drag-out starts over the app's own window, so the native drop
  handler sees it as an incoming drag, carrying the store's own file paths, until it leaves the window. While
  a drag-out is in progress the app ignores native drop events, and files from inside the store are never
  filed from a drop.
- **Not tried yet:** other scaling levels, a second monitor with different scaling, dragging folders or
  several files out at once.

### Other risks

- **Watching an SMB share** misses events. The periodic rescan is the safety net, not an optimisation.
- **Long paths.** Deep paths on the share can pass 260 characters, so file operations use extended-length
  paths (`\\?\UNC\…`).
- **Locked files.** Renaming a model folder fails while the slicer has one of its files open. The app reports
  that and leaves the folder as it was, never half-renamed.

## v1 and later

**v1:**

- The store: flat libraries, model folders, `Unsorted`, the hidden library and its toggle
- Inboxes: scanning, the list, previews from inside zips, Recycle, Ignore
- Filing: dropping on a library or a model, zip extraction, the name-clash prompt, copy → verify → remove
- Dragging in from Explorer
- The catalog, the hash index, watcher and rescan, re-matching after Explorer renames, the Orphaned list
- Tags, notes, source URL and designer (typed, or fetched from the source page and reviewed)
- Merging and splitting models; looking at inbox items in the side panel; the resizable inbox tray
- Thumbnails with the cover order and pinning; the 3D viewer with every part and its dimensions; G-code
  thumbnail and info; embedded thumbnails for `.f3d` and `.blend`
- Search and filters
- Open in slicer, and dragging out
- The trash, with restore and the 30-day emptying
- Catalog backup and restore
- The tidy-up
- The "Store unavailable" state

**Later:**

- The inbox's "Already in store" badge
- Source URL detection and its confirmation bar
- The right-click "Open in 3D Model Manager" entry
- Collections
- Browsing while the store is unreachable

**Not planned:** several users or PCs, passwords or encryption, STEP rendering, toolpath previews, a tray
icon or background running, previews inside Explorer, `.rar` and `.7z` in the inbox. Other formats
(`.bgcode`, `.ufp`, `.ply`, `.glb`, …) can be added later by extending the file-type table.
