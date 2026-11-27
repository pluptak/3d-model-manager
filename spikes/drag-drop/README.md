# Drag-and-drop spike

Tests the drag-and-drop risks from `docs/spec.md` ("Risks to prove early") before the inbox is built:

1. **Explorer → app.** Tauri's native file drop (`dragDropEnabled`), with the drop position hit-tested
   against libraries and model tiles.
2. **Inside the app.** Pointer-event drags (inbox item → library, inbox item → model tile) while the
   native drop is on, which is expected to break HTML5 drag and drop. An HTML5 item records whether it does.
3. **App → Explorer or a slicer.** `tauri-plugin-drag`, started from a handle, or handed off from an in-app
   drag when the pointer leaves the window.

Throwaway code: it proves the approach, and the real app is written fresh. All six cases passed except HTML5,
which failed as expected; the findings are in `docs/spec.md`, "Drag and drop".

## Run

Needs Node, Rust (stable MSVC) and Visual Studio's C++ build tools with a Windows SDK.

```powershell
npm --prefix spikes/drag-drop install
```

```powershell
npm --prefix spikes/drag-drop run tauri dev
```

The first build compiles Tauri and takes a few minutes.

To also run the automated check of the in-app drags, start it with WebView2's debugging port open:

```powershell
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9222"; npm --prefix spikes/drag-drop run tauri dev
```

```powershell
npm --prefix spikes/drag-drop run cdp-check
```

## Manual checks

The Checks panel in the window lists each case and turns green, red or amber as events arrive. Amber
means the app saw the event but you have to confirm it landed where you meant: press ✓ or ✗ on it.
Every event is also appended to `results.log` in this folder.

1. **Hover follows the cursor.** Open any folder in Explorer, drag a file over the window's libraries and
   model tiles, and don't let go. The red dot should sit at the cursor tip, and the tile under it should
   light up. Try it near all four corners of the window.
2. **Explorer drop.** Drop a file onto a library, then one onto a model tile. "Last drop" in the header
   should name the target you let go on. Nothing is moved: the spike only logs.
3. **In-app drags.** Drag an inbox item by its name onto a library, then onto a model tile.
4. **HTML5.** Drag the dashed "HTML5 item" onto the dashed drop zone. This is expected to fail, and the check
   records which events fired.
5. **Drag out from a handle.** Drag an inbox item's ⇱ handle into an Explorer folder or onto the desktop. A
   copy should appear there (the drag is a copy, so the test files stay). Then try dropping onto your
   slicer's window.
6. **Hand-off.** Drag an inbox item by its name, carry it out of the window onto Explorer, and let go.
