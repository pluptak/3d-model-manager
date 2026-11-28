// Typed wrappers around the Rust commands (src-tauri/src/commands.rs). Field names match the
// serde camelCase output; keep the two in step.

import { invoke } from "@tauri-apps/api/core";

export type Settings = {
  storeRoot: string | null;
  inboxes: string[];
  slicerName: string | null;
  slicerPath: string | null;
  trashDays: number;
  backupsKept: number;
  rescanMinutes: number;
};

export type LastScan = { startedAt: number; finishedAt: number | null; ok: boolean | null; summary: string | null };

export type Status = {
  storeRoot: string | null;
  storeReachable: boolean;
  scanning: boolean;
  lastScan: LastScan | null;
  dataDir: string;
};

export type Library = { id: number; name: string; hidden: boolean; modelCount: number };

export type FileKind = "mesh" | "gcode" | "cad" | "source" | "image" | "other";

export type ModelCard = {
  id: number;
  libraryId: number;
  libraryName: string;
  folder: string;
  issue: string | null;
  fileCount: number;
  threeDCount: number;
  kinds: FileKind[];
  tags: string[];
  /** Changes whenever the files or the pinned cover change. */
  thumbKey: string;
};

export type FileRow = { relPath: string; size: number; mtime: number; kind: FileKind; unit: string | null };

export type ModelDetail = {
  id: number;
  libraryId: number;
  libraryName: string;
  hidden: boolean;
  folder: string;
  path: string;
  issue: string | null;
  notes: string;
  sourceUrl: string;
  designer: string;
  cover: string | null;
  tags: string[];
  files: FileRow[];
};

export type Loc = { type: "store"; modelId: number; rel: string } | { type: "inbox"; path: string; inner: string };
export type SourceKind = "image" | "embedded" | "mesh";
export type Source = { loc: Loc; kind: SourceKind; ext: string };
export type ThumbPlan = { key: string; cached: string | null; source: Source | null };
export type GcodeInfo = {
  slicer: string | null;
  printSeconds: number | null;
  filamentGrams: number | null;
  filamentMeters: number | null;
  layerHeight: number | null;
  printer: string | null;
  material: string | null;
  thumbnail: [number, number] | null;
};

export type ModelQuery = {
  libraryId?: number | null;
  search?: string | null;
  tag?: string | null;
  kind?: string | null;
  includeHidden: boolean;
};

export type TagCount = { tag: string; count: number };
export type Misfit = { relPath: string; reason: string; size: number; modelId: number | null };

export type ScanProgress = { models: number; files: number; hashed: number; bytesHashed: number; current: string };
export type ScanReport = {
  libraries: number;
  models: number;
  files: number;
  hashed: number;
  missing: number;
  misfits: number;
  millis: number;
};
export type ScanFinished = { ok: boolean; report: ScanReport | null; error: string | null };

export type MetaPatch = { notes?: string; sourceUrl?: string; designer?: string };

export type InnerFile = { relPath: string; size: number; kind: FileKind };
export type InboxItem = {
  path: string;
  name: string;
  kind: "file" | "folder" | "zip";
  size: number;
  modified: number;
  files: InnerFile[];
};
export type InboxGroup = { dir: string; name: string; reachable: boolean; items: InboxItem[] };
export type InboxListing = { groups: InboxGroup[]; pending: number };

export type Target = { type: "library"; id: number } | { type: "model"; id: number };
export type ClashChoice = "merge" | "suffix";
export type PlanItem = {
  path: string;
  name: string;
  libraryName: string;
  modelName: string;
  clash: boolean;
  error: string | null;
};
export type FileRequest = { path: string; target: Target; onClash: ClashChoice | null };
export type FileOutcome = {
  path: string;
  ok: boolean;
  modelId: number | null;
  libraryName: string | null;
  modelFolder: string | null;
  copied: number;
  skipped: number;
  warning: string | null;
  error: string | null;
};
export type FilingProgress = { done: number; total: number; current: string };
export type MoveOutcome = { clash: boolean; libraryName: string; folder: string };
/** What a model's source page says about it (source.rs). */
export type SourceDetails = { site: string; title: string | null; designer: string | null; tags: string[]; description: string | null };
export type SplitOutcome = MergeOutcome & { modelId: number };
export type MergeOutcome = { libraryName: string; folder: string; moved: number; duplicates: number; renamed: string[]; warning: string | null };
export type TrashItem = { modelId: number; folder: string; libraryName: string; hidden: boolean; trashedAt: number };
export type Orphan = {
  modelId: number;
  libraryName: string;
  folder: string;
  missingSince: number | null;
  threeDCount: number;
  tags: string[];
  hasNotes: boolean;
  suggestion: { modelId: number; libraryName: string; folder: string; matched: number } | null;
};
export type BackupInfo = { name: string; size: number; modified: number };
export type IgnoredItem = { path: string; ignoredAt: number };

/** One move the tidy-up proposes (docs/spec.md, "Tidying up the existing store"). */
export type TidyMove = {
  kind: "nested" | "loose" | "root" | "libraryModel";
  /** Store-relative with "/": the folder that moves, or the folder loose files are in ("" = the store root). */
  from: string;
  files: string[];
  library: string;
  folder: string;
  tags: string[];
  renamed: boolean;
};
export type TidyResult = {
  moved: number;
  failed: { from: string; error: string }[];
  renamed: { from: string; library: string; folder: string }[];
  removedFolders: number;
  log: string;
  warnings: string[];
};
export type TidyProgress = { done: number; total: number; current: string };

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  getStatus: () => invoke<Status>("get_status"),
  startScan: () => invoke<boolean>("start_scan"),
  listLibraries: (includeHidden: boolean) => invoke<Library[]>("list_libraries", { includeHidden }),
  listModels: (query: ModelQuery) => invoke<ModelCard[]>("list_models", { query }),
  getModel: (id: number, includeHidden: boolean) => invoke<ModelDetail | null>("get_model", { id, includeHidden }),
  updateModelMeta: (id: number, patch: MetaPatch) => invoke<void>("update_model_meta", { id, patch }),
  setModelTags: (id: number, tags: string[]) => invoke<string[]>("set_model_tags", { id, tags }),
  listTags: (includeHidden: boolean) => invoke<TagCount[]>("list_tags", { includeHidden }),
  listMisfits: (includeHidden: boolean) => invoke<Misfit[]>("list_misfits", { includeHidden }),
  openInExplorer: (path: string) => invoke<void>("open_in_explorer", { path }),
  /** Opens Explorer on the inbox folder with this item or part selected. */
  showInExplorer: (path: string) => invoke<void>("show_in_explorer", { path }),
  listInbox: () => invoke<InboxListing>("list_inbox"),
  planFiling: (paths: string[], target: Target) => invoke<PlanItem[]>("plan_filing", { paths, target }),
  fileItems: (requests: FileRequest[]) => invoke<FileOutcome[]>("file_items", { requests }),
  recycleItems: (paths: string[]) => invoke<void>("recycle_items", { paths }),
  ignoreItems: (paths: string[]) => invoke<void>("ignore_items", { paths }),
  listIgnored: () => invoke<IgnoredItem[]>("list_ignored"),
  unignore: (path: string) => invoke<void>("unignore", { path }),
  thumbnailPlans: (modelIds: number[]) => invoke<ThumbPlan[]>("thumbnail_plans", { modelIds }),
  inboxThumbnailPlans: (paths: string[]) => invoke<ThumbPlan[]>("inbox_thumbnail_plans", { paths }),
  /** Raw bytes of a model's or inbox item's file. */
  readSource: (loc: Loc) => invoke<ArrayBuffer>("read_source", { loc }),
  /** The picture embedded in a 3MF, G-code, .f3d or .blend file. */
  readEmbedded: (loc: Loc) => invoke<ArrayBuffer>("read_embedded", { loc }),
  gcodeInfo: (loc: Loc) => invoke<GcodeInfo>("gcode_info", { loc }),
  /** Stores a rendered PNG under its key; returns the cached file's path. */
  saveThumbnail: (key: string, png: Uint8Array) => invoke<string>("save_thumbnail", png, { headers: { "x-thumb-key": key } }),
  setCover: (modelId: number, rel: string | null) => invoke<void>("set_cover", { modelId, rel }),
  setFileUnit: (modelId: number, rel: string, unit: string | null) => invoke<void>("set_file_unit", { modelId, rel, unit }),
  createLibrary: (name: string) => invoke<number>("create_library", { name }),
  renameLibrary: (id: number, name: string) => invoke<string>("rename_library", { id, name }),
  deleteLibrary: (id: number) => invoke<void>("delete_library", { id }),
  renameModel: (id: number, name: string) => invoke<string>("rename_model", { id, name }),
  moveModel: (id: number, libraryId: number, suffix: boolean) => invoke<MoveOutcome>("move_model", { id, libraryId, suffix }),
  fetchSource: (url: string) => invoke<SourceDetails>("fetch_source", { url }),
  mergeModels: (from: number, into: number) => invoke<MergeOutcome>("merge_models", { from, into }),
  /** `to` is a drop target key: "library:<id>" or "model:<id>". */
  splitFiles: (from: number, rels: string[], to: string) => invoke<SplitOutcome>("split_files", { from, rels, to }),
  hideModel: (id: number) => invoke<MoveOutcome>("hide_model", { id }),
  trashModel: (id: number) => invoke<void>("trash_model", { id }),
  listTrash: (includeHidden: boolean) => invoke<TrashItem[]>("list_trash", { includeHidden }),
  restoreModel: (id: number, suffix: boolean) => invoke<MoveOutcome>("restore_model", { id, suffix }),
  emptyTrash: (includeHidden: boolean) => invoke<number>("empty_trash", { includeHidden }),
  openInSlicer: (modelId: number, rels: string[]) => invoke<void>("open_in_slicer", { modelId, rels }),
  /** Drags a model's files (or its default set) out of the window; resolves when the drag ends, true when dropped. */
  dragOut: (modelId: number, rels: string[]) => invoke<boolean>("drag_out", { modelId, rels }),
  listOrphans: (includeHidden: boolean) => invoke<Orphan[]>("list_orphans", { includeHidden }),
  reattachOrphan: (orphanId: number, targetId: number) => invoke<void>("reattach_orphan", { orphanId, targetId }),
  dropOrphan: (orphanId: number) => invoke<void>("drop_orphan", { orphanId }),
  /** Backups in the configured store, or in `root` during first-run setup. */
  listBackups: (root: string | null = null) => invoke<BackupInfo[]>("list_backups", { root }),
  backupNow: () => invoke<string>("backup_now"),
  restoreBackup: (name: string, root: string | null = null) => invoke<void>("restore_backup", { root, name }),
  planTidy: (includeHidden: boolean) => invoke<{ moves: TidyMove[] }>("plan_tidy", { includeHidden }),
  runTidy: (moves: TidyMove[]) => invoke<TidyResult>("run_tidy", { moves }),
};

/** "catalog-20261128-143005Z.sqlite" → a local date and time, or the name if it doesn't parse. */
export function backupLabel(name: string): string {
  const m = name.match(/(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})Z/);
  if (!m) return name;
  const d = new Date(Date.UTC(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]));
  const when = d.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  return name.includes("before-restore") ? `${when} (saved before a restore)` : when;
}

export const libraryLabel = (name: string) => (name === "_Hidden" ? "Hidden" : name);

/** Drop targets carry data-drop="library:<id>" or "model:<id>". */
export function parseDropTarget(value: string | null): Target | null {
  const m = value?.match(/^(library|model):(\d+)$/);
  return m ? { type: m[1] as "library" | "model", id: Number(m[2]) } : null;
}

export function timeAgo(ms: number): string {
  const s = Math.max(0, (Date.now() - ms) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  const days = Math.round(s / 86400);
  return days < 30 ? `${days} d ago` : new Date(ms).toLocaleDateString();
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
}
