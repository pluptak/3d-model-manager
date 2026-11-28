// Settings (docs/spec.md, "Settings"). On first run it is the whole screen and asks only for the
// store folder and inboxes (Downloads prefilled); afterwards it is a dialog with everything.

import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { downloadDir } from "@tauri-apps/api/path";
import { errorText, useApp } from "../store";
import { api, backupLabel, formatSize, type BackupInfo, type IgnoredItem, type Settings } from "../api";
import { Icon } from "./Icon";

async function pickFolder(title: string): Promise<string | null> {
  const picked = await open({ directory: true, multiple: false, title });
  return typeof picked === "string" ? picked : null;
}

export function SettingsDialog({ firstRun = false }: { firstRun?: boolean }) {
  const current = useApp((s) => s.settings);
  const { saveSettings, openSettings } = useApp.getState();
  const [draft, setDraft] = useState<Settings>(() => current!);
  const [saving, setSaving] = useState(false);

  // First run: suggest the Downloads folder as the first inbox.
  useEffect(() => {
    if (!firstRun || draft.inboxes.length) return;
    downloadDir()
      .then((dir) => setDraft((d) => (d.inboxes.length ? d : { ...d, inboxes: [dir] })))
      .catch(() => {});
    // Runs once on mount.
  }, []);

  const update = (patch: Partial<Settings>) => setDraft((d) => ({ ...d, ...patch }));

  const submit = async () => {
    setSaving(true);
    // First run on a store that already has catalog backups (another PC, a reinstall): offer the
    // newest, before the first scan (docs/spec.md, "The catalog").
    if (firstRun && draft.storeRoot?.trim()) {
      const root = draft.storeRoot.trim();
      const latest = (await api.listBackups(root).catch(() => [] as BackupInfo[])).find((b) => !b.name.includes("before-restore"));
      if (latest) {
        const restore = await useApp.getState().ask({
          title: "This store has catalog backups",
          body: `Restore tags, notes, sources and covers from the latest backup (${backupLabel(latest.name)})? Otherwise the app starts with an empty catalog and only the files are scanned.`,
          confirmLabel: "Restore",
          cancelLabel: "Start empty",
        });
        if (restore) {
          try {
            await api.restoreBackup(latest.name, root);
          } catch (err) {
            useApp.getState().toast(errorText(err), "error");
          }
        }
      }
    }
    // Offer the tidy-up once the first scan is done.
    if (firstRun) useApp.setState({ offerTidy: true });
    if (!(await saveSettings(draft))) useApp.setState({ offerTidy: false });
    setSaving(false);
  };

  return (
    <div className={firstRun ? "first-run" : "modal-backdrop"} onMouseDown={(e) => !firstRun && e.target === e.currentTarget && openSettings(false)}>
      <div className="dialog" role="dialog" aria-modal="true" aria-labelledby="settings-title">
        <h2 id="settings-title">{firstRun ? "Set up 3D Model Manager" : "Settings"}</h2>
        {firstRun && (
          <p className="intro">
            Pick the folder that holds your libraries, usually a shared folder on your server such as{" "}
            <code>\\server\3d</code>. The app adds an <code>Unsorted</code> and a <code>_Hidden</code> folder there if they're
            missing, and doesn't move anything else.
          </p>
        )}

        <section className="field">
          <label htmlFor="store-root">Store folder</label>
          <div className="row">
            <input
              id="store-root"
              value={draft.storeRoot ?? ""}
              placeholder="\\server\3d"
              onChange={(e) => update({ storeRoot: e.target.value })}
            />
            <button
              className="ghost-button"
              onClick={async () => {
                const dir = await pickFolder("Choose the store folder");
                if (dir) update({ storeRoot: dir });
              }}
            >
              Browse…
            </button>
          </div>
        </section>

        <section className="field">
          <label>Inboxes</label>
          <p className="hint">Folders the app watches for new 3D files, such as your Downloads folder.</p>
          <ul className="path-list">
            {draft.inboxes.map((dir) => (
              <li key={dir}>
                <Icon name="folder" size={14} />
                <span>{dir}</span>
                <button
                  className="icon-only"
                  onClick={() => update({ inboxes: draft.inboxes.filter((d) => d !== dir) })}
                  aria-label={`Remove inbox ${dir}`}
                >
                  <Icon name="x" size={14} />
                </button>
              </li>
            ))}
          </ul>
          <button
            className="ghost-button"
            onClick={async () => {
              const dir = await pickFolder("Add an inbox folder");
              if (dir && !draft.inboxes.includes(dir)) update({ inboxes: [...draft.inboxes, dir] });
            }}
          >
            <Icon name="plus" />
            Add folder…
          </button>
        </section>

        {!firstRun && (
          <>
            <section className="field">
              <label htmlFor="slicer-path">Slicer</label>
              <div className="row">
                <input
                  aria-label="Slicer name"
                  className="narrow"
                  placeholder="Name, e.g. Bambu Studio"
                  value={draft.slicerName ?? ""}
                  onChange={(e) => update({ slicerName: e.target.value || null })}
                />
                <input
                  id="slicer-path"
                  placeholder="Path to the slicer's .exe"
                  value={draft.slicerPath ?? ""}
                  onChange={(e) => update({ slicerPath: e.target.value || null })}
                />
                <button
                  className="ghost-button"
                  onClick={async () => {
                    const picked = await open({ multiple: false, title: "Choose the slicer", filters: [{ name: "Programs", extensions: ["exe"] }] });
                    if (typeof picked === "string") update({ slicerPath: picked });
                  }}
                >
                  Browse…
                </button>
              </div>
            </section>

            <div className="field-row">
              <NumberField label="Keep trash for (days)" value={draft.trashDays} min={1} onChange={(trashDays) => update({ trashDays })} />
              <NumberField label="Catalog backups kept" value={draft.backupsKept} min={1} onChange={(backupsKept) => update({ backupsKept })} />
              <NumberField label="Rescan every (minutes)" value={draft.rescanMinutes} min={1} onChange={(rescanMinutes) => update({ rescanMinutes })} />
            </div>

            <BackupList />
            <IgnoredList />
          </>
        )}

        <div className="dialog-actions">
          {!firstRun && (
            <button className="ghost-button" onClick={() => openSettings(false)}>
              Cancel
            </button>
          )}
          <button className="primary" onClick={() => void submit()} disabled={saving || !draft.storeRoot?.trim()}>
            {firstRun ? "Start" : "Save"}
          </button>
        </div>
      </div>
    </div>
  );
}

/** Catalog backups in the store's _Backup folder: back up now, or restore one. */
function BackupList() {
  const [items, setItems] = useState<BackupInfo[] | null>(null);
  const { backupNow, restoreBackup, openSettings } = useApp.getState();
  const load = () => api.listBackups().then(setItems, () => setItems([]));
  useEffect(() => {
    void load();
    // Loads once when the dialog opens.
  }, []);

  return (
    <section className="field">
      <label>Catalog backups</label>
      <p className="hint">
        Tags, notes and the rest live only in the catalog, so it's copied to the store's <code>_Backup</code> folder whenever the
        app closes.
      </p>
      {items && items.length > 0 && (
        <ul className="path-list">
          {items.map((b) => (
            <li key={b.name} data-backup={b.name}>
              <span title={b.name}>
                {backupLabel(b.name)} <span className="subtle">· {formatSize(b.size)}</span>
              </span>
              <button
                className="ghost-button small"
                onClick={async () => {
                  if (await restoreBackup(b.name, backupLabel(b.name))) openSettings(false);
                }}
              >
                Restore
              </button>
            </li>
          ))}
        </ul>
      )}
      <button className="ghost-button" data-action="backup-now" onClick={async () => (await backupNow()) && void load()}>
        Back up now
      </button>
    </section>
  );
}

/** Inbox items hidden with Ignore; un-ignoring takes effect straight away. */
function IgnoredList() {
  const [items, setItems] = useState<IgnoredItem[] | null>(null);
  const { toast } = useApp.getState();
  const load = () =>
    api
      .listIgnored()
      .then(setItems)
      .catch((e) => toast(errorText(e), "error"));
  useEffect(() => {
    void load();
    // Loads once when the dialog opens.
  }, []);

  return (
    <section className="field">
      <label>Ignored inbox items</label>
      {items === null ? null : items.length === 0 ? (
        <p className="hint">Nothing ignored. Ignore hides an inbox item but leaves it on disk.</p>
      ) : (
        <ul className="path-list">
          {items.map((it) => (
            <li key={it.path}>
              <Icon name="eyeOff" size={14} />
              <span title={it.path}>{it.path}</span>
              <button
                className="ghost-button small"
                onClick={() =>
                  api
                    .unignore(it.path)
                    .then(load)
                    .catch((e) => toast(errorText(e), "error"))
                }
              >
                Un-ignore
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function NumberField({ label, value, min, onChange }: { label: string; value: number; min: number; onChange: (n: number) => void }) {
  return (
    <label className="field small">
      <span>{label}</span>
      <input type="number" min={min} value={value} onChange={(e) => onChange(Math.max(min, Number(e.target.value) || min))} />
    </label>
  );
}
