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
};

export type FileRow = { relPath: string; size: number; mtime: number; kind: FileKind };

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
  tags: string[];
  files: FileRow[];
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
};

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
}
