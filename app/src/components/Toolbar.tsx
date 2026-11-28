// Toolbar: the view's title, search, type filter, active tag, "Show hidden" and rescan.

import { useEffect, useRef } from "react";
import { useApp } from "../store";
import { Icon } from "./Icon";

const KINDS: [string, string][] = [
  ["", "All types"],
  ["mesh", "Meshes (STL, OBJ, 3MF)"],
  ["gcode", "G-code"],
  ["cad", "CAD (STEP, F3D)"],
  ["source", "Source (Blend, SCAD)"],
  ["image", "Has photos"],
];

export function Toolbar() {
  const view = useApp((s) => s.view);
  const libraries = useApp((s) => s.libraries);
  const search = useApp((s) => s.search);
  const kind = useApp((s) => s.kind);
  const tag = useApp((s) => s.tag);
  const showHidden = useApp((s) => s.showHidden);
  const models = useApp((s) => s.models);
  const scan = useApp((s) => s.scan);
  const { setSearch, setKind, setTag, setShowHidden, rescan } = useApp.getState();
  const searchRef = useRef<HTMLInputElement>(null);

  // Ctrl+F focuses search; Escape clears it.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const library = view.kind === "library" ? libraries.find((l) => l.id === view.id) : undefined;
  const title =
    view.kind === "misfits"
      ? "Doesn't fit the layout"
      : view.kind === "trash"
        ? "Trash"
        : view.kind === "orphans"
          ? "Orphaned"
          : view.kind === "tidy"
          ? "Tidy up the store"
          : library
          ? library.hidden
            ? "Hidden"
            : library.name
          : "All models";
  const browsing = view.kind === "all" || view.kind === "library";

  return (
    <header className="toolbar">
      <div className="toolbar-row">
        <div className="toolbar-title">
          <h1>{title}</h1>
          {browsing && <span className="subtle">{models.length} models</span>}
        </div>

        {browsing && (
          <>
            <label className="search">
              <Icon name="search" />
              <input
                ref={searchRef}
                type="search"
                placeholder="Search names, files, tags, notes"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                onKeyDown={(e) => e.key === "Escape" && setSearch("")}
                aria-label="Search models"
              />
            </label>
            <select value={kind ?? ""} onChange={(e) => setKind(e.target.value || null)} aria-label="File type">
              {KINDS.map(([value, label]) => (
                <option key={value} value={value}>
                  {label}
                </option>
              ))}
            </select>
            {tag && (
              <button className="chip active" onClick={() => setTag(null)} title="Clear tag filter">
                <Icon name="tag" size={13} />
                {tag}
                <Icon name="x" size={13} />
              </button>
            )}
          </>
        )}

        <div className="toolbar-spacer" />

        <button
          className={`icon-button ${showHidden ? "on" : ""}`}
          onClick={() => setShowHidden(!showHidden)}
          aria-pressed={showHidden}
          title={showHidden ? "Hide the hidden library" : "Show the hidden library"}
        >
          <Icon name={showHidden ? "eye" : "eyeOff"} />
          <span>{showHidden ? "Showing hidden" : "Show hidden"}</span>
        </button>
        <button className="icon-button" onClick={() => void rescan()} disabled={!!scan} title="Rescan the store">
          <Icon name="refresh" className={scan ? "spin" : ""} />
          <span>{scan ? "Scanning" : "Rescan"}</span>
        </button>
      </div>
    </header>
  );
}
