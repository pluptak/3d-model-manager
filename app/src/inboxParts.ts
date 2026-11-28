// The parts of an inbox item (docs/spec.md, "Inboxes"): a folder item's 3D files as a tree of the
// folders and files inside it. Each part of a folder is a path on disk, so it can be selected and
// filed on its own like an item, which is how a download holding several unrelated models is split.
// A zip's parts are listed but not filed separately: they aren't paths on disk.

import type { InboxItem, InnerFile } from "./api";

export type Part = {
  name: string;
  /** Relative to the item, with "/" separators. */
  rel: string;
  dir: boolean;
  /** The 3D files at or under this part. */
  files: InnerFile[];
  children: Part[];
};

/** The item's 3D files as a tree: folders first, then files, by name. */
export function partsOf(item: InboxItem): Part[] {
  const root: Part = { name: "", rel: "", dir: true, files: [], children: [] };
  for (const f of item.files) {
    const segments = f.relPath.split(/[\\/]/).filter(Boolean);
    let node = root;
    segments.forEach((name, i) => {
      const dir = i < segments.length - 1;
      let child = node.children.find((c) => c.name === name && c.dir === dir);
      if (!child) {
        child = { name, rel: segments.slice(0, i + 1).join("/"), dir, files: [], children: [] };
        node.children.push(child);
      }
      child.files.push(f);
      node = child;
    });
  }
  const sort = (parts: Part[]) => {
    parts.sort((a, b) => Number(b.dir) - Number(a.dir) || a.name.localeCompare(b.name, undefined, { numeric: true }));
    parts.forEach((p) => sort(p.children));
  };
  sort(root.children);
  return root.children;
}

/** The part's path on disk. */
export function partPath(item: InboxItem, rel: string): string {
  return `${item.path}\\${rel.replace(/\//g, "\\")}`;
}

/** Every path that can be selected in the tray: the items, and the parts of folder items. */
export function selectablePaths(items: InboxItem[]): Set<string> {
  const out = new Set<string>();
  for (const item of items) {
    out.add(item.path);
    if (item.kind !== "folder") continue;
    for (const f of item.files) {
      const segments = f.relPath.split(/[\\/]/).filter(Boolean);
      for (let i = 1; i <= segments.length; i++) out.add(partPath(item, segments.slice(0, i).join("/")));
    }
  }
  return out;
}

/** True when one path is the other or inside it: filing one would take the other with it. */
export function overlaps(a: string, b: string): boolean {
  const x = a.toLowerCase();
  const y = b.toLowerCase();
  return x === y || x.startsWith(`${y}\\`) || y.startsWith(`${x}\\`);
}

/** A 3D-file summary like "12 STL, 2 3MF". */
export function summarize(files: InnerFile[]): string {
  const byExt = new Map<string, number>();
  for (const f of files) {
    const ext = f.relPath.split(".").pop()?.toUpperCase() ?? "";
    byExt.set(ext, (byExt.get(ext) ?? 0) + 1);
  }
  return [...byExt].map(([ext, n]) => `${n} ${ext}`).join(", ");
}
