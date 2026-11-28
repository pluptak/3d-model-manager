// The thumbnail pipeline (docs/spec.md, "Thumbnails").
//
// Tiles and inbox rows ask for a thumbnail by key when they scroll into view. Requests are batched
// to the Rust side, which answers with the cached PNG or with what to render. Rendering happens
// here, one at a time, newest request first (what's on screen now): meshes through one shared
// offscreen WebGL renderer, photos and embedded pictures through a 2D canvas. The PNG goes back to
// Rust to be cached by key, and is shown through the asset protocol.

import * as THREE from "three";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useSyncExternalStore } from "react";
import { api, type Source } from "../api";
import { addLights, dispose, frame, layOut, parseMesh } from "./mesh";

const W = 400;
const H = 300;
const MAX_MESH_BYTES = 150 * 1024 * 1024;
/** One render may not hold up the queue longer than this. */
const RENDER_TIMEOUT_MS = 20_000;

function withTimeout<T>(p: Promise<T>, ms: number): Promise<T> {
  return new Promise((resolve, reject) => {
    const t = setTimeout(() => reject(new Error("timed out")), ms);
    p.then(
      (v) => {
        clearTimeout(t);
        resolve(v);
      },
      (e) => {
        clearTimeout(t);
        reject(e);
      },
    );
  });
}

export type ThumbJob = { kind: "model"; id: number; key: string } | { kind: "inbox"; path: string; key: string };

/** key → URL; null means no cover (show the icon). Absent means not known yet. */
const urls = new Map<string, string | null>();
const subscribers = new Map<string, Set<() => void>>();
const queued = new Map<string, ThumbJob>();
let running = false;

function publish(key: string, url: string | null) {
  urls.set(key, url);
  subscribers.get(key)?.forEach((fn) => fn());
}

function request(job: ThumbJob) {
  if (urls.has(job.key)) return;
  // Re-queue at the end: newest requests are served first.
  queued.delete(job.key);
  queued.set(job.key, job);
  void pump();
}

/** The thumbnail URL for a job: a string, null for "no cover", undefined while it's being made. */
export function useThumb(job: ThumbJob | null, visible: boolean): string | null | undefined {
  const key = job?.key ?? "";
  const url = useSyncExternalStore(
    (onChange) => {
      if (!key) return () => {};
      let set = subscribers.get(key);
      if (!set) subscribers.set(key, (set = new Set()));
      set.add(onChange);
      return () => set!.delete(onChange);
    },
    () => (key ? urls.get(key) : null),
  );
  useEffect(() => {
    if (job && visible) request(job);
    // The key identifies the job.
  }, [key, visible]);
  return url;
}

async function pump() {
  if (running) return;
  running = true;
  try {
    while (queued.size) {
      const batch = [...queued.values()].slice(-12).reverse();
      batch.forEach((j) => queued.delete(j.key));
      const models = batch.filter((j): j is Extract<ThumbJob, { kind: "model" }> => j.kind === "model");
      const items = batch.filter((j): j is Extract<ThumbJob, { kind: "inbox" }> => j.kind === "inbox");
      const [modelPlans, itemPlans] = await Promise.all([
        models.length ? api.thumbnailPlans(models.map((j) => j.id)).catch(() => []) : [],
        items.length ? api.inboxThumbnailPlans(items.map((j) => j.path)).catch(() => []) : [],
      ]);
      const pairs = [
        ...models.map((job, i) => [job, modelPlans[i]] as const),
        ...items.map((job, i) => [job, itemPlans[i]] as const),
      ];
      for (const [job, plan] of pairs) {
        if (!plan) publish(job.key, null);
        else if (plan.cached) publish(job.key, convertFileSrc(plan.cached));
        else if (!plan.source) publish(job.key, null);
        else {
          try {
            const png = await withTimeout(render(plan.source), RENDER_TIMEOUT_MS);
            const path = await api.saveThumbnail(plan.key, png);
            publish(job.key, convertFileSrc(path));
          } catch (err) {
            console.warn("thumbnail failed", job, err);
            publish(job.key, null);
          }
        }
      }
    }
  } finally {
    running = false;
  }
}

async function render(source: Source): Promise<Uint8Array> {
  if (source.kind === "mesh") {
    const data = await api.readSource(source.loc);
    if (data.byteLength > MAX_MESH_BYTES) throw new Error("too large to render");
    return renderMesh(parseMesh(source.ext, data));
  }
  const bytes = source.kind === "embedded" ? await api.readEmbedded(source.loc) : await api.readSource(source.loc);
  return renderImage(bytes, source.kind === "image" ? "cover" : "contain");
}

let renderer: THREE.WebGLRenderer | null = null;

function getRenderer(): THREE.WebGLRenderer {
  if (!renderer) {
    const r = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
    r.setPixelRatio(1);
    r.setSize(W, H, false);
    r.setClearColor(0x000000, 0);
    // If the context is ever lost, make a new renderer for the next thumbnail.
    r.domElement.addEventListener("webglcontextlost", () => {
      if (renderer === r) renderer = null;
    });
    renderer = r;
  }
  return renderer;
}

async function toPng(canvas: HTMLCanvasElement): Promise<Uint8Array> {
  const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
  if (!blob) throw new Error("couldn't encode the thumbnail");
  return new Uint8Array(await blob.arrayBuffer());
}

async function renderMesh(object: THREE.Group): Promise<Uint8Array> {
  const r = getRenderer();
  const scene = new THREE.Scene();
  addLights(scene);
  scene.add(object);
  const box = layOut([object]);
  const camera = new THREE.PerspectiveCamera(30, W / H, 0.1, 10000);
  frame(camera, box);
  r.render(scene, camera);
  const png = await toPng(r.domElement);
  dispose(object);
  return png;
}

async function renderImage(bytes: ArrayBuffer, fit: "cover" | "contain"): Promise<Uint8Array> {
  const bitmap = await createImageBitmap(new Blob([bytes]));
  const canvas = document.createElement("canvas");
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext("2d")!;
  const scale = fit === "cover" ? Math.max(W / bitmap.width, H / bitmap.height) : Math.min(W / bitmap.width, H / bitmap.height);
  const w = bitmap.width * scale;
  const h = bitmap.height * scale;
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(bitmap, (W - w) / 2, (H - h) / 2, w, h);
  bitmap.close();
  return toPng(canvas);
}

/**
 * Calls onVisible once the element comes within 300 px of the visible part of its scrolling
 * container (the grid, the inbox tray). The observer's root must be that container: with the
 * viewport as root, the container clips its children before the margin applies, so nothing below
 * the fold would count as near and thumbnails would only start when scrolled onto the screen.
 */
const callbacks = new Map<Element, () => void>();
const observersByRoot = new Map<Element | null, IntersectionObserver>();

function observerFor(root: Element | null): IntersectionObserver {
  let io = observersByRoot.get(root);
  if (!io) {
    const created: IntersectionObserver = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (e.isIntersecting) {
            callbacks.get(e.target)?.();
            callbacks.delete(e.target);
            created.unobserve(e.target);
          }
        }
      },
      { root, rootMargin: "300px" },
    );
    io = created;
    observersByRoot.set(root, io);
  }
  return io;
}

export function observeVisible(el: Element, onVisible: () => void): () => void {
  const root = el.closest(".grid, .tray-body");
  const io = observerFor(root);
  callbacks.set(el, onVisible);
  io.observe(el);
  return () => {
    callbacks.delete(el);
    io.unobserve(el);
  };
}
