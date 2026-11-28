// Picks a model in the store (for "Reattach to…"): type to search, click to choose.

import { useEffect, useRef, useState } from "react";
import { useApp } from "../store";
import { api, libraryLabel, type ModelCard } from "../api";

export function ModelPicker() {
  const picker = useApp((s) => s.picker);
  const showHidden = useApp((s) => s.showHidden);
  const [search, setSearch] = useState("");
  const [models, setModels] = useState<ModelCard[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!picker) return;
    setSearch("");
    setTimeout(() => inputRef.current?.focus(), 0);
  }, [picker]);

  useEffect(() => {
    if (!picker) return;
    const t = setTimeout(() => {
      void api
        .listModels({ search: search.trim() || null, includeHidden: showHidden })
        .then((m) => setModels(m.slice(0, 60)))
        .catch(() => setModels([]));
    }, 120);
    return () => clearTimeout(t);
  }, [picker, search, showHidden]);

  if (!picker) return null;
  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && picker.resolve(null)}>
      <div className="dialog narrow" role="dialog" aria-modal="true" aria-labelledby="picker-title" onKeyDown={(e) => e.key === "Escape" && picker.resolve(null)}>
        <h2 id="picker-title">{picker.title}</h2>
        <input ref={inputRef} className="dialog-input" placeholder="Search models" value={search} onChange={(e) => setSearch(e.target.value)} />
        <ul className="picker-list">
          {models.map((m) => (
            <li key={m.id}>
              <button onClick={() => picker.resolve(m.id)} data-pick={m.folder}>
                <b>{m.folder}</b>
                <span className="subtle">{libraryLabel(m.libraryName)}</span>
              </button>
            </li>
          ))}
          {!models.length && <li className="subtle picker-empty">No models match.</li>}
        </ul>
        <div className="dialog-actions">
          <button className="ghost-button" onClick={() => picker.resolve(null)}>
            Cancel
          </button>
        </div>
      </div>
    </div>
  );
}
