// The tidy-up's review (docs/spec.md, "Tidying up the existing store"): every proposed move, grouped
// by the library it goes to, each with a checkbox, all ticked. Running it shows progress over the
// whole window (nothing else may change the store meanwhile), then a summary with the log's name.

import { useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { errorText, useApp } from "../store";
import { api, libraryLabel, type TidyMove, type TidyProgress, type TidyResult } from "../api";
import { Icon } from "./Icon";

const keyOf = (m: TidyMove) => `${m.kind}:${m.from}:${m.files.join("|")}`;
const shown = (rel: string) => rel.replaceAll("/", "\\");

/** What moves, as a path in the store. Loose files list their 3D files first. */
function fromLabel(m: TidyMove): string {
  if (m.kind === "nested" || m.kind === "libraryModel") return shown(m.from);
  return m.from ? `${shown(m.from)}\\${m.files[0]}` : m.files[0];
}

export function TidyView() {
  const showHidden = useApp((s) => s.showHidden);
  const storeRoot = useApp((s) => s.settings?.storeRoot ?? "");
  const { setView, toast, refresh } = useApp.getState();
  const [moves, setMoves] = useState<TidyMove[] | null>(null);
  const [unticked, setUnticked] = useState<Set<string>>(new Set());
  const [progress, setProgress] = useState<TidyProgress | null>(null);
  const [result, setResult] = useState<TidyResult | null>(null);

  const load = () => {
    setMoves(null);
    setUnticked(new Set());
    api.planTidy(showHidden).then((plan) => setMoves(plan.moves), (e) => {
      toast(errorText(e), "error");
      setMoves([]);
    });
  };
  useEffect(load, [showHidden]);

  const groups = useMemo(() => {
    const out = new Map<string, TidyMove[]>();
    for (const m of moves ?? []) out.set(m.library, [...(out.get(m.library) ?? []), m]);
    return [...out.entries()];
  }, [moves]);

  const ticked = (moves ?? []).filter((m) => !unticked.has(keyOf(m)));
  const toggle = (m: TidyMove) =>
    setUnticked((prev) => {
      const next = new Set(prev);
      if (next.has(keyOf(m))) next.delete(keyOf(m));
      else next.add(keyOf(m));
      return next;
    });

  const run = async () => {
    setProgress({ done: 0, total: ticked.length, current: "" });
    const unlisten = await listen<TidyProgress>("tidy-progress", (e) => setProgress(e.payload));
    try {
      setResult(await api.runTidy(ticked));
    } catch (err) {
      toast(errorText(err), "error");
    } finally {
      unlisten();
      setProgress(null);
      void refresh();
    }
  };

  if (result) return <TidySummary result={result} storeRoot={storeRoot} onDone={() => setView({ kind: "all" })} onAgain={() => (setResult(null), load())} />;

  return (
    <div className="tidy">
      <p className="intro">
        The store is laid out as <code>Library\Model\</code>. These moves would fit what doesn't yet. Each is a rename on the
        share: nothing is copied or deleted, and folders left empty are removed. Untick what you disagree with, then run it.
        Every move is logged to <code>_Backup</code>.
      </p>

      {moves === null ? (
        <div className="empty">
          <Icon name="refresh" size={28} />
          <p>Looking through the store…</p>
        </div>
      ) : moves.length === 0 ? (
        <div className="empty" data-tidy="nothing">
          <Icon name="library" size={32} />
          <p>Nothing to tidy: every model is a folder directly inside a library.</p>
        </div>
      ) : (
        <>
          {groups.map(([library, list]) => (
            <section key={library} className="tidy-group">
              <h3>
                {libraryLabel(library)} <span className="subtle">{list.length === 1 ? "1 move" : `${list.length} moves`}</span>
              </h3>
              <ul className="tidy-list">
                {list.map((m) => (
                  <li key={keyOf(m)} className={`tidy-move ${unticked.has(keyOf(m)) ? "off" : ""}`} data-move={fromLabel(m)}>
                    <label>
                      <input type="checkbox" checked={!unticked.has(keyOf(m))} onChange={() => toggle(m)} />
                      <span className="tidy-body">
                        <span className="tidy-from">
                          <Icon name={m.kind === "loose" || m.kind === "root" ? "file" : "folder"} size={14} />
                          {fromLabel(m)}
                          {m.files.length > 1 && <span className="subtle"> with {m.files.slice(1).join(", ")}</span>}
                          {m.kind === "root" && <span className="subtle"> (in the store folder)</span>}
                        </span>
                        <span className="tidy-to">
                          <Icon name="chevronRight" size={14} />
                          <b>
                            {libraryLabel(m.library)}\{m.folder}
                          </b>
                          {m.renamed && <span className="kind-badge">name taken</span>}
                          {m.tags.map((t) => (
                            <span key={t} className="chip">
                              +{t}
                            </span>
                          ))}
                        </span>
                        {m.kind === "libraryModel" && (
                          <span className="tidy-flag">
                            <Icon name="alert" size={14} />
                            Looks like a model, not a library: it holds 3D files but no model folders. Untick it if it's a library.
                          </span>
                        )}
                      </span>
                    </label>
                  </li>
                ))}
              </ul>
            </section>
          ))}
          <div className="tidy-bar">
            <span className="subtle">
              {ticked.length} of {moves.length} moves ticked
            </span>
            <button className="ghost-button" onClick={() => setView({ kind: "misfits" })}>
              Cancel
            </button>
            <button className="primary" onClick={() => void run()} disabled={!ticked.length} data-action="run-tidy">
              {ticked.length === 1 ? "Run 1 move" : `Run ${ticked.length} moves`}
            </button>
          </div>
        </>
      )}

      {progress && (
        <div className="modal-backdrop">
          <div className="dialog narrow tidy-progress" role="dialog" aria-modal="true" aria-labelledby="tidy-progress-title">
            <h2 id="tidy-progress-title">Tidying up…</h2>
            <div className="progress-track">
              <div className="progress-fill" style={{ width: `${progress.total ? (100 * progress.done) / progress.total : 0}%` }} />
            </div>
            <p className="subtle">
              {progress.current
                ? `Moving ${Math.min(progress.done + 1, progress.total)} of ${progress.total}: ${progress.current}`
                : "Updating the catalog…"}
            </p>
          </div>
        </div>
      )}
    </div>
  );
}

function TidySummary({ result, storeRoot, onDone, onAgain }: { result: TidyResult; storeRoot: string; onDone: () => void; onAgain: () => void }) {
  const total = result.moved + result.failed.length;
  return (
    <div className="tidy">
      <div className="tidy-summary" data-tidy="summary">
        <h2>{result.failed.length ? `Moved ${result.moved} of ${total}` : result.moved === 1 ? "Moved 1 model" : `Moved ${result.moved} models`}</h2>
        {result.removedFolders > 0 && (
          <p>{result.removedFolders === 1 ? "Removed 1 folder left empty." : `Removed ${result.removedFolders} folders left empty.`}</p>
        )}
        {result.renamed.length > 0 && (
          <>
            <h3>Saved under another name, because the name was still taken</h3>
            <ul>
              {result.renamed.map((r) => (
                <li key={r.from}>
                  {r.from} → <b>{libraryLabel(r.library)}\{r.folder}</b>
                </li>
              ))}
            </ul>
          </>
        )}
        {result.failed.length > 0 && (
          <>
            <h3>Not moved</h3>
            <ul className="tidy-failed">
              {result.failed.map((f) => (
                <li key={f.from}>
                  <b>{f.from}</b>: {f.error}
                </li>
              ))}
            </ul>
          </>
        )}
        {result.warnings.map((w) => (
          <p key={w} className="tidy-flag">
            <Icon name="alert" size={14} /> {w}
          </p>
        ))}
        <p className="subtle">
          Every move is listed in <code>{result.log}</code>, so any of them can be undone by hand.
        </p>
        <div className="dialog-actions">
          <button className="ghost-button" onClick={() => void api.openInExplorer(`${storeRoot}\\_Backup`)}>
            <Icon name="external" />
            Show the log
          </button>
          {result.failed.length > 0 && (
            <button className="ghost-button" onClick={onAgain}>
              Plan again
            </button>
          )}
          <button className="primary" onClick={onDone} data-action="tidy-done">
            Done
          </button>
        </div>
      </div>
    </div>
  );
}
