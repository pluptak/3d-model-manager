// Loading meshes and staging them, shared by the thumbnail renderer and the 3D viewer
// (docs/spec.md, "The 3D viewer").
//
// Everything is in millimetres and stands on three's Y-up ground: STL and 3MF are Z-up (the print
// bed), so they are turned upright; OBJ is Y-up by convention and is left as it is. OBJ carries no
// unit, so it is read as mm unless the model sets another unit for that file.

import * as THREE from "three";
import { STLLoader } from "three/examples/jsm/loaders/STLLoader.js";
import { OBJLoader } from "three/examples/jsm/loaders/OBJLoader.js";
import { ThreeMFLoader } from "three/examples/jsm/loaders/3MFLoader.js";

export const UNIT_SCALE: Record<string, number> = { mm: 1, cm: 10, m: 1000, in: 25.4 };
export const MESH_EXTS = ["stl", "obj", "3mf"];

export const clayMaterial = new THREE.MeshStandardMaterial({ color: 0xcfc8bd, roughness: 0.72, metalness: 0.02 });
export const accentMaterial = new THREE.MeshStandardMaterial({ color: 0xe0773d, roughness: 0.6, metalness: 0.02 });

/** Parses a mesh file into a group in millimetres, standing on the ground plane's axes. */
export function parseMesh(ext: string, data: ArrayBuffer, unit: string | null = null): THREE.Group {
  let object: THREE.Object3D;
  let zUp = true;
  if (ext === "stl") {
    // STL facet normals are often zero or wrong (some exporters write "facet normal 0 0 0"), which
    // renders black. The geometry is unindexed, so recomputing gives exact flat face normals.
    const geometry = new STLLoader().parse(data);
    geometry.computeVertexNormals();
    object = new THREE.Mesh(geometry);
  } else if (ext === "obj") {
    object = new OBJLoader().parse(new TextDecoder().decode(data));
    zUp = false;
  } else if (ext === "3mf") {
    object = new ThreeMFLoader().parse(data);
  } else {
    throw new Error(`Can't show .${ext} files`);
  }
  object.traverse((o) => {
    if (o instanceof THREE.Mesh) {
      if (!o.geometry.getAttribute("normal")) o.geometry.computeVertexNormals();
      o.material = clayMaterial;
    }
  });
  if (zUp) object.rotation.x = -Math.PI / 2;
  object.scale.multiplyScalar(UNIT_SCALE[unit ?? "mm"] ?? 1);
  const group = new THREE.Group();
  group.add(object);
  group.updateMatrixWorld(true);
  return group;
}

/** Width × depth × height in mm: X, the bed's Y, and up. */
export function dimensions(object: THREE.Object3D): [number, number, number] {
  const size = new THREE.Box3().setFromObject(object).getSize(new THREE.Vector3());
  return [size.x, size.z, size.y];
}

/** Lays parts out side by side along X, each standing on the ground and centred in depth. */
export function layOut(parts: THREE.Object3D[]): THREE.Box3 {
  const boxes = parts.map((p) => new THREE.Box3().setFromObject(p));
  const biggest = Math.max(1, ...boxes.map((b) => Math.max(...b.getSize(new THREE.Vector3()).toArray())));
  const gap = biggest * 0.12;
  let x = 0;
  parts.forEach((part, i) => {
    const b = boxes[i];
    const size = b.getSize(new THREE.Vector3());
    const centre = b.getCenter(new THREE.Vector3());
    part.position.x += x - b.min.x;
    part.position.y += -b.min.y;
    part.position.z += -centre.z;
    part.updateMatrixWorld(true);
    x += size.x + gap;
  });
  // Centre the row on the origin.
  const shift = (x - gap) / 2;
  for (const part of parts) {
    part.position.x -= shift;
    part.updateMatrixWorld(true);
  }
  const all = new THREE.Box3();
  for (const p of parts) all.expandByObject(p);
  return all;
}

/** Lights for a neutral, readable look in both light and dark surroundings. */
export function addLights(scene: THREE.Scene) {
  scene.add(new THREE.HemisphereLight(0xffffff, 0x5a5750, 1.7));
  const key = new THREE.DirectionalLight(0xffffff, 1.5);
  key.position.set(1, 2, 1.4);
  scene.add(key);
  const fill = new THREE.DirectionalLight(0xffffff, 0.45);
  fill.position.set(-1.5, 0.8, -1);
  scene.add(fill);
}

/** Points the camera at the box from the front-right, above, so the whole box fits. */
export function frame(camera: THREE.PerspectiveCamera, box: THREE.Box3, direction = new THREE.Vector3(1, 0.8, 1.35)) {
  const sphere = box.getBoundingSphere(new THREE.Sphere());
  const vFov = (camera.fov * Math.PI) / 180;
  const hFov = 2 * Math.atan(Math.tan(vFov / 2) * camera.aspect);
  const radius = Math.max(sphere.radius, 0.5);
  const dist = (radius / Math.sin(Math.min(vFov, hFov) / 2)) * 1.04;
  camera.position.copy(sphere.center).addScaledVector(direction.normalize(), dist);
  camera.near = dist / 100;
  camera.far = dist * 20;
  camera.lookAt(sphere.center);
  camera.updateProjectionMatrix();
  return sphere.center;
}

export function dispose(object: THREE.Object3D) {
  object.traverse((o) => {
    if (o instanceof THREE.Mesh) o.geometry.dispose();
  });
}
