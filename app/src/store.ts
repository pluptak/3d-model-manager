// The app's UI state (zustand). The Rust side is the source of truth: this holds what the current
// view shows and re-fetches it after anything changes.
//
// `showHidden` is deliberately in-memory only: it is off on every launch (docs/spec.md, "The hidden
// library"), and every query passes it as includeHidden so the backend does the filtering.

import { create } from "zustand";
import { listen } from "@tauri-apps/api/event";
import {
  api,
  type Library,
  type Misfit,
  type ModelCard,
  type ModelDetail,
  type ScanFinished,
  type ScanProgress,
  type Settings,
  type Status,
  type TagCount,
} from "./api";

export type View = { kind: "all" } | { kind: "library"; id: number } | { kind: "misfits" };

type Toast = { id: number; text: string; tone: "info" | "error" };

type AppState = {
  booted: boolean;
  settings: Settings | null;
  status: Status | null;
  libraries: Library[];
  models: ModelCard[];
  tags: TagCount[];
  misfits: Misfit[];
  view: View;
  search: string;
  tag: string | null;
  kind: string | null;
  showHidden: boolean;
  selectedId: number | null;
  detail: ModelDetail | null;
  scan: ScanProgress | null;
  settingsOpen: boolean;
  toasts: Toast[];

  boot: () => Promise<void>;
  refresh: () => Promise<void>;
  setView: (view: View) => void;
  setSearch: (search: string) => void;
  setTag: (tag: string | null) => void;
  setKind: (kind: string | null) => void;
  setShowHidden: (on: boolean) => void;
  select: (id: number | null) => Promise<void>;
  saveMeta: (patch: { notes?: string; sourceUrl?: string; designer?: string }) => Promise<void>;
  saveTags: (tags: string[]) => Promise<void>;
  saveSettings: (settings: Settings) => Promise<boolean>;
  rescan: () => Promise<void>;
  openSettings: (open: boolean) => void;
  toast: (text: string, tone?: Toast["tone"]) => void;
};

let toastSeq = 0;
let searchTimer: ReturnType<typeof setTimeout> | undefined;
let refreshing = false;
let refreshAgain = false;

function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}

type Get = () => AppState;
type Set = (partial: Partial<AppState>) => void;

async function loadView(get: Get, set: Set) {
  try {
    const { view, search, tag, kind, showHidden, selectedId } = get();
    const [status, libraries, models, tags, misfits] = await Promise.all([
      api.getStatus(),
      api.listLibraries(showHidden),
      api.listModels({
        libraryId: view.kind === "library" ? view.id : null,
        search: search.trim() || null,
        tag,
        kind,
        includeHidden: showHidden,
      }),
      api.listTags(showHidden),
      api.listMisfits(showHidden),
    ]);
    set({ status, libraries, models, tags, misfits });
    // A library can vanish (rescan, hidden toggle): fall back to all models.
    if (view.kind === "library" && !libraries.some((l) => l.id === view.id)) set({ view: { kind: "all" } });
    if (selectedId !== null) {
      const detail = await api.getModel(selectedId, showHidden);
      set(detail ? { detail } : { detail: null, selectedId: null });
    }
  } catch (err) {
    get().toast(errorText(err), "error");
  }
}

export const useApp = create<AppState>((set, get) => ({
  booted: false,
  settings: null,
  status: null,
  libraries: [],
  models: [],
  tags: [],
  misfits: [],
  view: { kind: "all" },
  search: "",
  tag: null,
  kind: null,
  showHidden: false,
  selectedId: null,
  detail: null,
  scan: null,
  settingsOpen: false,
  toasts: [],

  boot: async () => {
    const settings = await api.getSettings();
    set({ settings, booted: true });

    // While a scan runs, refresh at most every 1.5 s so new models appear as they are found.
    let lastRefresh = 0;
    await listen<ScanProgress>("scan-progress", (e) => {
      set({ scan: e.payload });
      if (Date.now() - lastRefresh > 1500) {
        lastRefresh = Date.now();
        void get().refresh();
      }
    });
    await listen<ScanFinished>("scan-finished", (e) => {
      set({ scan: null });
      if (!e.payload.ok) get().toast(e.payload.error ?? "The scan failed", "error");
      void get().refresh();
    });

    if (settings.storeRoot) {
      await get().refresh();
      try {
        await api.startScan();
      } catch (err) {
        get().toast(errorText(err), "error");
      }
    }
  },

  // One refresh at a time; a request that arrives meanwhile makes it run once more with the latest
  // view, so a quick view change is never lost.
  refresh: async () => {
    if (refreshing) {
      refreshAgain = true;
      return;
    }
    refreshing = true;
    try {
      do {
        refreshAgain = false;
        await loadView(get, set);
      } while (refreshAgain);
    } finally {
      refreshing = false;
    }
  },

  setView: (view) => {
    set({ view });
    void get().refresh();
  },

  setSearch: (search) => {
    set({ search });
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void get().refresh(), 150);
  },

  setTag: (tag) => {
    set({ tag });
    void get().refresh();
  },

  setKind: (kind) => {
    set({ kind });
    void get().refresh();
  },

  setShowHidden: (on) => {
    set({ showHidden: on });
    void get().refresh();
  },

  select: async (id) => {
    set({ selectedId: id, detail: null });
    if (id === null) return;
    try {
      const detail = await api.getModel(id, get().showHidden);
      if (get().selectedId === id) set({ detail });
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  saveMeta: async (patch) => {
    const { detail } = get();
    if (!detail) return;
    try {
      await api.updateModelMeta(detail.id, patch);
      set({ detail: { ...detail, ...patch } });
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  saveTags: async (tags) => {
    const { detail } = get();
    if (!detail) return;
    try {
      const saved = await api.setModelTags(detail.id, tags);
      set({ detail: { ...detail, tags: saved } });
      void get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  saveSettings: async (settings) => {
    try {
      await api.saveSettings(settings);
      set({ settings, settingsOpen: false });
      await get().refresh();
      return true;
    } catch (err) {
      get().toast(errorText(err), "error");
      return false;
    }
  },

  rescan: async () => {
    try {
      const started = await api.startScan();
      if (!started) get().toast("A scan is already running");
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  openSettings: (open) => set({ settingsOpen: open }),

  toast: (text, tone = "info") => {
    const id = ++toastSeq;
    set({ toasts: [...get().toasts, { id, text, tone }] });
    setTimeout(() => set({ toasts: get().toasts.filter((t) => t.id !== id) }), tone === "error" ? 8000 : 4000);
  },
}));
