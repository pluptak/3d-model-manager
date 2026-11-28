// An inbox item, or a part of one, in the side panel (docs/spec.md, "Inboxes"): a closer look before
// filing, with the 3D viewer and the list of its 3D files. Nothing here files or changes anything;
// the item is still dragged from the tray.

import { useState } from "react";
import { useApp } from "../store";
import { api, formatSize, timeAgo, type InboxItem, type InnerFile } from "../api";
import { MESH_EXTS } from "../preview/mesh";
import { summarize } from "../inboxParts";
import { Icon } from "./Icon";
import { ModelViewer } from "./ModelViewer";

/** More meshes than this are shown one at a time, by clicking them in the list. */
const MAX_SHOWN = 12;

const KIND_LABEL = { file: "File", folder: "Folder", zip: "Zip" } as const;

const extOf = (rel: string) => rel.split(".").pop()?.toLowerCase() ?? "";

export function InboxPanel() {
  const preview = useApp((s) => s.inboxPreview);
  const item = useApp((s) => s.inbox.flatMap((g) => g.items).find((i) => i.path === s.inboxPreview?.item));
  const { previewInbox } = useApp.getState();
  if (!preview || !item) return null;

  return (
    <aside className="panel" aria-label="Inbox item">
      <PanelBody key={`${item.path}|${preview.rel}|${item.modified}`} item={item} rel={preview.rel} />
      <button className="panel-close icon-only" onClick={() => previewInbox(null)} aria-label="Close panel">
        <Icon name="x" />
      </button>
    </aside>
  );
}

function PanelBody({ item, rel }: { item: InboxItem; rel: string }) {
  const { toast } = useApp.getState();
  const [selected, setSelected] = useState<string | null>(null);

  // The files of the item or of the part, with paths relative to what's shown.
  const prefix = rel ? `${rel}/` : "";
  const files: InnerFile[] = item.files
    .filter((f) => !rel || f.relPath === rel || f.relPath.startsWith(prefix))
    .map((f) => ({ ...f, relPath: f.relPath === rel ? (rel.split("/").pop() ?? rel) : f.relPath.slice(prefix.length) }));
  // A part that is one file is listed by its name, but read by its whole path.
  const filePart = !!rel && item.files.some((f) => f.relPath === rel);
  const full = (r: string) => (filePart ? rel : prefix + r);
  const name = rel ? (rel.split("/").pop() ?? rel) : item.name;
  const path = item.kind === "zip" || !rel ? item.path : `${item.path}\\${rel.replace(/\//g, "\\")}`;

  // Files directly in it first, then by name; the first dozen are shown together.
  const meshes = files
    .filter((f) => MESH_EXTS.includes(extOf(f.relPath)))
    .sort((a, b) => Number(a.relPath.includes("/")) - Number(b.relPath.includes("/")) || a.relPath.localeCompare(b.relPath, undefined, { numeric: true }));
  const shown = meshes.slice(0, MAX_SHOWN).map((f) => f.relPath);
  if (selected && !shown.includes(selected) && meshes.some((f) => f.relPath === selected)) shown.push(selected);
  const size = files.reduce((n, f) => n + f.size, 0);

  return (
    <div className="panel-body">
      <div className="panel-head">
        <div className="panel-kicker">Inbox · {rel ? `in ${item.name}` : KIND_LABEL[item.kind]}</div>
        <h2 title={name}>{name}</h2>
        <div className="panel-actions">
          <button className="ghost-button" onClick={() => api.showInExplorer(path).catch((e) => toast(String(e), "error"))}>
            <Icon name="folder" />
            Show in Explorer
          </button>
        </div>
      </div>

      <ModelViewer
        viewId={`inbox:${item.path}|${rel}`}
        shown={shown.map((r) => ({ rel: r, unit: null }))}
        load={(r) => api.readSource({ type: "inbox", path: item.path, inner: full(r) })}
        selected={selected}
      />

      {meshes.length > MAX_SHOWN && (
        <p className="panel-note">
          Showing {MAX_SHOWN} of {meshes.length} meshes. Click a file to see it.
        </p>
      )}

      <p className="panel-note">
        {summarize(files)} · {formatSize(size)} · {timeAgo(item.modified)}. Drag it from the inbox onto a library to file it, or onto a
        model to add to it.
      </p>

      <section className="files">
        <h3>
          3D files <span className="subtle">{files.length}</span>
        </h3>
        <ul>
          {files.map((f) => (
            <li
              key={f.relPath}
              title={f.relPath}
              data-file={f.relPath}
              className={`file-row ${selected === f.relPath ? "selected" : ""}`}
              onClick={() => setSelected(selected === f.relPath ? null : f.relPath)}
            >
              <Icon name={f.kind === "gcode" ? "layers" : "cube"} size={14} />
              <span className="file-name">{f.relPath}</span>
              <span className="file-size">{formatSize(f.size)}</span>
            </li>
          ))}
        </ul>
      </section>

      <div className="panel-path" title={path}>
        {path}
      </div>
    </div>
  );
}
