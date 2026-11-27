// The inbox tray, docked under the grid so items can be dropped on libraries in the sidebar and on
// model tiles above it (docs/spec.md, "Inboxes" and "Filing").

import { useEffect, useRef, useState } from "react";
import { useApp } from "../store";
import { formatSize, timeAgo, type InboxItem } from "../api";
import { consumeDragClick, startItemDrag } from "../drag";
import { observeVisible, useThumb } from "../preview/thumbs";
import { Icon } from "./Icon";

const KIND_LABEL = { file: "File", folder: "Folder", zip: "Zip" } as const;

export function InboxTray() {
  const groups = useApp((s) => s.inbox);
  const pending = useApp((s) => s.inboxPending);
  const selection = useApp((s) => s.inboxSelection);
  const filing = useApp((s) => s.filing);
  const settings = useApp((s) => s.settings);
  const { toggleInbox, recycle, ignore, openSettings } = useApp.getState();

  const count = groups.reduce((n, g) => n + g.items.length, 0);
  const multiGroup = groups.length > 1;

  return (
    <section className="tray" aria-label="Inbox">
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
            <button className="ghost-button" onClick={() => void ignore(selection)} title="Hide from the inbox; stays on disk">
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
  const { selectInboxItem, recycle, ignore } = useApp.getState();
  const [open, setOpen] = useState(false);
  const selected = selection.includes(item.path);
  const counts = summarize(item);
  const ref = useRef<HTMLLIElement>(null);
  const [visible, setVisible] = useState(false);
  useEffect(() => (ref.current ? observeVisible(ref.current, () => setVisible(true)) : undefined), []);
  const thumb = useThumb({ kind: "inbox", path: item.path, key: `inbox|${item.path}|${item.size}|${item.modified}` }, visible);

  return (
    <li
      ref={ref}
      className={`inbox-row ${selected ? "selected" : ""}`}
      data-inbox-item={item.name}
      onPointerDown={(e) => {
        if ((e.target as HTMLElement).closest("button")) return;
        const paths = selected ? selection : [item.path];
        startItemDrag(e, paths, item.name);
      }}
      onClick={(e) => {
        if (consumeDragClick() || (e.target as HTMLElement).closest("button")) return;
        selectInboxItem(item.path, e.shiftKey ? "range" : e.ctrlKey || e.metaKey ? "toggle" : "single");
      }}
    >
      <div className="inbox-line">
        <button className="icon-only small" onClick={() => setOpen(!open)} aria-label={open ? "Hide contents" : "Show contents"} aria-expanded={open}>
          <Icon name={open ? "chevronDown" : "chevronRight"} size={14} />
        </button>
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
      {open && (
        <ul className="inbox-files">
          {item.files.map((f) => (
            <li key={f.relPath}>
              <span>{f.relPath}</span>
              <span className="subtle">{formatSize(f.size)}</span>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

function summarize(item: InboxItem): string {
  const byExt = new Map<string, number>();
  for (const f of item.files) {
    const ext = f.relPath.split(".").pop()?.toUpperCase() ?? "";
    byExt.set(ext, (byExt.get(ext) ?? 0) + 1);
  }
  return [...byExt].map(([ext, n]) => `${n} ${ext}`).join(", ");
}
