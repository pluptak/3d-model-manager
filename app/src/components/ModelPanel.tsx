// The model panel: the 3D viewer, where the model lives, its tags, source, designer and notes (saved
// on blur), G-code print info, and its files. Clicking a file highlights it in the viewer (and shows
// it there when it's in a subfolder); the pin sets it as the model's cover. Files are ticked to be
// dragged together: onto a library (a new model) or another model (docs/spec.md, "Splitting a
// model"), or out of the window as copies.

import { useCallback, useEffect, useRef, useState } from "react";
import { useApp } from "../store";
import { api, formatSize, type FileRow, type ModelDetail } from "../api";
import { Icon } from "./Icon";
import { TagEditor } from "./TagEditor";
import { ModelViewer } from "./ModelViewer";
import { GcodeCard } from "./GcodeCard";
import { MESH_EXTS } from "../preview/mesh";
import { consumeDragClick, startPointerDrag } from "../drag";
import { modelMenu } from "../modelMenu";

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

const COVERABLE = ["image", "mesh", "gcode", "cad", "source"];

const extOf = (rel: string) => rel.split(".").pop()?.toLowerCase() ?? "";

type MetaField = "notes" | "sourceUrl" | "designer";

/**
 * A text field that can't lose what was typed: it saves 0.8 s after typing stops, on blur, and on
 * unmount (switching models mid-edit), always from the latest value held in a ref, never from a
 * render's possibly stale closure, and always for the model it was opened on.
 */
function useAutosave(modelId: number, field: MetaField, initial: string) {
  const [value, setValue] = useState(initial);
  const latest = useRef(initial);
  const saved = useRef(initial);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const flush = useCallback(() => {
    clearTimeout(timer.current);
    const v = field === "notes" ? latest.current : latest.current.trim();
    if (v !== saved.current) {
      saved.current = v;
      void useApp.getState().saveMeta(modelId, { [field]: v });
    }
  }, [modelId, field]);

  useEffect(() => flush, [flush]);

  return {
    value,
    onChange: (e: { target: { value: string } }) => {
      setValue(e.target.value);
      latest.current = e.target.value;
      clearTimeout(timer.current);
      timer.current = setTimeout(flush, 800);
    },
    onBlur: flush,
  };
}

function PanelBody({ detail }: { detail: ModelDetail }) {
  const allTags = useApp((s) => s.tags);
  const { saveTags, setCover, setFileUnit, toast, openInSlicer, openMenu, fetchSource, splitFiles } = useApp.getState();
  const [fetching, setFetching] = useState(false);
  const sourceUrl = useAutosave(detail.id, "sourceUrl", detail.sourceUrl);
  const designer = useAutosave(detail.id, "designer", detail.designer);
  const notes = useAutosave(detail.id, "notes", detail.notes);
  const [selected, setSelected] = useState<string | null>(null);
  const [ticked, setTicked] = useState<Set<string>>(() => new Set());
  const toggleTick = (rel: string) => {
    const next = new Set(ticked);
    if (next.has(rel)) next.delete(rel);
    else next.add(rel);
    setTicked(next);
  };

  const groups: [string, FileRow[]][] = [
    ["3D files", detail.files.filter((f) => ["mesh", "gcode", "cad", "source"].includes(f.kind))],
    ["Photos", detail.files.filter((f) => f.kind === "image")],
    ["Other files", detail.files.filter((f) => f.kind === "other")],
  ];
  const gcodes = detail.files.filter((f) => f.kind === "gcode");

  return (
    <div className="panel-body">
      <div className="panel-head">
        <div className="panel-kicker">{detail.hidden ? "Hidden library" : detail.libraryName}</div>
        <h2 title={detail.folder}>{detail.folder}</h2>
        <div className="panel-actions">
          <button
            className="ghost-button"
            onClick={() => void openInSlicer(detail.id, selected ? [selected] : [])}
            title={selected ? `Open ${selected} in the slicer` : "Open the model's 3D files in the slicer"}
          >
            <Icon name="external" />
            Open in slicer
          </button>
          <button
            className="ghost-button"
            onClick={() => api.openInExplorer(detail.path).catch((e) => toast(String(e), "error"))}
          >
            <Icon name="folder" />
            Open folder
          </button>
          <button
            className="ghost-button"
            aria-label="More actions"
            title="Rename, move, hide or delete"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              openMenu(r.left, r.bottom + 4, modelMenu({ id: detail.id, folder: detail.folder, libraryId: detail.libraryId, hidden: detail.hidden }));
            }}
          >
            <Icon name="more" />
          </button>
        </div>
      </div>

      <ModelViewer
        viewId={`model:${detail.id}`}
        // Every mesh directly in the folder, plus a file from a subfolder while it's selected.
        shown={detail.files
          .filter((f) => f.kind === "mesh" && MESH_EXTS.includes(extOf(f.relPath)) && (!f.relPath.includes("/") || f.relPath === selected))
          .map((f) => ({ rel: f.relPath, unit: f.unit }))}
        load={(rel) => api.readSource({ type: "store", modelId: detail.id, rel })}
        selected={selected}
        onUnit={(rel, unit) => void setFileUnit(rel, unit)}
      />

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
        <div className="input-with-button">
          <input id="source-url" type="url" placeholder="https://www.printables.com/model/…" {...sourceUrl} />
          <button
            className="ghost-button"
            disabled={fetching || !/^https?:\/\/\S+\.\S+/i.test(sourceUrl.value.trim())}
            title="Read the title, designer, tags and description from this page, to review before saving"
            onClick={() => {
              setFetching(true);
              void fetchSource(detail.id, sourceUrl.value.trim()).finally(() => setFetching(false));
            }}
            data-action="fetch-source"
          >
            <Icon name={fetching ? "refresh" : "download"} />
            {fetching ? "Fetching…" : "Fetch details"}
          </button>
        </div>
      </section>

      <section className="field">
        <label htmlFor="designer">Designer</label>
        <input id="designer" placeholder="Who made it" {...designer} />
      </section>

      <section className="field">
        <label htmlFor="notes">Notes</label>
        <textarea id="notes" rows={4} placeholder="Settings that worked, scale, supports, filament…" {...notes} />
      </section>

      {gcodes.length > 0 && (
        <section className="files">
          <h3>Print info</h3>
          {gcodes.map((g) => (
            <GcodeCard key={g.relPath} modelId={detail.id} rel={g.relPath} />
          ))}
        </section>
      )}

      {ticked.size > 0 && (
        <div className="pick-bar" role="status">
          <span>
            <b>{ticked.size}</b> {ticked.size === 1 ? "file" : "files"} picked. Drag {ticked.size === 1 ? "it" : "them"} onto a library to make a new
            model, or onto a model to move {ticked.size === 1 ? "it" : "them"} there.
          </span>
          <button className="link" onClick={() => setTicked(new Set())}>
            Clear
          </button>
        </div>
      )}

      {groups
        .filter(([, files]) => files.length > 0)
        .map(([title, files]) => (
          <section key={title} className={`files ${ticked.size ? "picking" : ""}`}>
            <h3>
              {title} <span className="subtle">{files.length}</span>
            </h3>
            <ul>
              {files.map((f) => {
                const isCover = detail.cover === f.relPath;
                return (
                  <li
                    key={f.relPath}
                    title={f.relPath}
                    data-file={f.relPath}
                    className={`file-row ${selected === f.relPath ? "selected" : ""}`}
                    onClick={() => !consumeDragClick() && setSelected(selected === f.relPath ? null : f.relPath)}
                    // Drag the file, or every ticked file when it's one of them: onto a library or
                    // another model to move them there, or out of the window as copies.
                    onPointerDown={(e) => {
                      if ((e.target as HTMLElement).closest("button, input")) return;
                      const rels = ticked.has(f.relPath) ? [...ticked] : [f.relPath];
                      startPointerDrag(e, {
                        label: rels.length === 1 ? f.relPath : `${rels.length} files`,
                        accepts: (key) => key.startsWith("library:") || (key.startsWith("model:") && key !== `model:${detail.id}`),
                        onDrop: (key) => void splitFiles(detail, rels, key),
                        dragOut: { modelId: detail.id, rels },
                      });
                    }}
                  >
                    <input
                      type="checkbox"
                      className="file-tick"
                      checked={ticked.has(f.relPath)}
                      onChange={() => toggleTick(f.relPath)}
                      onClick={(e) => e.stopPropagation()}
                      aria-label={`Pick ${f.relPath}`}
                    />
                    <Icon name={f.kind === "image" ? "image" : f.kind === "other" ? "file" : f.kind === "gcode" ? "layers" : "cube"} size={14} />
                    <span className="file-name">{f.relPath}</span>
                    {isCover && <span className="cover-badge">Cover</span>}
                    <span className="file-size">{formatSize(f.size)}</span>
                    {COVERABLE.includes(f.kind) && (
                      <button
                        className={`icon-only small pin ${isCover ? "on" : ""}`}
                        title={isCover ? "Stop using as the cover" : "Use as the cover"}
                        aria-label={isCover ? `Unpin ${f.relPath} as cover` : `Use ${f.relPath} as cover`}
                        onClick={(e) => {
                          e.stopPropagation();
                          void setCover(isCover ? null : f.relPath);
                        }}
                      >
                        <Icon name="pin" size={13} />
                      </button>
                    )}
                  </li>
                );
              })}
            </ul>
          </section>
        ))}

      <div className="panel-path" title={detail.path}>
        {detail.path}
      </div>
    </div>
  );
}
