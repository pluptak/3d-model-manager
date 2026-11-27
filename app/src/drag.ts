// Drag and drop (docs/spec.md, "Drag and drop"; proven in spikes/drag-drop).
//
// - Inside the app: pointer events with pointer capture, never HTML5 drag and drop, which Tauri's
//   native file drop breaks on Windows.
// - From Explorer: Tauri's native drop. Its positions are physical pixels relative to the webview,
//   so they're divided by devicePixelRatio before hit-testing.
//
// Both hit-test elements carrying data-drop="library:<id>" | "model:<id>", show the hover through
// the store's dropHover, and file through useApp.fileTo.

import { getCurrentWebview } from "@tauri-apps/api/webview";
import { parseDropTarget } from "./api";
import { useApp } from "./store";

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

/** Starts a drag of inbox items from a pointerdown; it becomes a drag after 5 px of movement. */
export function startItemDrag(e: React.PointerEvent<HTMLElement>, paths: string[], label: string) {
  if (e.button !== 0 || !paths.length) return;
  const el = e.currentTarget;
  const pointerId = e.pointerId;
  const startX = e.clientX;
  const startY = e.clientY;
  let active = false;
  const ghost = document.getElementById("drag-ghost");
  // Capture from the start, so the release is seen wherever it happens.
  el.setPointerCapture(pointerId);

  const finish = () => {
    el.removeEventListener("pointermove", onMove);
    el.removeEventListener("pointerup", onUp);
    el.removeEventListener("pointercancel", onCancel);
    if (ghost) ghost.style.display = "none";
    document.body.classList.remove("dragging");
    setHover(null);
  };

  const onMove = (ev: PointerEvent) => {
    if (!active) {
      if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 5) return;
      active = true;
      document.body.classList.add("dragging");
      if (ghost) {
        ghost.textContent = paths.length === 1 ? label : `${paths.length} items`;
        ghost.style.display = "block";
      }
    }
    if (ghost) ghost.style.transform = `translate(${ev.clientX + 14}px, ${ev.clientY + 12}px)`;
    setHover(hitTest(ev.clientX, ev.clientY));
  };

  const onUp = (ev: PointerEvent) => {
    finish();
    if (!active) return;
    suppressClick = true;
    const target = parseDropTarget(hitTest(ev.clientX, ev.clientY));
    if (target) void useApp.getState().fileTo(paths, target);
  };

  const onCancel = () => finish();

  el.addEventListener("pointermove", onMove);
  el.addEventListener("pointerup", onUp);
  el.addEventListener("pointercancel", onCancel);
}

/** Listens for files dropped from Explorer. Returns the unlisten function. */
export async function listenForExplorerDrops(): Promise<() => void> {
  return getCurrentWebview().onDragDropEvent(({ payload }) => {
    if (payload.type === "leave") {
      setHover(null);
      return;
    }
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
