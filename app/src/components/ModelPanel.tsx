// The model panel: where it lives, its tags, source, designer and notes (saved on blur), and its
// files. The 3D viewer joins this panel in a later milestone.

import { useState } from "react";
import { useApp } from "../store";
import { api, formatSize, type FileRow, type ModelDetail } from "../api";
import { Icon } from "./Icon";
import { TagEditor } from "./TagEditor";

export function ModelPanel() {
  const detail = useApp((s) => s.detail);
  const { select } = useApp.getState();

  return (
    <aside className="panel" aria-label="Model details">
      {detail ? <PanelBody key={detail.id} detail={detail} /> : <div className="panel-loading" />}
      <button className="panel-close icon-only" onClick={() => void select(null)} aria-label="Close panel">
        <Icon name="x" />
      </button>
    </aside>
  );
}

function PanelBody({ detail }: { detail: ModelDetail }) {
  const allTags = useApp((s) => s.tags);
  const { saveMeta, saveTags, toast } = useApp.getState();
  const [sourceUrl, setSourceUrl] = useState(detail.sourceUrl);
  const [designer, setDesigner] = useState(detail.designer);
  const [notes, setNotes] = useState(detail.notes);

  const groups: [string, FileRow[]][] = [
    ["3D files", detail.files.filter((f) => ["mesh", "gcode", "cad", "source"].includes(f.kind))],
    ["Photos", detail.files.filter((f) => f.kind === "image")],
    ["Other files", detail.files.filter((f) => f.kind === "other")],
  ];

  return (
    <div className="panel-body">
      <div className="panel-head">
        <div className="panel-kicker">{detail.hidden ? "Hidden library" : detail.libraryName}</div>
        <h2 title={detail.folder}>{detail.folder}</h2>
        <div className="panel-actions">
          <button
            className="ghost-button"
            onClick={() => api.openInExplorer(detail.path).catch((e) => toast(String(e), "error"))}
          >
            <Icon name="folder" />
            Open folder
          </button>
        </div>
      </div>

      {detail.issue && (
        <div className="banner warn">
          <Icon name="alert" />
          {detail.issue}
        </div>
      )}

      <section className="field">
        <label>Tags</label>
        <TagEditor tags={detail.tags} suggestions={allTags.map((t) => t.tag)} onChange={(tags) => void saveTags(tags)} />
      </section>

      <section className="field">
        <label htmlFor="source-url">Source URL</label>
        <input
          id="source-url"
          type="url"
          placeholder="https://www.printables.com/model/…"
          value={sourceUrl}
          onChange={(e) => setSourceUrl(e.target.value)}
          onBlur={() => sourceUrl.trim() !== detail.sourceUrl && void saveMeta({ sourceUrl: sourceUrl.trim() })}
        />
      </section>

      <section className="field">
        <label htmlFor="designer">Designer</label>
        <input
          id="designer"
          placeholder="Who made it"
          value={designer}
          onChange={(e) => setDesigner(e.target.value)}
          onBlur={() => designer.trim() !== detail.designer && void saveMeta({ designer: designer.trim() })}
        />
      </section>

      <section className="field">
        <label htmlFor="notes">Notes</label>
        <textarea
          id="notes"
          rows={4}
          placeholder="Settings that worked, scale, supports, filament…"
          value={notes}
          onChange={(e) => setNotes(e.target.value)}
          onBlur={() => notes !== detail.notes && void saveMeta({ notes })}
        />
      </section>

      {groups
        .filter(([, files]) => files.length > 0)
        .map(([title, files]) => (
          <section key={title} className="files">
            <h3>
              {title} <span className="subtle">{files.length}</span>
            </h3>
            <ul>
              {files.map((f) => (
                <li key={f.relPath} title={f.relPath}>
                  <Icon name={f.kind === "image" ? "image" : f.kind === "other" ? "file" : f.kind === "gcode" ? "layers" : "cube"} size={14} />
                  <span className="file-name">{f.relPath}</span>
                  <span className="file-size">{formatSize(f.size)}</span>
                </li>
              ))}
            </ul>
          </section>
        ))}

      <div className="panel-path" title={detail.path}>
        {detail.path}
      </div>
    </div>
  );
}
