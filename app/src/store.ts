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
  type SourceDetails,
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
  type TrashItem,
  type Orphan,
  libraryLabel,
  parseDropTarget,
} from "./api";
import { overlaps, selectablePaths } from "./inboxParts";

export type View =
  | { kind: "all" }
  | { kind: "library"; id: number }
  | { kind: "misfits" }
  | { kind: "trash" }
  | { kind: "orphans" }
  | { kind: "tidy" };

/** "Reattach to…": pick a model in the store. */
type PickerState = { title: string; resolve: (modelId: number | null) => void };

type Toast = { id: number; text: string; tone: "info" | "error"; action?: { label: string; run: () => void } };

/** A confirmation or a one-line prompt; resolves to the typed text, true, or null when cancelled. */
export type DialogSpec = {
  title: string;
  body?: string;
  input?: string;
  confirmLabel: string;
  cancelLabel?: string;
  danger?: boolean;
};
type DialogState = DialogSpec & { resolve: (value: string | true | null) => void };

export type MenuItem = {
  label: string;
  onSelect?: () => void;
  submenu?: MenuItem[];
  danger?: boolean;
  disabled?: boolean;
};
type MenuState = { x: number; y: number; items: MenuItem[] };

/** Details read from a model's source page, waiting for the person to pick what to keep. */
export type SourceReview = { modelId: number; folder: string; designer: string; notes: string; tags: string[]; found: SourceDetails };
/** What was picked; a field left out is left alone. */
export type SourcePick = { name?: string; designer?: string; tags?: string[]; description?: string };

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
  /** The inbox item, or a part of it (rel, "/"-separated; "" for the whole item), shown in the side panel. */
  inboxPreview: { item: string; rel: string } | null;
  itemErrors: Record<string, string>;
  filing: FilingProgress | null;
  /** The data-drop key under the pointer during any drag (in-app or from Explorer). */
  dropHover: string | null;
  clash: ClashPrompt | null;
  sourceReview: SourceReview | null;
  trash: TrashItem[];
  orphans: Orphan[];
  dialog: DialogState | null;
  menu: MenuState | null;
  picker: PickerState | null;
  /** Set by first-run setup: offer the tidy-up after the first scan if the store doesn't fit. */
  offerTidy: boolean;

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
  toast: (text: string, tone?: Toast["tone"], action?: Toast["action"]) => void;
  ask: (spec: DialogSpec) => Promise<string | true | null>;
  openMenu: (x: number, y: number, items: MenuItem[]) => void;
  closeMenu: () => void;

  createLibrary: () => Promise<void>;
  renameLibrary: (id: number, current: string) => Promise<void>;
  deleteLibrary: (id: number, name: string) => Promise<void>;
  renameModel: (id: number, current: string) => Promise<void>;
  moveModel: (id: number, libraryId: number) => Promise<void>;
  mergeModels: (from: { id: number; folder: string }, intoId: number) => Promise<void>;
  /** Some of a model's files dropped on a library (a new model) or another model; true when moved. */
  splitFiles: (from: ModelDetail, rels: string[], target: string) => Promise<boolean>;
  /** Reads the source page and opens the review; false when nothing came of it. */
  fetchSource: (modelId: number, url: string) => Promise<boolean>;
  applySource: (pick: SourcePick | null) => Promise<void>;
  hideModel: (id: number) => Promise<void>;
  trashModel: (id: number, folder: string) => Promise<void>;
  restoreModel: (id: number) => Promise<void>;
  emptyTrash: () => Promise<void>;
  openInSlicer: (modelId: number, rels: string[]) => Promise<void>;

  reattachOrphan: (orphan: Orphan, targetId: number) => Promise<void>;
  pickAndReattach: (orphan: Orphan) => Promise<void>;
  dropOrphan: (orphan: Orphan) => Promise<void>;
  retryStore: () => Promise<void>;
  backupNow: () => Promise<boolean>;
  restoreBackup: (name: string, label: string) => Promise<boolean>;

  loadInbox: () => Promise<void>;
  toggleInbox: () => void;
  /** Selects an item, or a part of a folder item. `order` is the row's siblings, for Shift+click. */
  selectInboxItem: (path: string, mode: "single" | "toggle" | "range", order?: string[]) => void;
  previewInbox: (preview: { item: string; rel: string } | null) => void;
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
    const [status, libraries, models, tags, misfits, trash, orphans] = await Promise.all([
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
      api.listTrash(showHidden),
      api.listOrphans(showHidden),
    ]);
    set({ status, libraries, models, tags, misfits, trash, orphans });
    if (view.kind === "orphans" && !orphans.length) set({ view: { kind: "all" } });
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

/** First run on a store that doesn't fit Library\Model (docs/spec.md, "Tidying up the existing store"). */
async function offerTidyUp(get: Get) {
  try {
    const { moves } = await api.planTidy(false);
    if (!moves.length) return;
    const yes = await get().ask({
      title: "Tidy up the store?",
      body: `${moves.length === 1 ? "One folder or file doesn't" : `${moves.length} folders and files don't`} fit the Library\\Model layout yet. The tidy-up proposes where each should go, and you review every move before anything changes.`,
      confirmLabel: "Review the tidy-up",
      cancelLabel: "Not now",
    });
    if (yes) get().setView({ kind: "tidy" });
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
  inboxPreview: null,
  sourceReview: null,
  itemErrors: {},
  filing: null,
  dropHover: null,
  clash: null,
  trash: [],
  orphans: [],
  dialog: null,
  menu: null,
  picker: null,
  offerTidy: false,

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
      // An unreachable store shows as its own state; a toast on every periodic attempt would nag.
      const error = e.payload.error ?? "The scan failed";
      if (!e.payload.ok && !error.startsWith("Store unavailable")) get().toast(error, "error");
      void get().refresh();
      if (e.payload.ok && get().offerTidy) {
        set({ offerTidy: false });
        void offerTidyUp(get);
      }
    });
    // While the store is unreachable, check every 15 s and pick up where we left off when it's back.
    setInterval(() => {
      const { status } = get();
      if (status?.storeRoot && !status.storeReachable) void get().retryStore();
    }, 15_000);
    await listen("inbox-changed", () => void get().loadInbox());
    // e.g. the trash emptied itself at launch
    await listen("catalog-changed", () => void get().refresh());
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
    set(id === null ? { selectedId: null, detail: null } : { selectedId: id, detail: null, inboxPreview: null });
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

  toast: (text, tone = "info", action) => {
    const id = ++toastSeq;
    // At most four at once: a burst of actions shouldn't bury the panel.
    set({ toasts: [...get().toasts, { id, text, tone, action }].slice(-4) });
    setTimeout(() => set({ toasts: get().toasts.filter((t) => t.id !== id) }), tone === "error" || action ? 8000 : 4000);
  },

  ask: (spec) =>
    new Promise((resolve) =>
      set({
        dialog: {
          ...spec,
          resolve: (value) => {
            set({ dialog: null });
            resolve(value);
          },
        },
      }),
    ),

  openMenu: (x, y, items) => set({ menu: { x, y, items } }),
  closeMenu: () => set({ menu: null }),

  // ---------- store operations ----------

  createLibrary: async () => {
    const name = await get().ask({ title: "New library", body: "A new top-level folder in the store.", input: "", confirmLabel: "Create" });
    if (typeof name !== "string" || !name.trim()) return;
    try {
      const id = await api.createLibrary(name);
      await get().refresh();
      get().setView({ kind: "library", id });
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  renameLibrary: async (id, current) => {
    const name = await get().ask({ title: `Rename ${current}`, body: "Renames the library's folder in the store.", input: current, confirmLabel: "Rename" });
    if (typeof name !== "string" || !name.trim() || name === current) return;
    try {
      await api.renameLibrary(id, name);
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  deleteLibrary: async (id, name) => {
    const ok = await get().ask({ title: `Delete ${name}?`, body: "Removes the empty library folder from the store.", confirmLabel: "Delete library", danger: true });
    if (!ok) return;
    try {
      await api.deleteLibrary(id);
      if (get().view.kind === "library") set({ view: { kind: "all" } });
      await get().refresh();
      get().toast(`Deleted the library ${name}`);
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  renameModel: async (id, current) => {
    const name = await get().ask({ title: `Rename ${current}`, body: "Renames the model's folder in the store.", input: current, confirmLabel: "Rename" });
    if (typeof name !== "string" || !name.trim() || name === current) return;
    try {
      await api.renameModel(id, name);
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  moveModel: async (id, libraryId) => {
    try {
      let out = await api.moveModel(id, libraryId, false);
      if (out.clash) {
        const ok = await get().ask({
          title: `“${out.folder}” already exists in ${libraryLabel(out.libraryName)}`,
          body: `Move it there as “${out.folder} (2)” (or the next free number)?`,
          confirmLabel: "Move as a new name",
        });
        if (!ok) return;
        out = await api.moveModel(id, libraryId, true);
      }
      get().toast(`Moved to ${libraryLabel(out.libraryName)}${out.folder ? ` as “${out.folder}”` : ""}`);
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  mergeModels: async (from, intoId) => {
    const into = get().models.find((m) => m.id === intoId);
    if (!into) return;
    const ok = await get().ask({
      title: `Merge “${from.folder}” into “${into.folder}”?`,
      body:
        `Its files move into “${into.folder}”, keeping their folders, and “${from.folder}” is gone afterwards. ` +
        "Identical files are kept once; a different file with the same name is saved as “name (2)”. " +
        "Tags are combined, and notes, source and designer are kept.",
      confirmLabel: "Merge",
    });
    if (!ok) return;
    try {
      const out = await api.mergeModels(from.id, intoId);
      const extra = [
        out.duplicates ? `${out.duplicates} identical ${out.duplicates === 1 ? "file was" : "files were"} already there` : "",
        out.renamed.length ? `${out.renamed.length} saved under a new name` : "",
      ].filter(Boolean);
      get().toast(`Merged “${from.folder}” into “${out.folder}”${extra.length ? ` (${extra.join(", ")})` : ""}`);
      if (out.warning) get().toast(out.warning, "error");
      await get().refresh();
      await get().select(intoId);
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  splitFiles: async (from, rels, target) => {
    const to = parseDropTarget(target);
    if (!to || !rels.length) return false;
    // Every file: that's the model itself moving, or merging, as dragging its tile does.
    if (rels.length >= from.files.length) {
      if (to.type === "library") {
        if (to.id === from.libraryId) return false;
        await get().moveModel(from.id, to.id);
      } else await get().mergeModels({ id: from.id, folder: from.folder }, to.id);
      return true;
    }
    const what = rels.length === 1 ? `“${rels[0].split("/").pop()}”` : `${rels.length} files`;
    const into = to.type === "model" ? get().models.find((m) => m.id === to.id)?.folder : undefined;
    const lib = get().libraries.find((l) => l.id === to.id)?.name;
    const ok = await get().ask(
      to.type === "model"
        ? {
            title: `Move ${what} into “${into ?? "that model"}”?`,
            body:
              `${rels.length === 1 ? "It leaves" : "They leave"} “${from.folder}”, keeping ${rels.length === 1 ? "its folder" : "their folders"}. ` +
              "An identical file already there is kept once; a different one with the same name is saved as “name (2)”.",
            confirmLabel: "Move",
          }
        : {
            title: `Make a new model from ${what}?`,
            body:
              `${rels.length === 1 ? "It moves" : "They move"} out of “${from.folder}” into a new model in ${lib ? libraryLabel(lib) : "that library"}, ` +
              (rels.length === 1 ? "named after its folder if it's in one, otherwise after the file. " : "named after their folder if they share one, otherwise after the first 3D file. ") +
              "Rename it afterwards if you like.",
            confirmLabel: "Make model",
          },
    );
    if (!ok) return false;
    try {
      const out = await api.splitFiles(from.id, rels, target);
      const extra = [
        out.duplicates ? `${out.duplicates} identical ${out.duplicates === 1 ? "file was" : "files were"} already there` : "",
        out.renamed.length ? `${out.renamed.length} saved under a new name` : "",
      ].filter(Boolean);
      const where = to.type === "model" ? `“${out.folder}”` : `a new model “${out.folder}” in ${libraryLabel(out.libraryName)}`;
      get().toast(`Moved ${what} to ${where}${extra.length ? ` (${extra.join(", ")})` : ""}`);
      if (out.warning) get().toast(out.warning, "error");
      await get().refresh();
      await get().select(from.id);
      return true;
    } catch (err) {
      get().toast(errorText(err), "error");
      return false;
    }
  },

  fetchSource: async (modelId, url) => {
    try {
      const found = await api.fetchSource(url);
      const d = await api.getModel(modelId, get().showHidden);
      if (!d) return false;
      set({ sourceReview: { modelId, folder: d.folder, designer: d.designer, notes: d.notes, tags: d.tags, found } });
      return true;
    } catch (err) {
      get().toast(errorText(err), "error");
      return false;
    }
  },

  applySource: async (pick) => {
    const review = get().sourceReview;
    set({ sourceReview: null });
    if (!review || !pick) return;
    const id = review.modelId;
    try {
      // Read what's saved now: the panel saved any edit when the button took the focus.
      const d = await api.getModel(id, get().showHidden);
      if (!d) return;
      const patch: { designer?: string; notes?: string } = {};
      if (pick.designer !== undefined) patch.designer = pick.designer;
      if (pick.description) patch.notes = d.notes.trim() ? `${d.notes.trimEnd()}\n\n${pick.description}` : pick.description;
      if (Object.keys(patch).length) await api.updateModelMeta(id, patch);
      if (pick.tags?.length) await api.setModelTags(id, [...new Set([...d.tags, ...pick.tags])]);
      if (pick.name?.trim() && pick.name.trim() !== d.folder) await api.renameModel(id, pick.name.trim());
      get().toast(`Saved the details from ${review.found.site}`);
    } catch (err) {
      get().toast(errorText(err), "error");
    }
    await get().refresh();
    // Open it afresh, so the panel's fields show what was saved.
    if (get().selectedId === id) await get().select(id);
  },

  hideModel: async (id) => {
    try {
      await api.hideModel(id);
      if (!get().showHidden && get().selectedId === id) set({ selectedId: null, detail: null });
      get().toast(get().showHidden ? "Moved to the hidden library" : "Hidden. Turn on Show hidden to see it.");
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  trashModel: async (id, folder) => {
    try {
      await api.trashModel(id);
      if (get().selectedId === id) set({ selectedId: null, detail: null });
      get().toast(`Moved “${folder}” to the trash`, "info", { label: "Undo", run: () => void get().restoreModel(id) });
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  restoreModel: async (id) => {
    try {
      let out = await api.restoreModel(id, false);
      if (out.clash) {
        const ok = await get().ask({
          title: `“${out.folder}” already exists in ${libraryLabel(out.libraryName)}`,
          body: `Restore it as “${out.folder} (2)” (or the next free number)?`,
          confirmLabel: "Restore as a new name",
        });
        if (!ok) return;
        out = await api.restoreModel(id, true);
      }
      get().toast(`Restored to ${libraryLabel(out.libraryName)} as “${out.folder}”`);
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  emptyTrash: async () => {
    const n = get().trash.length;
    if (!n) return;
    const ok = await get().ask({
      title: `Delete ${n} model${n === 1 ? "" : "s"} for good?`,
      body: "Their folders are removed from the store's trash. This can't be undone.",
      confirmLabel: "Empty trash",
      danger: true,
    });
    if (!ok) return;
    try {
      const removed = await api.emptyTrash(get().showHidden);
      get().toast(`Deleted ${removed} model${removed === 1 ? "" : "s"} for good`);
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  // ---------- keeping in step ----------

  reattachOrphan: async (orphan, targetId) => {
    try {
      await api.reattachOrphan(orphan.modelId, targetId);
      get().toast(`Reattached “${orphan.folder}”: its tags and notes are back`);
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  pickAndReattach: async (orphan) => {
    const target = await new Promise<number | null>((resolve) =>
      set({
        picker: {
          title: `Reattach “${orphan.folder}” to…`,
          resolve: (id) => {
            set({ picker: null });
            resolve(id);
          },
        },
      }),
    );
    if (target !== null) await get().reattachOrphan(orphan, target);
  },

  dropOrphan: async (orphan) => {
    const what = [orphan.tags.length ? `${orphan.tags.length} tag${orphan.tags.length === 1 ? "" : "s"}` : "", orphan.hasNotes ? "notes" : ""]
      .filter(Boolean)
      .join(" and ");
    const ok = await get().ask({
      title: `Forget “${orphan.folder}”?`,
      body: `Its folder is gone from the store. This drops what the catalog remembers about it${what ? ` (${what})` : ""}. No files are touched.`,
      confirmLabel: "Forget it",
      danger: true,
    });
    if (!ok) return;
    try {
      await api.dropOrphan(orphan.modelId);
      await get().refresh();
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  retryStore: async () => {
    try {
      const status = await api.getStatus();
      set({ status });
      if (status.storeReachable) {
        await get().refresh();
        await api.startScan();
      }
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  backupNow: async () => {
    try {
      const name = await api.backupNow();
      get().toast(`Catalog backed up to _Backup\\${name}`);
      return true;
    } catch (err) {
      get().toast(errorText(err), "error");
      return false;
    }
  },

  restoreBackup: async (name, label) => {
    const ok = await get().ask({
      title: `Restore the catalog from ${label}?`,
      body: "Tags, notes, sources and covers go back to how they were then. The current catalog is saved as a backup first, and the store is rescanned afterwards.",
      confirmLabel: "Restore",
      danger: true,
    });
    if (!ok) return false;
    try {
      await api.restoreBackup(name);
      set({ selectedId: null, detail: null });
      get().toast("Catalog restored");
      await get().refresh();
      return true;
    } catch (err) {
      get().toast(errorText(err), "error");
      return false;
    }
  },

  openInSlicer: async (modelId, rels) => {
    try {
      await api.openInSlicer(modelId, rels);
      get().toast(`Opening in ${get().settings?.slicerName || "the slicer"}…`);
    } catch (err) {
      const text = errorText(err);
      get().toast(text, "error", text.includes("Settings") ? { label: "Settings", run: () => get().openSettings(true) } : undefined);
    }
  },

  // ---------- inbox ----------

  loadInbox: async () => {
    try {
      const listing = await api.listInbox();
      const present = selectablePaths(listing.groups.flatMap((g) => g.items));
      set({
        inbox: listing.groups,
        inboxPending: listing.pending,
        inboxSelection: get().inboxSelection.filter((p) => present.has(p)),
      });
      // The previewed item or part went (filed, recycled, moved away): close its panel.
      const preview = get().inboxPreview;
      const item = preview && listing.groups.flatMap((g) => g.items).find((i) => i.path === preview.item);
      if (preview && (!item || (preview.rel && !item.files.some((f) => f.relPath === preview.rel || f.relPath.startsWith(`${preview.rel}/`))))) {
        set({ inboxPreview: null });
      }
      // Something is still downloading: look again once it has had time to settle.
      clearTimeout(pendingTimer);
      if (listing.pending > 0) pendingTimer = setTimeout(() => void get().loadInbox(), 2500);
    } catch (err) {
      get().toast(errorText(err), "error");
    }
  },

  toggleInbox: () => set({ inboxOpen: !get().inboxOpen }),

  selectInboxItem: (path, mode, order) => {
    const { inboxSelection, inbox } = get();
    // A part and the item or folder it's in are never selected together: filing one takes the other.
    const add = (sel: string[], p: string) => [...sel.filter((s) => !overlaps(s, p)), p];
    const list = order ?? inbox.flatMap((g) => g.items.map((i) => i.path));
    const a = list.indexOf(inboxSelection[inboxSelection.length - 1]);
    const b = list.indexOf(path);
    if (mode === "toggle" || (mode === "range" && inboxSelection.length && (a < 0 || b < 0))) {
      set({ inboxSelection: inboxSelection.includes(path) ? inboxSelection.filter((p) => p !== path) : add(inboxSelection, path) });
    } else if (mode === "range" && inboxSelection.length) {
      const [from, to] = a < b ? [a, b] : [b, a];
      set({ inboxSelection: list.slice(from, to + 1).reduce(add, inboxSelection) });
    } else {
      set({ inboxSelection: [path] });
    }
  },

  previewInbox: (preview) => set(preview ? { inboxPreview: preview, selectedId: null, detail: null } : { inboxPreview: null }),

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
