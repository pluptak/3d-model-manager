// The app's UI state (zustand). The Rust side is the source of truth: this holds what the current
// view shows and re-fetches it after anything changes.
//
// `showHidden` is deliberately in-memory only: it is off on every launch (docs/spec.md, "The hidden
// library"), and every query passes it as includeHidden so the backend does the filtering.
//
// Filing (fileTo) is one flow for every source, inbox drags and Explorer drops alike: plan, ask
// about name clashes, file, then report per item.

import { create } from "zustand";
import { listen } from "@tauri-apps/api/event";
import {
  api,
  type ClashChoice,
  type FileRequest,
  type FilingProgress,
  type InboxGroup,
  type Library,
  type Misfit,
  type ModelCard,
  type ModelDetail,
  type PlanItem,
  type ScanFinished,
  type ScanProgress,
  type Settings,
  type Status,
  type TagCount,
  type Target,
} from "./api";

export type View = { kind: "all" } | { kind: "library"; id: number } | { kind: "misfits" };

type Toast = { id: number; text: string; tone: "info" | "error" };

/** One name clash waiting for an answer; the dialog resolves it. */
export type ClashPrompt = {
  item: PlanItem;
  remaining: number;
  answer: (choice: ClashChoice | null, applyToRest: boolean) => void;
};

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

  inbox: InboxGroup[];
  inboxPending: number;
  inboxOpen: boolean;
  inboxSelection: string[];
  itemErrors: Record<string, string>;
  filing: FilingProgress | null;
  /** The data-drop key under the pointer during any drag (in-app or from Explorer). */
  dropHover: string | null;
  clash: ClashPrompt | null;

  boot: () => Promise<void>;
  refresh: () => Promise<void>;
  setView: (view: View) => void;
  setSearch: (search: string) => void;
  setTag: (tag: string | null) => void;
  setKind: (kind: string | null) => void;
  setShowHidden: (on: boolean) => void;
  select: (id: number | null) => Promise<void>;
  saveMeta: (modelId: number, patch: { notes?: string; sourceUrl?: string; designer?: string }) => Promise<void>;
  saveTags: (tags: string[]) => Promise<void>;
  setCover: (rel: string | null) => Promise<void>;
  setFileUnit: (rel: string, unit: string | null) => Promise<void>;
  saveSettings: (settings: Settings) => Promise<boolean>;
  rescan: () => Promise<void>;
  openSettings: (open: boolean) => void;
  toast: (text: string, tone?: Toast["tone"]) => void;

  loadInbox: () => Promise<void>;
  toggleInbox: () => void;
  selectInboxItem: (path: string, mode: "single" | "toggle" | "range") => void;
  fileTo: (paths: string[], target: Target) => Promise<void>;
  recycle: (paths: string[]) => Promise<void>;
  ignore: (paths: string[]) => Promise<void>;
};

let toastSeq = 0;
let searchTimer: ReturnType<typeof setTimeout> | undefined;
let pendingTimer: ReturnType<typeof setTimeout> | undefined;
let refreshing = false;
let refreshAgain = false;

export function errorText(e: unknown): string {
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

/** Asks about each clash in turn; "apply to the rest" answers the remaining ones the same way. */
async function askClashes(clashes: PlanItem[], set: Set): Promise<Map<string, ClashChoice | null>> {
  const answers = new Map<string, ClashChoice | null>();
  let forRest: ClashChoice | null | undefined;
  for (let i = 0; i < clashes.length; i++) {
    const item = clashes[i];
    if (forRest !== undefined) {
      answers.set(item.path, forRest);
      continue;
    }
    const [choice, applyToRest] = await new Promise<[ClashChoice | null, boolean]>((resolve) =>
      set({ clash: { item, remaining: clashes.length - i - 1, answer: (c, rest) => resolve([c, rest]) } }),
    );
    answers.set(item.path, choice);
    if (applyToRest) forRest = choice;
  }
  set({ clash: null });
  return answers;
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

  inbox: [],
  inboxPending: 0,
  inboxOpen: true,
  inboxSelection: [],
  itemErrors: {},
  filing: null,
  dropHover: null,
  clash: null,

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
    await listen("inbox-changed", () => void get().loadInbox());
    await listen<FilingProgress>("filing-progress", (e) =>
      set({ filing: e.payload.done >= e.payload.total ? null : e.payload }),
    );

    if (settings.storeRoot) {
      await Promise.all([get().refresh(), get().loadInbox()]);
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

  // Saves name their model explicitly and only touch `detail` if the panel still shows that model:
  // a save can finish after the person has moved on to another one.
  saveMeta: async (modelId, patch) => {
    try {
      await api.updateModelMeta(modelId, patch);
      const now = get().detail;
      if (now?.id === modelId) set({ detail: { ...now, ...patch } });
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  saveTags: async (tags) => {
    const modelId = get().detail?.id;
    if (modelId === undefined) return;
    try {
      const saved = await api.setModelTags(modelId, tags);
      const now = get().detail;
      if (now?.id === modelId) set({ detail: { ...now, tags: saved } });
      void get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  // Both change what the panel and tiles show, so they refresh: a new cover gives a new thumbKey.
  setCover: async (rel) => {
    const { detail } = get();
    if (!detail) return;
    try {
      await api.setCover(detail.id, rel);
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  setFileUnit: async (rel, unit) => {
    const { detail } = get();
    if (!detail) return;
    try {
      await api.setFileUnit(detail.id, rel, unit);
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  saveSettings: async (settings) => {
    try {
      await api.saveSettings(settings);
      set({ settings: await api.getSettings(), settingsOpen: false });
      await Promise.all([get().refresh(), get().loadInbox()]);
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

  // ---------- inbox ----------

  loadInbox: async () => {
    try {
      const listing = await api.listInbox();
      const present = new Set(listing.groups.flatMap((g) => g.items.map((i) => i.path)));
      set({
        inbox: listing.groups,
        inboxPending: listing.pending,
        inboxSelection: get().inboxSelection.filter((p) => present.has(p)),
      });
      // Something is still downloading: look again once it has had time to settle.
      clearTimeout(pendingTimer);
      if (listing.pending > 0) pendingTimer = setTimeout(() => void get().loadInbox(), 2500);
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  toggleInbox: () => set({ inboxOpen: !get().inboxOpen }),

  selectInboxItem: (path, mode) => {
    const { inboxSelection, inbox } = get();
    if (mode === "toggle") {
      set({ inboxSelection: inboxSelection.includes(path) ? inboxSelection.filter((p) => p !== path) : [...inboxSelection, path] });
    } else if (mode === "range" && inboxSelection.length) {
      const order = inbox.flatMap((g) => g.items.map((i) => i.path));
      const a = order.indexOf(inboxSelection[inboxSelection.length - 1]);
      const b = order.indexOf(path);
      const [from, to] = a < b ? [a, b] : [b, a];
      set({ inboxSelection: Array.from(new Set([...inboxSelection, ...order.slice(from, to + 1)])) });
    } else {
      set({ inboxSelection: [path] });
    }
  },

  fileTo: async (paths, target) => {
    const { status, toast } = get();
    if (!status?.storeReachable) {
      toast("The store is unavailable, so nothing can be filed right now", "error");
      return;
    }
    if (get().filing) {
      toast("Still filing the last drop; try again in a moment");
      return;
    }
    let plan: PlanItem[];
    try {
      plan = await api.planFiling(paths, target);
    } catch (err) {
      toast(errorText(err), "error");
      return;
    }
    const refused = plan.filter((p) => p.error);
    for (const p of refused) toast(`${p.name}: ${p.error}`, "error");

    const fileable = plan.filter((p) => !p.error);
    const answers = await askClashes(fileable.filter((p) => p.clash), set);
    const requests: FileRequest[] = fileable
      .filter((p) => !p.clash || answers.get(p.path))
      .map((p) => ({ path: p.path, target, onClash: p.clash ? (answers.get(p.path) ?? null) : null }));
    if (!requests.length) return;

    set({ filing: { done: 0, total: requests.length, current: "" } });
    try {
      const outcomes = await api.fileItems(requests);
      const errors = { ...get().itemErrors };
      const filed = outcomes.filter((o) => o.ok);
      for (const o of outcomes) {
        if (o.ok) delete errors[o.path];
        else errors[o.path] = o.error ?? "Couldn't file this";
        if (o.warning) toast(o.warning, "error");
      }
      set({ itemErrors: errors });
      const failed = outcomes.filter((o) => !o.ok);
      if (failed.length) toast(`Couldn't file ${failed.length === 1 ? failed[0].path.split(/[\\/]/).pop() : `${failed.length} items`}: ${failed[0].error}`, "error");
      if (filed.length === 1) {
        const o = filed[0];
        toast(`Filed into ${o.libraryName === "_Hidden" ? "Hidden" : o.libraryName} as “${o.modelFolder}”${o.skipped ? ` (${o.skipped} identical skipped)` : ""}`);
      } else if (filed.length > 1) {
        toast(`Filed ${filed.length} items`);
      }
      await Promise.all([get().refresh(), get().loadInbox()]);
      if (filed.length === 1 && filed[0].modelId !== null) void get().select(filed[0].modelId);
    } catch (err) {
      toast(errorText(err), "error");
    } finally {
      set({ filing: null });
    }
  },

  recycle: async (paths) => {
    try {
      await api.recycleItems(paths);
      get().toast(paths.length === 1 ? "Moved to the Recycle Bin" : `Moved ${paths.length} items to the Recycle Bin`);
    } catch (err) {
      get().toast(errorText(err), "error");
    }
    await get().loadInbox();
  },

  ignore: async (paths) => {
    try {
      await api.ignoreItems(paths);
      get().toast(paths.length === 1 ? "Ignored. Settings lists ignored items." : `Ignored ${paths.length} items`);
    } catch (err) {
      get().toast(errorText(err), "error");
    }
    await get().loadInbox();
  },
}));
