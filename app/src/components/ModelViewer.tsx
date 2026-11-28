// The 3D viewer in the model panel (docs/spec.md, "The 3D viewer"): every mesh directly in the model
// folder side by side on a grid, plus a file from a subfolder when it's selected; orbit to rotate,
// scroll to zoom, right-drag to pan. The selected file is highlighted. Below it, each part's size in
// mm, and a unit choice for OBJ files (they carry no unit).

import { useEffect, useMemo, useRef, useState } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { api, type ModelDetail } from "../api";
import { accentMaterial, addLights, clayMaterial, dimensions, dispose, frame, layOut, MESH_EXTS, parseMesh } from "../preview/mesh";
import { useApp } from "../store";

type Part = { rel: string; ext: string; dims: [number, number, number]; object: THREE.Group };

const ext = (rel: string) => rel.split(".").pop()?.toLowerCase() ?? "";

export function ModelViewer({ detail, selected }: { detail: ModelDetail; selected: string | null }) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const stage = useRef<{
    renderer: THREE.WebGLRenderer;
    scene: THREE.Scene;
    camera: THREE.PerspectiveCamera;
    controls: OrbitControls;
    render: () => void;
  } | null>(null);
  const [parts, setParts] = useState<Part[]>([]);
  const [state, setState] = useState<"loading" | "ready" | "empty" | "error">("loading");
  const { setFileUnit } = useApp.getState();

  // Which files to show, and their units: reload when either changes.
  const wanted = useMemo(
    () =>
      detail.files
        .filter((f) => f.kind === "mesh" && MESH_EXTS.includes(ext(f.relPath)) && (!f.relPath.includes("/") || f.relPath === selected))
        .map((f) => ({ rel: f.relPath, unit: f.unit })),
    [detail.files, selected],
  );
  const wantedKey = wanted.map((w) => `${w.rel}:${w.unit ?? "mm"}`).join("|");

  // The renderer lives as long as the panel shows this model.
  useEffect(() => {
    const canvas = canvasRef.current!;
    const renderer = new THREE.WebGLRenderer({ canvas, antialias: true, alpha: true });
    renderer.setPixelRatio(window.devicePixelRatio);
    const scene = new THREE.Scene();
    addLights(scene);
    const camera = new THREE.PerspectiveCamera(32, 1, 0.1, 10000);
    const controls = new OrbitControls(camera, canvas);
    controls.enableDamping = false;
    const render = () => renderer.render(scene, camera);
    controls.addEventListener("change", render);
    const resize = () => {
      const { clientWidth: w, clientHeight: h } = canvas;
      if (!w || !h) return;
      renderer.setSize(w, h, false);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      render();
    };
    const ro = new ResizeObserver(resize);
    ro.observe(canvas);
    stage.current = { renderer, scene, camera, controls, render };
    resize();
    return () => {
      ro.disconnect();
      controls.dispose();
      scene.traverse((o) => o instanceof THREE.Mesh && o.geometry.dispose());
      renderer.dispose();
      // Free the WebGL context now: Chromium allows ~16 and silently kills the oldest (which
      // would be the thumbnail renderer's) once a session has opened that many models.
      renderer.forceContextLoss();
      stage.current = null;
    };
  }, [detail.id]);

  // Load the parts.
  useEffect(() => {
    let cancelled = false;
    const s = stage.current;
    if (!s) return;
    if (!wanted.length) {
      setParts([]);
      setState("empty");
      return;
    }
    setState("loading");
    (async () => {
      const loaded: Part[] = [];
      for (const w of wanted) {
        const data = await api.readSource({ type: "store", modelId: detail.id, rel: w.rel });
        if (cancelled) return;
        const object = parseMesh(ext(w.rel), data, w.unit);
        loaded.push({ rel: w.rel, ext: ext(w.rel), dims: dimensions(object), object });
      }
      if (cancelled) {
        loaded.forEach((p) => dispose(p.object));
        return;
      }
      // Replace what was shown.
      for (const child of [...s.scene.children]) {
        if (child.userData.part || child.userData.grid) {
          s.scene.remove(child);
          dispose(child);
        }
      }
      const box = layOut(loaded.map((p) => p.object));
      for (const p of loaded) {
        p.object.userData.part = p.rel;
        s.scene.add(p.object);
      }
      const size = box.getSize(new THREE.Vector3());
      const extent = Math.max(size.x, size.z) * 1.4;
      const step = extent > 400 ? 50 : extent > 80 ? 10 : 5;
      const gridSize = Math.ceil(extent / step) * step;
      const grid = new THREE.GridHelper(gridSize, gridSize / step, 0x8a857c, 0x8a857c);
      (grid.material as THREE.Material).opacity = 0.25;
      (grid.material as THREE.Material).transparent = true;
      grid.userData.grid = true;
      s.scene.add(grid);
      s.controls.target.copy(frame(s.camera, box));
      s.controls.update();
      setParts(loaded);
      setState("ready");
    })().catch((err) => {
      console.warn("viewer failed", err);
      if (!cancelled) setState("error");
    });
    return () => {
      cancelled = true;
    };
    // wantedKey captures the files and units.
  }, [detail.id, wantedKey]);

  // Highlight the selected part.
  useEffect(() => {
    const s = stage.current;
    if (!s) return;
    for (const p of parts) {
      p.object.traverse((o) => {
        if (o instanceof THREE.Mesh) o.material = p.rel === selected ? accentMaterial : clayMaterial;
      });
    }
    s.render();
  }, [parts, selected]);

  return (
    <section className="viewer">
      <div className="viewer-stage">
        <canvas ref={canvasRef} aria-label="3D preview" />
        {state !== "ready" && (
          <div className="viewer-note">
            {state === "loading" ? "Loading…" : state === "empty" ? "No STL, OBJ or 3MF files to show" : "Couldn't show this model"}
          </div>
        )}
      </div>
      {parts.length > 0 && (
        <ul className="dims" aria-label="Part sizes">
          {parts.map((p) => {
            const file = detail.files.find((f) => f.relPath === p.rel);
            return (
              <li key={p.rel} className={p.rel === selected ? "selected" : ""} data-part={p.rel}>
                <span className="dims-name" title={p.rel}>
                  {p.rel}
                </span>
                <span className="dims-value">{p.dims.map(fmt).join(" × ")} mm</span>
                {p.ext === "obj" && (
                  <select
                    value={file?.unit ?? "mm"}
                    aria-label={`Unit of ${p.rel}`}
                    onChange={(e) => void setFileUnit(p.rel, e.target.value === "mm" ? null : e.target.value)}
                  >
                    <option value="mm">mm</option>
                    <option value="cm">cm</option>
                    <option value="m">m</option>
                    <option value="in">inch</option>
                  </select>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function fmt(n: number): string {
  return n >= 100 ? n.toFixed(0) : n.toFixed(1);
}
