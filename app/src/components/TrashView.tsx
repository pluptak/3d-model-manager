// The trash (docs/spec.md, "Deleting and the trash"): deleted models wait in the store's _Trash
// folder, can be restored to their library, and are removed for good after the retention period
// (checked when the app starts) or with "Empty trash now".

import { useApp } from "../store";
import { libraryLabel, timeAgo } from "../api";
import { Icon } from "./Icon";

export function TrashView() {
  const trash = useApp((s) => s.trash);
  const days = useApp((s) => s.settings?.trashDays ?? 30);
  const { restoreModel, emptyTrash } = useApp.getState();

  return (
    <div className="trash">
      <div className="trash-head">
        <p className="intro">
          Deleted models wait here, in the store's <code>_Trash</code> folder. Models deleted more than {days} days ago are
          removed for good when the app starts.
        </p>
        <button className="ghost-button danger-text" onClick={() => void emptyTrash()} disabled={!trash.length}>
          <Icon name="trash" />
          Empty trash now
        </button>
      </div>
      {trash.length === 0 ? (
        <div className="empty">
          <Icon name="trash" size={32} />
          <p>The trash is empty.</p>
        </div>
      ) : (
        <table>
          <thead>
            <tr>
              <th>Model</th>
              <th>From</th>
              <th>Deleted</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {trash.map((t) => (
              <tr key={t.modelId} data-trash={t.folder}>
                <td>
                  <Icon name="folder" size={14} /> {t.folder}
                </td>
                <td className="subtle">{libraryLabel(t.libraryName)}</td>
                <td className="subtle">{timeAgo(t.trashedAt * 1000)}</td>
                <td className="num">
                  <button className="ghost-button small" onClick={() => void restoreModel(t.modelId)}>
                    Restore
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}
