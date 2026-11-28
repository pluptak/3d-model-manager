// The model grid. Each tile asks for its cover thumbnail once it scrolls near the viewport
// (preview/thumbs.ts); until then, and for models with no cover, it shows a tinted placeholder.

import { useEffect, useRef, useState } from "react";
import { useApp } from "../store";
import { api, parseDropTarget, type ModelCard } from "../api";
import { observeVisible, useThumb } from "../preview/thumbs";
import { consumeDragClick, startPointerDrag } from "../drag";
import { modelMenu } from "../modelMenu";
import { Icon } from "./Icon";

const KIND_LABEL: Record<string, string> = { gcode: "G-code", cad: "CAD", source: "Source", image: "Photo" };

export function ModelGrid() {
  const models = useApp((s) => s.models);
  const view = useApp((s) => s.view);
  const selectedId = useApp((s) => s.selectedId);
  const search = useApp((s) => s.search);
  const tag = useApp((s) => s.tag);
  const kind = useApp((s) => s.kind);
  const scan = useApp((s) => s.scan);
  const dropHover = useApp((s) => s.dropHover);
  const { select } = useApp.getState();

  // In a library, the whole area takes drops: inbox items and Explorer files dropped between the
  // tiles file into the library, as on its sidebar entry; a tile still takes drops of its own.
  const libraryDrop = view.kind === "library" ? `library:${view.id}` : undefined;
  const dropArea = libraryDrop && dropHover === libraryDrop ? "drop-area" : "";

  if (models.length === 0) {
    const filtered = search.trim() || tag || kind;
    return (
      <div className={`empty ${dropArea}`} data-drop={libraryDrop}>
        <Icon name={filtered ? "search" : "cube"} size={32} />
        <p>
          {scan
            ? "Scanning the store…"
            : filtered
              ? "No models match these filters."
              : view.kind === "library"
                ? "This library is empty. Drag inbox items or files from Explorer here to file them."
                : "No models in the store yet."}
        </p>
      </div>
    );
  }

  return (
    <div className={`grid ${dropArea}`} role="list" data-drop={libraryDrop}>
      {models.map((m) => (
        <Tile
          key={m.id}
          model={m}
          selected={m.id === selectedId}
          dropHover={dropHover === `model:${m.id}`}
          showLibrary={view.kind !== "library"}
          onSelect={() => void select(m.id)}
        />
      ))}
    </div>
  );
}

function Tile({
  model,
  selected,
  dropHover,
  showLibrary,
  onSelect,
}: {
  model: ModelCard;
  selected: boolean;
  dropHover: boolean;
  showLibrary: boolean;
  onSelect: () => void;
}) {
  const extras = model.kinds.filter((k) => k !== "mesh" && k !== "other");
  const ref = useRef<HTMLButtonElement>(null);
  const [visible, setVisible] = useState(false);
  useEffect(() => (ref.current ? observeVisible(ref.current, () => setVisible(true)) : undefined), []);
  const url = useThumb({ kind: "model", id: model.id, key: model.thumbKey }, visible);
  const hidden = model.libraryName === "_Hidden";

  return (
    <button
      ref={ref}
      role="listitem"
      className={`tile ${selected ? "selected" : ""} ${dropHover ? "drop-hover" : ""}`}
      onClick={() => !consumeDragClick() && onSelect()}
      // Drag onto a library to move the model there, onto another model to merge it into that one,
      // or out of the window to drag its files out.
      onPointerDown={(e) =>
        startPointerDrag(e, {
          label: model.folder,
          accepts: (key) =>
            (key.startsWith("library:") && key !== `library:${model.libraryId}`) || (key.startsWith("model:") && key !== `model:${model.id}`),
          onDrop: (key) => {
            const target = parseDropTarget(key);
            if (target?.type === "library") void useApp.getState().moveModel(model.id, target.id);
            if (target?.type === "model") void useApp.getState().mergeModels({ id: model.id, folder: model.folder }, target.id);
          },
          dragOut: () => api.modelFilePaths(model.id, []),
        })
      }
      onContextMenu={(e) => {
        e.preventDefault();
        useApp.getState().openMenu(e.clientX, e.clientY, modelMenu({ id: model.id, folder: model.folder, libraryId: model.libraryId, hidden }));
      }}
      data-model={model.folder}
      data-drop={`model:${model.id}`}
    >
      <div
        className={`thumb ${url ? "has-image" : "placeholder"} ${url === undefined && visible ? "loading" : ""}`}
        style={{ ["--hue" as string]: hue(model.folder) }}
      >
        {url ? <img src={url} alt="" draggable={false} /> : <Icon name="cube" size={34} />}
        {model.issue && (
          <span className="issue-dot" title={model.issue}>
            <Icon name="alert" size={12} />
          </span>
        )}
      </div>
      <div className="tile-body">
        <div className="tile-name" title={model.folder}>
          {model.folder}
        </div>
        <div className="tile-meta">
          {showLibrary && <span>{model.libraryName === "_Hidden" ? "Hidden" : model.libraryName}</span>}
          <span>
            {model.threeDCount} {model.threeDCount === 1 ? "file" : "files"}
          </span>
          {extras.map((k) => (
            <span key={k} className="kind-badge">
              {KIND_LABEL[k] ?? k}
            </span>
          ))}
        </div>
      </div>
    </button>
  );
}

// A stable, muted hue per model name so placeholder tiles are told apart at a glance.
function hue(name: string): number {
  let h = 0;
  for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) % 360;
  return h;
}
