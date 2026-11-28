// Drag and drop (docs/spec.md, "Drag and drop"; proven in spikes/drag-drop).
//
// - Inside the app: pointer events with pointer capture, never HTML5 drag and drop, which Tauri's
//   native file drop breaks on Windows. Inbox items and their parts drop on libraries, the open
//   library's grid and model tiles (filing); model tiles drop on libraries (moving).
// - Out of the app: a drag that leaves the window is handed to Windows (the drag_out command,
//   dragout.rs), with the button still held, so it carries on into Explorer or the slicer. Always a
//   copy.
// - From Explorer: Tauri's native drop. Its positions are physical pixels relative to the webview,
//   so they're divided by devicePixelRatio before hit-testing.
//
// A drag-out starts over the app's own window, so the native drop sees it as an incoming drag of
// store files. While one is in flight, native drop events are ignored (and the backend refuses to
// file anything already in the store anyway).

import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api, parseDropTarget } from "./api";
import { errorText, useApp } from "./store";

function hitTest(x: number, y: number): string | null {
  return document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-drop]")?.dataset.drop ?? null;
}

function setHover(key: string | null) {
  if (useApp.getState().dropHover !== key) useApp.setState({ dropHover: key });
}

/** A pointer drag that ended as a drop swallows the click that follows it. */
let suppressClick = false;
export function consumeDragClick(): boolean {
  const s = suppressClick;
  suppressClick = false;
  return s;
}

let outgoing = false;

/** Files of a model to drag out: the given ones, or its default set when empty. */
export type DragOutFiles = { modelId: number; rels: string[] };

/** Hands a model's files to Windows as a drag (copy), e.g. into an Explorer folder or the slicer. */
export async function dragFilesOut({ modelId, rels }: DragOutFiles) {
  outgoing = true;
  setHover(null);
  try {
    await api.dragOut(modelId, rels);
  } catch (err) {
    useApp.getState().toast(`Couldn't drag out: ${errorText(err)}`, "error");
  } finally {
    outgoing = false;
    // A drag cancelled before Windows took it leaves the button to come up over the app. Until it
    // does (or briefly, if it already has elsewhere), text stays unselectable, and what it swept
    // over is unselected: otherwise the next press drags that selection instead of a tile or file.
    const done = () => {
      document.body.classList.remove("no-select");
      getSelection()?.removeAllRanges();
    };
    window.addEventListener("pointerup", done, { once: true, capture: true });
    setTimeout(done, 1500);
  }
}

export type DragOptions = {
  /** Shown next to the pointer. */
  label: string;
  /** Which drop targets light up and receive the drop. */
  accepts: (key: string) => boolean;
  onDrop?: (key: string) => void;
  /** When set, leaving the window hands the drag to Windows with these files. */
  dragOut?: DragOutFiles;
};

/** Starts a pointer drag from a pointerdown; it becomes a drag after 5 px of movement. */
export function startPointerDrag(e: React.PointerEvent<HTMLElement>, opts: DragOptions) {
  if (e.button !== 0) return;
  const el = e.currentTarget;
  const pointerId = e.pointerId;
  const startX = e.clientX;
  const startY = e.clientY;
  let active = false;
  let handedOut = false;
  const ghost = document.getElementById("drag-ghost");
  // Capture from the start, so the moves and the release come to us wherever they happen. They're
  // listened for on the window, not the element: a re-render can replace the element mid-drag,
  // which drops the capture, and the release must still end the drag.
  el.setPointerCapture(pointerId);
  // No text selection while the button is down, and none left over: a press on selected text
  // starts the browser's own drag of it, which cancels ours.
  document.body.classList.add("no-select");
  getSelection()?.removeAllRanges();

  const target = (x: number, y: number) => {
    const key = hitTest(x, y);
    return key && opts.accepts(key) ? key : null;
  };

  const finish = () => {
    window.removeEventListener("pointermove", onMove, true);
    window.removeEventListener("pointerup", onUp, true);
    window.removeEventListener("pointercancel", onCancel, true);
    if (ghost) ghost.style.display = "none";
    document.body.classList.remove("dragging");
    if (!handedOut) document.body.classList.remove("no-select");
    setHover(null);
  };

  const onMove = (ev: PointerEvent) => {
    if (ev.pointerId !== pointerId) return;
    if (!active) {
      if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 5) return;
      active = true;
      document.body.classList.add("dragging");
      if (ghost) {
        ghost.textContent = opts.label;
        ghost.style.display = "block";
      }
    }
    const outside = ev.clientX <= 0 || ev.clientY <= 0 || ev.clientX >= window.innerWidth - 1 || ev.clientY >= window.innerHeight - 1;
    if (outside && opts.dragOut) {
      // Hand off to Windows: the button is still down, so the OS drag carries on from here.
      handedOut = true;
      finish();
      suppressClick = true;
      try {
        el.releasePointerCapture(pointerId);
      } catch {
        /* already released */
      }
      void dragFilesOut(opts.dragOut);
      return;
    }
    if (ghost) ghost.style.transform = `translate(${ev.clientX + 14}px, ${ev.clientY + 12}px)`;
    setHover(target(ev.clientX, ev.clientY));
  };

  const onUp = (ev: PointerEvent) => {
    if (ev.pointerId !== pointerId) return;
    finish();
    if (!active) return;
    suppressClick = true;
    const key = target(ev.clientX, ev.clientY);
    if (key) opts.onDrop?.(key);
  };

  const onCancel = (ev: PointerEvent) => ev.pointerId === pointerId && finish();

  window.addEventListener("pointermove", onMove, true);
  window.addEventListener("pointerup", onUp, true);
  window.addEventListener("pointercancel", onCancel, true);
}

/** Drags inbox items: onto a library (new model) or a model tile (add to it). */
export function startItemDrag(e: React.PointerEvent<HTMLElement>, paths: string[], label: string) {
  if (!paths.length) return;
  startPointerDrag(e, {
    label: paths.length === 1 ? label : `${paths.length} items`,
    accepts: () => true,
    onDrop: (key) => {
      const target = parseDropTarget(key);
      if (target) void useApp.getState().fileTo(paths, target);
    },
  });
}

/** Listens for files dropped from Explorer. Returns the unlisten function. */
export async function listenForExplorerDrops(): Promise<() => void> {
  return getCurrentWebview().onDragDropEvent(({ payload }) => {
    if (payload.type === "leave") {
      setHover(null);
      return;
    }
    if (outgoing) return; // our own drag-out passing over the window
    const dpr = window.devicePixelRatio || 1;
    const key = hitTest(payload.position.x / dpr, payload.position.y / dpr);
    if (payload.type === "drop") {
      setHover(null);
      const target = parseDropTarget(key);
      if (target) void useApp.getState().fileTo(payload.paths, target);
      else useApp.getState().toast("Drop onto a library or a model to file it");
    } else {
      setHover(key);
    }
  });
}
