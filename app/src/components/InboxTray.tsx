// The inbox tray, docked under the grid so items can be dropped on libraries in the sidebar, on the
// open library's grid and on model tiles (docs/spec.md, "Inboxes" and "Filing"). An opened folder
// item lists its parts, which are selected and dragged like items, so one download holding several
// models can be filed as several models (inboxParts.ts). Its top edge drags to resize it; the
// height is remembered on this PC.

import { useEffect, useRef, useState } from "react";
import { useApp } from "../store";
import { formatSize, timeAgo, type InboxItem } from "../api";
import { partPath, partsOf, summarize, type Part } from "../inboxParts";
import { consumeDragClick, startItemDrag } from "../drag";
import { observeVisible, useThumb } from "../preview/thumbs";
import { Icon } from "./Icon";

const KIND_LABEL = { file: "File", folder: "Folder", zip: "Zip" } as const;

const DEFAULT_HEIGHT = 290;
const MIN_HEIGHT = 120;
const HEIGHT_KEY = "inboxTrayHeight";

function storedHeight(): number {
  try {
    const h = Number(localStorage.getItem(HEIGHT_KEY));
    return h >= MIN_HEIGHT ? h : DEFAULT_HEIGHT;
  } catch {
    return DEFAULT_HEIGHT;
  }
}

function storeHeight(h: number) {
  try {
    localStorage.setItem(HEIGHT_KEY, String(Math.round(h)));
  } catch {
    /* not remembered; the tray still works */
  }
}

/** The tallest the tray may be: the grid keeps at least 160 px above it. */
function maxHeight(tray: HTMLElement | null): number {
  const main = tray?.parentElement;
  return main ? Math.max(MIN_HEIGHT, main.clientHeight - 160) : 2000;
}

/** The tray's height, and the handlers for the resize handle on its top edge. */
function useTrayHeight() {
  const [height, setHeight] = useState(storedHeight);
  const ref = useRef<HTMLElement>(null);
  const clamp = (h: number) => Math.min(Math.max(h, MIN_HEIGHT), maxHeight(ref.current));
  const set = (h: number) => {
    const next = clamp(h);
    setHeight(next);
    storeHeight(next);
  };

  const handle = {
    role: "separator",
    "aria-orientation": "horizontal" as const,
    "aria-label": "Resize the inbox",
    "aria-valuenow": Math.round(height),
    tabIndex: 0,
    title: "Drag to resize. Double-click for the usual size.",
    onPointerDown: (e: React.PointerEvent<HTMLDivElement>) => {
      if (e.button !== 0) return;
      e.preventDefault();
      const el = e.currentTarget;
      const startY = e.clientY;
      const startH = ref.current?.getBoundingClientRect().height ?? height;
      el.setPointerCapture(e.pointerId);
      document.body.classList.add("resizing");
      const move = (ev: PointerEvent) => setHeight(clamp(startH + startY - ev.clientY));
      const up = (ev: PointerEvent) => {
        el.removeEventListener("pointermove", move);
        el.removeEventListener("pointerup", up);
        el.removeEventListener("pointercancel", up);
        document.body.classList.remove("resizing");
        set(startH + startY - ev.clientY);
      };
      el.addEventListener("pointermove", move);
      el.addEventListener("pointerup", up);
      el.addEventListener("pointercancel", up);
    },
    onDoubleClick: () => set(DEFAULT_HEIGHT),
    onKeyDown: (e: React.KeyboardEvent) => {
      const step = e.shiftKey ? 80 : 20;
      if (e.key === "ArrowUp") set(height + step);
      else if (e.key === "ArrowDown") set(height - step);
      else return;
      e.preventDefault();
    },
  };
  return { ref, height, handle };
}

export function InboxTray() {
  const groups = useApp((s) => s.inbox);
  const pending = useApp((s) => s.inboxPending);
  const selection = useApp((s) => s.inboxSelection);
  const filing = useApp((s) => s.filing);
  const settings = useApp((s) => s.settings);
  const { toggleInbox, recycle, ignore, openSettings } = useApp.getState();

  const count = groups.reduce((n, g) => n + g.items.length, 0);
  const multiGroup = groups.length > 1;
  // Only whole items can be ignored; parts can be filed and recycled.
  const items = new Set(groups.flatMap((g) => g.items.map((i) => i.path)));
  const partsSelected = selection.some((p) => !items.has(p));
  const tray = useTrayHeight();

  return (
    <section className="tray" aria-label="Inbox" ref={tray.ref} style={{ height: tray.height }}>
      <div className="tray-resize" {...tray.handle} />
      <header className="tray-head">
        <h2>
          Inbox <span className="subtle">{count}</span>
        </h2>
        <span className="tray-status">
          {filing
            ? `Filing ${Math.min(filing.done + 1, filing.total)} of ${filing.total}${filing.current ? `: ${filing.current}` : "…"}`
            : pending
              ? `${pending} still downloading…`
              : count
                ? "Drag onto a library to file, or onto a model to add to it"
                : ""}
        </span>
        <div className="toolbar-spacer" />
        {selection.length > 0 && (
          <>
            <span className="subtle">{selection.length} selected</span>
            <button className="ghost-button" onClick={() => void recycle(selection)} title="Move to the Recycle Bin">
              <Icon name="trash" />
              Recycle
            </button>
            <button
              className="ghost-button"
              onClick={() => void ignore(selection)}
              disabled={partsSelected}
              title={partsSelected ? "Only whole inbox items can be ignored" : "Hide from the inbox; stays on disk"}
            >
              <Icon name="eyeOff" />
              Ignore
            </button>
          </>
        )}
        <button className="icon-only" onClick={toggleInbox} aria-label="Close the inbox">
          <Icon name="chevronDown" />
        </button>
      </header>

      <div className="tray-body">
        {!settings?.inboxes.length ? (
          <div className="tray-empty">
            No inbox folders yet.{" "}
            <button className="link" onClick={() => openSettings(true)}>
              Add one in Settings
            </button>
          </div>
        ) : count === 0 && groups.every((g) => g.reachable) ? (
          <div className="tray-empty">Nothing waiting. New 3D files in {groups.map((g) => g.name).join(", ")} show up here.</div>
        ) : (
          groups.map((g) => (
            <div key={g.dir} className="tray-group">
              {(multiGroup || !g.reachable) && (
                <div className="tray-group-head" title={g.dir}>
                  {g.name}
                  {!g.reachable && <span className="warn-text"> · can't reach {g.dir}</span>}
                </div>
              )}
              <ul className="inbox-list">
                {g.items.map((item) => (
                  <Row key={item.path} item={item} />
                ))}
              </ul>
            </div>
          ))
        )}
      </div>
    </section>
  );
}

function Row({ item }: { item: InboxItem }) {
  const selection = useApp((s) => s.inboxSelection);
  const error = useApp((s) => s.itemErrors[item.path]);
  const previewed = useApp((s) => s.inboxPreview?.item === item.path && s.inboxPreview.rel === "");
  const { selectInboxItem, previewInbox, recycle, ignore } = useApp.getState();
  const [open, setOpen] = useState(false);
  const selected = selection.includes(item.path);
  const counts = summarize(item.files);
  const ref = useRef<HTMLLIElement>(null);
  const [visible, setVisible] = useState(false);
  useEffect(() => (ref.current ? observeVisible(ref.current, () => setVisible(true)) : undefined), []);
  const thumb = useThumb({ kind: "inbox", path: item.path, key: `inbox|${item.path}|${item.size}|${item.modified}` }, visible);

  return (
    <li
      ref={ref}
      className={`inbox-row ${selected ? "selected" : ""} ${previewed ? "previewed" : ""}`}
      data-inbox-item={item.name}
      onPointerDown={(e) => {
        if ((e.target as HTMLElement).closest("button")) return;
        const paths = selected ? selection : [item.path];
        startItemDrag(e, paths, item.name);
      }}
      onClick={(e) => {
        if (consumeDragClick() || (e.target as HTMLElement).closest("button")) return;
        const mode = e.shiftKey ? "range" : e.ctrlKey || e.metaKey ? "toggle" : "single";
        selectInboxItem(item.path, mode);
        // A plain click also shows it in the side panel, larger and in 3D.
        if (mode === "single") previewInbox({ item: item.path, rel: "" });
      }}
    >
      <div className="inbox-line">
        {item.kind === "file" ? (
          <span className="chevron-space" />
        ) : (
          <button className="icon-only small" onClick={() => setOpen(!open)} aria-label={open ? "Hide contents" : "Show contents"} aria-expanded={open}>
            <Icon name={open ? "chevronDown" : "chevronRight"} size={14} />
          </button>
        )}
        {thumb ? (
          <img className="inbox-thumb" src={thumb} alt="" draggable={false} />
        ) : (
          <span className={`kind-icon ${item.kind}`}>
            <Icon name={item.kind === "folder" ? "folder" : item.kind === "zip" ? "archive" : "cube"} size={16} />
          </span>
        )}
        <span className="inbox-name" title={item.path}>
          {item.name}
        </span>
        <span className="inbox-meta">
          {KIND_LABEL[item.kind]} · {counts} · {formatSize(item.size)} · {timeAgo(item.modified)}
        </span>
        <span className="row-actions">
          <button className="icon-only small" onClick={() => void recycle([item.path])} title="Move to the Recycle Bin" aria-label={`Recycle ${item.name}`}>
            <Icon name="trash" size={14} />
          </button>
          <button className="icon-only small" onClick={() => void ignore([item.path])} title="Ignore: hide from the inbox, keep on disk" aria-label={`Ignore ${item.name}`}>
            <Icon name="eyeOff" size={14} />
          </button>
        </span>
      </div>
      {error && (
        <div className="inbox-error">
          <Icon name="alert" size={13} /> {error}
        </div>
      )}
      {open && item.kind !== "file" && (
        // The parts take their own clicks and drags; the item's row mustn't see them.
        <div className="inbox-parts-wrap" onPointerDown={(e) => e.stopPropagation()} onClick={(e) => e.stopPropagation()}>
          <p className="parts-hint">
            {item.kind === "folder"
              ? "Drag a folder or file on its own to make it a model. Ctrl+click or Shift+click picks several."
              : "Extract the zip in Explorer to file its parts separately."}
          </p>
          <Parts item={item} parts={partsOf(item)} />
        </div>
      )}
    </li>
  );
}

function Parts({ item, parts }: { item: InboxItem; parts: Part[] }) {
  const order = parts.map((p) => partPath(item, p.rel));
  return (
    <ul className="inbox-parts">
      {parts.map((p) => (
        <PartRow key={p.rel} item={item} part={p} order={order} />
      ))}
    </ul>
  );
}

function PartRow({ item, part, order }: { item: InboxItem; part: Part; order: string[] }) {
  const selection = useApp((s) => s.inboxSelection);
  const error = useApp((s) => s.itemErrors[partPath(item, part.rel)]);
  const previewed = useApp((s) => s.inboxPreview?.item === item.path && s.inboxPreview.rel === part.rel);
  const { selectInboxItem, previewInbox } = useApp.getState();
  const [open, setOpen] = useState(false);
  const path = partPath(item, part.rel);
  const selected = selection.includes(path);
  // A zip's parts aren't paths on disk: listed, never filed on their own.
  const fileable = item.kind === "folder";
  const size = part.files.reduce((n, f) => n + f.size, 0);
  const ref = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
  useEffect(() => (ref.current && fileable ? observeVisible(ref.current, () => setVisible(true)) : undefined), [fileable]);
  const thumb = useThumb(fileable ? { kind: "inbox", path, key: `inbox|${path}|${size}|${item.modified}` } : null, visible);

  return (
    <li className={`inbox-part ${selected ? "selected" : ""} ${previewed ? "previewed" : ""}`} data-inbox-part={part.rel}>
      <div
        ref={ref}
        className={`part-line ${fileable ? "" : "static"}`}
        onPointerDown={(e) => {
          if (!fileable || (e.target as HTMLElement).closest("button")) return;
          startItemDrag(e, selected ? selection : [path], part.name);
        }}
        onClick={(e) => {
          if (consumeDragClick() || (e.target as HTMLElement).closest("button")) return;
          const mode = e.shiftKey ? "range" : e.ctrlKey || e.metaKey ? "toggle" : "single";
          // A zip's parts can't be selected, but can be looked at.
          if (fileable) selectInboxItem(path, mode, order);
          if (mode === "single") previewInbox({ item: item.path, rel: part.rel });
        }}
      >
        {part.dir ? (
          <button className="icon-only small" onClick={() => setOpen(!open)} aria-label={open ? `Hide ${part.name}` : `Show ${part.name}`} aria-expanded={open}>
            <Icon name={open ? "chevronDown" : "chevronRight"} size={14} />
          </button>
        ) : (
          <span className="chevron-space" />
        )}
        {thumb ? (
          <img className="part-thumb" src={thumb} alt="" draggable={false} />
        ) : (
          <span className={`kind-icon small ${part.dir ? "folder" : ""}`}>
            <Icon name={part.dir ? "folder" : "cube"} size={13} />
          </span>
        )}
        <span className="part-name" title={fileable ? path : part.rel}>
          {part.name}
        </span>
        <span className="inbox-meta">{part.dir ? summarize(part.files) : formatSize(size)}</span>
      </div>
      {error && (
        <div className="inbox-error part-error">
          <Icon name="alert" size={13} /> {error}
        </div>
      )}
      {open && part.dir && <Parts item={item} parts={part.children} />}
    </li>
  );
}
