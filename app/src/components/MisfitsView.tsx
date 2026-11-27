// What doesn't fit Library\Model: loose files in the root or a library, folders with no 3D files,
// and grouping folders. The tidy-up (a later milestone) proposes where each one goes.

import { useApp } from "../store";
import { formatSize } from "../api";
import { Icon } from "./Icon";

export function MisfitsView() {
  const misfits = useApp((s) => s.misfits);
  const { select } = useApp.getState();

  return (
    <div className="misfits">
      <p className="intro">
        The store is laid out as <code>Library\Model\</code>. These don't fit that yet. The tidy-up will propose a place
        for each; until then you can open the folders that are models and fix them by hand.
      </p>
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
