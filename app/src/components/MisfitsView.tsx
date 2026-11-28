// What doesn't fit Library\Model: loose files in the root or a library, folders with no 3D files,
// and grouping folders. "Tidy up…" opens the tidy-up's review (TidyView).

import { useApp } from "../store";
import { formatSize } from "../api";
import { Icon } from "./Icon";

export function MisfitsView() {
  const misfits = useApp((s) => s.misfits);
  const { select, setView } = useApp.getState();

  return (
    <div className="misfits">
      <div className="trash-head">
        <p className="intro">
          The store is laid out as <code>Library\Model\</code>. These don't fit that yet. The tidy-up proposes a place for each
          model and loose file, and you review every move before anything changes. Folders with no 3D files are left for you to
          sort out.
        </p>
        <button className="primary" onClick={() => setView({ kind: "tidy" })} data-action="tidy">
          Tidy up…
        </button>
      </div>
      <table>
        <thead>
          <tr>
            <th>Path</th>
            <th>Why</th>
            <th className="num">Size</th>
          </tr>
        </thead>
        <tbody>
          {misfits.map((m) => (
            <tr key={m.relPath} className={m.modelId ? "clickable" : ""} onClick={() => m.modelId && void select(m.modelId)}>
              <td>
                <Icon name={m.modelId ? "folder" : "file"} size={14} /> {m.relPath}
              </td>
              <td className="subtle">{m.reason}</td>
              <td className="num subtle">{m.size ? formatSize(m.size) : ""}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
