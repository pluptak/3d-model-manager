// Orphaned models (docs/spec.md, "Renames and moves done in Explorer"): models whose folder is gone,
// still holding their tags and notes. Each can be reattached to the suggested model (one that has at
// least half its files), to a model you pick, or forgotten.

import { useApp } from "../store";
import { libraryLabel, timeAgo } from "../api";
import { Icon } from "./Icon";

export function OrphansView() {
  const orphans = useApp((s) => s.orphans);
  const { reattachOrphan, pickAndReattach, dropOrphan } = useApp.getState();

  return (
    <div className="orphans">
      <p className="intro">
        These models' folders are gone from the store, perhaps renamed, moved or deleted outside the app. The catalog still
        holds their tags and notes. Reattach each one to where its files are now, or forget it.
      </p>
      <ul className="orphan-list">
        {orphans.map((o) => (
          <li key={o.modelId} className="orphan" data-orphan={o.folder}>
            <div className="orphan-main">
              <div className="orphan-name">
                <Icon name="alert" size={14} />
                <b>{o.folder}</b>
                <span className="subtle">
                  was in {libraryLabel(o.libraryName)}
                  {o.missingSince ? `, gone since ${timeAgo(o.missingSince * 1000)}` : ""}
                </span>
              </div>
              <div className="orphan-meta">
                {o.tags.map((t) => (
                  <span key={t} className="chip">
                    {t}
                  </span>
                ))}
                {o.hasNotes && <span className="kind-badge">Notes</span>}
                {!o.tags.length && !o.hasNotes && <span className="subtle">No tags or notes</span>}
              </div>
              {o.suggestion && (
                <div className="orphan-suggestion">
                  Looks like <b>{o.suggestion.folder}</b> in {libraryLabel(o.suggestion.libraryName)}: {o.suggestion.matched} of its{" "}
                  {o.threeDCount} 3D files are there.
                </div>
              )}
            </div>
            <div className="orphan-actions">
              {o.suggestion && (
                <button className="primary small" onClick={() => void reattachOrphan(o, o.suggestion!.modelId)} data-action="reattach-suggested">
                  Reattach to {o.suggestion.folder}
                </button>
              )}
              <button className="ghost-button small" onClick={() => void pickAndReattach(o)} data-action="reattach-pick">
                Reattach to…
              </button>
              <button className="ghost-button small danger-text" onClick={() => void dropOrphan(o)} data-action="forget">
                Forget
              </button>
            </div>
          </li>
        ))}
      </ul>
    </div>
  );
}
