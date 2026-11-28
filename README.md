# 3D Model Manager

A Windows desktop app for keeping a collection of 3D printing files in order. It watches your Downloads
folder, files new models into a store on a server share with one drag, and lets you browse, search and
preview everything without opening a slicer.

The store stays a plain folder tree, `Library\Model\`, that still makes sense in Explorer. Tags, notes and
the rest live in a local catalog, which is backed up to the store.

Built with Tauri 2, React, TypeScript and three.js, with a Rust backend and SQLite. It's made for one person
on one PC, and runs on Windows only. See [Installing](#installing).

![The main window: libraries and tags on the left, model thumbnails in the middle, the inbox below](docs/screenshots/main.png)

## What it does

- **Inbox.** Watches folders such as Downloads and lists new 3D files, folders and zips (read from inside
  the zip, never extracted just to list them). Partial downloads wait until they're done. A download that
  holds several models opens into its folders and files, and each can be filed on its own. Click an item to
  see it larger, in 3D, in the side panel. Ignore or Recycle what you don't want. The tray's top edge drags
  to resize it.
- **Filing in one drag.** Drop an inbox item, or files from Explorer, on a library (in the sidebar, or the
  open library's grid) to make a new model, or on a model to add to it. Drop a model on another to merge them,
  or drag some of a model's files out of its file list onto a library or another model to split it. Zips are extracted, a name clash asks what to do, and every copy is checked by hash
  before the original is removed.
- **Libraries and a hidden library.** Libraries are the top-level folders. The hidden library (`_Hidden`)
  stays out of sight until "Show hidden" is on. It keeps models out of the way; it doesn't protect them.
- **Previews.** Every model gets a thumbnail: a photo in its folder, a 3MF's embedded picture, or a render of
  the mesh. The 3D viewer handles STL, OBJ and 3MF, and shows every part with its size in mm. For G-code you
  get the slicer's thumbnail, print time, filament, layer height, printer and material.
- **Search and tags.** Search names, files, tags and notes, and filter by file type or tag. Each model can
  also have a source URL, a designer and notes. "Fetch details" reads the title, designer, tags and
  description from the source page (Printables, MakerWorld and most others) for you to review.
- **Store operations.** Rename, move, hide and delete models, and create, rename and delete libraries.
  Deleted models go to `_Trash`, with Undo, and come back with their tags. Open a model in your slicer, or
  drag its files out to Explorer or the slicer.
- **Keeping in step.** Renames and moves done in Explorer are picked up: a moved folder is recognised by its
  files and keeps its tags. A model whose folder has disappeared waits in an Orphaned list until you
  reattach or forget it. The catalog is backed up to `_Backup` whenever the app closes, and setting up on a
  new PC offers to restore it.
- **Tidy-up.** For a store that grew without a plan, it proposes the moves that bring it to
  `Library\Model\`. Models come out of grouping folders, whose names become tags, and loose files get folders
  of their own. You review every move, untick what you disagree with, and run the rest. Every move is
  logged to `_Backup`.

![A model open in the side panel: its three parts in the 3D viewer, each with its size, and its tags](docs/screenshots/viewer.png)

![The tidy-up's review: each proposed move from its old place into a library, with the tags it gets](docs/screenshots/tidy-up.png)

### File types

| | |
|---|---|
| Meshes | `.stl`, `.obj`, `.3mf`: rendered thumbnails and the 3D viewer |
| Print files | `.gcode`: the embedded thumbnail and print details |
| CAD and source | `.step`, `.stp`, `.f3d`, `.blend`, `.scad` |

Anything else in a model folder (photos, PDFs, readmes) belongs to that model, and a photo can be its cover.

## The store

```
\\server\3d\            the store
├─ Miniatures\          a library
│  └─ Goblin\           a model: everything inside belongs to it, subfolders too
├─ Tools\
├─ Unsorted\            where things without a library go
├─ _Hidden\             the hidden library
├─ _Trash\              deleted models
└─ _Backup\             catalog backups and tidy-up logs
```

The app never writes extra files into model folders. All metadata lives in the catalog.

## Installing

Download the `x64-setup.exe` from the latest [release](https://github.com/pluptak/3d-model-manager/releases)
and run it. It installs for your user only, with no admin rights needed, and adds a Start menu entry and an
uninstaller. It needs the WebView2 runtime: Windows 11 has it, and the installer fetches it if it's missing.

The installer isn't code-signed, so Windows may say it protected your PC. Choose **More info**, then
**Run anyway**.

On first launch the app asks for the store folder, usually a share such as `\\server\3d`, and suggests
Downloads as an inbox. If the store already has catalog backups, it offers to restore the newest. If the
store doesn't fit the layout yet, it offers the tidy-up.

The catalog and settings live in `%APPDATA%\3d-model-manager`, and the thumbnail cache in
`%LOCALAPPDATA%\3d-model-manager`.

## Building from source

You need:

- Windows 11 (Windows 10 with the WebView2 runtime should work, but hasn't been tried)
- [Node.js](https://nodejs.org) 22.12 or later
- [Rust](https://rustup.rs) and the Microsoft C++ build tools ("Desktop development with C++")

Build it:

```powershell
npm --prefix app install
npm --prefix app run tauri build
```

That makes both the app, `app\src-tauri\target\release\model-manager.exe`, which runs as it is, and the
installer in `app\src-tauri\target\release\bundle\nsis\`.

## Development

In development the app runs against a generated, throwaway store in `app\dev-data`, never your real catalog
or share:

```powershell
npm --prefix app run dev-store -- --fresh   # generate a store, an inbox and settings in app\dev-data
npm --prefix app run app                    # run the app against app\dev-data
npm --prefix app run ui-check -- <folder>   # drive the running app end to end and save screenshots
npm --prefix app run typecheck
cargo test --manifest-path app/src-tauri/Cargo.toml
```

The README's screenshots come from a demo store with nicer models; `app/scripts/readme-shots.mjs` says how to
retake them.

**Releases.** Set the new version in `app/src-tauri/tauri.conf.json`, `app/package.json` and
`app/src-tauri/Cargo.toml`, merge, then push a matching tag (`git tag v0.2.0`, `git push origin v0.2.0`). The
Release workflow builds the installer and attaches it to a draft release on GitHub, ready to publish. Every
pull request also builds the installer, and keeps it as an artifact of the CI run.

[`docs/spec.md`](docs/spec.md) is the design, and decides how the app should behave.
[`CLAUDE.md`](CLAUDE.md) holds the rules that span several files.

## License

[PolyForm Noncommercial 1.0.0](LICENSE.md). You're free to use, change and share it for any non-commercial
purpose, such as personal and hobby use, study, or use by a charity, school or public body. Commercial use
needs separate permission from the author. Copies must keep the `Required Notice:` line at the top of
`LICENSE.md`.
