// The model grid. Thumbnails arrive in a later milestone; until then each tile shows a placeholder
// built from the model's file kinds.

import { useApp } from "../store";
import type { ModelCard } from "../api";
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

  if (models.length === 0) {
    const filtered = search.trim() || tag || kind;
    return (
      <div className="empty">
        <Icon name={filtered ? "search" : "cube"} size={32} />
        <p>
          {scan
            ? "Scanning the store…"
            : filtered
              ? "No models match these filters."
              : view.kind === "library"
                ? "This library is empty. Drag inbox items onto it in the sidebar to file them here."
                : "No models in the store yet."}
        </p>
      </div>
    );
  }

  return (
    <div className="grid" role="list">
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
  return (
    <button
      role="listitem"
      className={`tile ${selected ? "selected" : ""} ${dropHover ? "drop-hover" : ""}`}
      onClick={onSelect}
      data-model={model.folder}
      data-drop={`model:${model.id}`}
    >
      <div className="thumb placeholder" style={{ ["--hue" as string]: hue(model.folder) }}>
        <Icon name="cube" size={34} />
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
