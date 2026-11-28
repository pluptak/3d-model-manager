// Sidebar: all models, libraries (the hidden one only while "Show hidden" is on), misfits, tags,
// and the store's status at the bottom.

import { useApp } from "../store";
import { Icon } from "./Icon";

export function Sidebar() {
  const libraries = useApp((s) => s.libraries);
  const view = useApp((s) => s.view);
  const misfits = useApp((s) => s.misfits);
  const tags = useApp((s) => s.tags);
  const activeTag = useApp((s) => s.tag);
  const status = useApp((s) => s.status);
  const scan = useApp((s) => s.scan);
  const inbox = useApp((s) => s.inbox);
  const inboxOpen = useApp((s) => s.inboxOpen);
  const dropHover = useApp((s) => s.dropHover);
  const trash = useApp((s) => s.trash);
  const orphans = useApp((s) => s.orphans);
  const { setView, setTag, openSettings, toggleInbox, createLibrary, renameLibrary, deleteLibrary, openMenu } = useApp.getState();

  const total = libraries.reduce((n, l) => n + l.modelCount, 0);
  const inboxCount = inbox.reduce((n, g) => n + g.items.length, 0);

  return (
    <nav className="sidebar" aria-label="Libraries">
      <div className="brand">
        <Icon name="cube" size={18} />
        <span>3D Model Manager</span>
      </div>

      <button className={`nav-item ${view.kind === "all" ? "active" : ""}`} onClick={() => setView({ kind: "all" })}>
        <Icon name="grid" />
        <span className="label">All models</span>
        <span className="count">{total}</span>
      </button>
      <button className={`nav-item ${inboxOpen ? "toggled" : ""}`} onClick={toggleInbox} aria-pressed={inboxOpen} data-nav="inbox">
        <Icon name="inbox" />
        <span className="label">Inbox</span>
        <span className={`count ${inboxCount ? "accent" : ""}`}>{inboxCount}</span>
      </button>

      <div className="nav-heading with-action">
        <span>Libraries</span>
        <button className="icon-only small" onClick={() => void createLibrary()} aria-label="New library" title="New library">
          <Icon name="plus" size={14} />
        </button>
      </div>
      {libraries.map((lib) => (
        <button
          key={lib.id}
          data-library={lib.name}
          data-drop={`library:${lib.id}`}
          className={`nav-item ${view.kind === "library" && view.id === lib.id ? "active" : ""} ${lib.hidden ? "hidden-lib" : ""} ${dropHover === `library:${lib.id}` ? "drop-hover" : ""}`}
          onClick={() => setView({ kind: "library", id: lib.id })}
          onContextMenu={(e) => {
            e.preventDefault();
            openMenu(e.clientX, e.clientY, [
              { label: "Rename…", disabled: lib.hidden, onSelect: () => void renameLibrary(lib.id, lib.name) },
              { label: "Delete", danger: true, disabled: lib.hidden, onSelect: () => void deleteLibrary(lib.id, lib.name) },
            ]);
          }}
        >
          <Icon name={lib.hidden ? "eyeOff" : "library"} />
          <span className="label">{lib.hidden ? "Hidden" : lib.name}</span>
          <span className="count">{lib.modelCount}</span>
        </button>
      ))}

      <div className="nav-heading">Store</div>
      {misfits.length > 0 && (
        <button className={`nav-item ${view.kind === "misfits" || view.kind === "tidy" ? "active" : ""}`} onClick={() => setView({ kind: "misfits" })}>
          <Icon name="alert" />
          <span className="label">Doesn't fit the layout</span>
          <span className="count warn">{misfits.length}</span>
        </button>
      )}
      {orphans.length > 0 && (
        <button className={`nav-item ${view.kind === "orphans" ? "active" : ""}`} onClick={() => setView({ kind: "orphans" })} data-nav="orphans">
          <Icon name="alert" />
          <span className="label">Orphaned</span>
          <span className="count warn">{orphans.length}</span>
        </button>
      )}
      <button className={`nav-item ${view.kind === "trash" ? "active" : ""}`} onClick={() => setView({ kind: "trash" })} data-nav="trash">
        <Icon name="trash" />
        <span className="label">Trash</span>
        <span className="count">{trash.length || ""}</span>
      </button>

      {tags.length > 0 && (
        <>
          <div className="nav-heading">Tags</div>
          <div className="tag-cloud">
            {tags.map((t) => (
              <button
                key={t.tag}
                className={`chip ${activeTag === t.tag ? "active" : ""}`}
                onClick={() => setTag(activeTag === t.tag ? null : t.tag)}
              >
                {t.tag}
                <span className="chip-count">{t.count}</span>
              </button>
            ))}
          </div>
        </>
      )}

      <div className="sidebar-foot">
        <div className={`store-state ${status?.storeReachable ? "ok" : "down"}`} title={status?.storeRoot ?? ""}>
          <span className="dot" />
          <span className="store-path">{status?.storeRoot}</span>
        </div>
        <div className="scan-line">
          {scan
            ? `Scanning… ${scan.models} models, ${scan.files} files${scan.hashed ? `, ${scan.hashed} hashed` : ""}`
            : status?.storeReachable
              ? lastScanText(status.lastScan?.finishedAt ?? null)
              : "Store unavailable"}
        </div>
        <button className="ghost-button" onClick={() => openSettings(true)}>
          <Icon name="settings" />
          Settings
        </button>
      </div>
    </nav>
  );
}

function lastScanText(finishedAt: number | null): string {
  if (!finishedAt) return "Not scanned yet";
  const mins = Math.round((Date.now() / 1000 - finishedAt) / 60);
  return mins < 1 ? "Scanned just now" : `Scanned ${mins} min ago`;
}
