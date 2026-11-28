// Shapes and file writers for the generated stores (make-dev-store.mjs, make-demo-store.mjs).
//
// Meshes are lists of triangles, each [a, b, c] with points [x, y, z] in mm, Z up. Every builder
// gives each triangle an outward direction hint and flips the triangle to face it, so the renders
// (which cull back faces) look solid without careful winding by hand.

const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

/** A mesh under construction. */
export class Mesh {
  tris = [];

  /** Adds a triangle facing `out`; degenerate ones are dropped. */
  tri(a, b, c, out) {
    const n = cross(sub(b, a), sub(c, a));
    if (Math.hypot(...n) < 1e-9) return this;
    this.tris.push(dot(n, out) >= 0 ? [a, b, c] : [a, c, b]);
    return this;
  }

  quad(a, b, c, d, out) {
    return this.tri(a, b, c, out).tri(a, c, d, out);
  }

  add(other) {
    this.tris.push(...other.tris);
    return this;
  }

  /** Moves every point. */
  translate(dx, dy, dz) {
    this.tris = this.tris.map((t) => t.map(([x, y, z]) => [x + dx, y + dy, z + dz]));
    return this;
  }

  /** Rotates about the Z axis. */
  rotateZ(angle) {
    const c = Math.cos(angle);
    const s = Math.sin(angle);
    this.tris = this.tris.map((t) => t.map(([x, y, z]) => [x * c - y * s, x * s + y * c, z]));
    return this;
  }

  /** ASCII STL. Normals are left at zero: readers recompute them. */
  stl(name) {
    const r = (v) => +v.toFixed(4);
    let s = `solid ${name}\n`;
    for (const t of this.tris) {
      s += "  facet normal 0 0 0\n    outer loop\n";
      for (const p of t) s += `      vertex ${r(p[0])} ${r(p[1])} ${r(p[2])}\n`;
      s += "    endloop\n  endfacet\n";
    }
    return s + `endsolid ${name}\n`;
  }
}

/**
 * Turns a closed profile of [r, z] points around the Z axis. The profile runs counter-clockwise with
 * r to the right and z up: out along the bottom, up the outside, back along the top (and down the
 * inside, for a hollow shape). Points on the axis (r = 0) close the shape.
 */
export function lathe(profile, segments = 64) {
  const m = new Mesh();
  const at = ([r, z], a) => [r * Math.cos(a), r * Math.sin(a), z];
  for (let i = 0; i < profile.length; i++) {
    const p = profile[i];
    const q = profile[(i + 1) % profile.length];
    const nr = q[1] - p[1]; // outward normal of the segment in the r-z plane
    const nz = -(q[0] - p[0]);
    for (let j = 0; j < segments; j++) {
      const a0 = (2 * Math.PI * j) / segments;
      const a1 = (2 * Math.PI * (j + 1)) / segments;
      const mid = (a0 + a1) / 2;
      const out = [nr * Math.cos(mid), nr * Math.sin(mid), nz];
      m.quad(at(p, a0), at(q, a0), at(q, a1), at(p, a1), out);
    }
  }
  return m;
}

/** An arc of profile points around (cr, cz), from angle a0 to a1 (radians, counter-clockwise). */
export function arc(cr, cz, radius, a0, a1, steps = 12) {
  return Array.from({ length: steps + 1 }, (_, i) => {
    const a = a0 + ((a1 - a0) * i) / steps;
    return [cr + radius * Math.cos(a), cz + radius * Math.sin(a)];
  });
}

/** Extrudes a polygon that is star-shaped around the origin (counter-clockwise [x, y] points). */
export function extrude(outline, height, z0 = 0) {
  const m = new Mesh();
  const c0 = [0, 0, z0];
  const c1 = [0, 0, z0 + height];
  for (let i = 0; i < outline.length; i++) {
    const [x0, y0] = outline[i];
    const [x1, y1] = outline[(i + 1) % outline.length];
    m.tri(c1, [x0, y0, z0 + height], [x1, y1, z0 + height], [0, 0, 1]);
    m.tri(c0, [x0, y0, z0], [x1, y1, z0], [0, 0, -1]);
    m.quad([x0, y0, z0], [x1, y1, z0], [x1, y1, z0 + height], [x0, y0, z0 + height], [y1 - y0, -(x1 - x0), 0]);
  }
  return m;
}

/** Extrudes the band between two closed outlines with the same number of points (a ring, a nut). */
export function extrudeRing(outer, inner, height, z0 = 0) {
  const m = new Mesh();
  const z1 = z0 + height;
  const n = outer.length;
  for (let i = 0; i < n; i++) {
    const o0 = outer[i], o1 = outer[(i + 1) % n];
    const i0 = inner[i], i1 = inner[(i + 1) % n];
    m.quad([...o0, z1], [...o1, z1], [...i1, z1], [...i0, z1], [0, 0, 1]);
    m.quad([...o0, z0], [...o1, z0], [...i1, z0], [...i0, z0], [0, 0, -1]);
    m.quad([...o0, z0], [...o1, z0], [...o1, z1], [...o0, z1], [o1[1] - o0[1], -(o1[0] - o0[0]), 0]);
    m.quad([...i0, z0], [...i1, z0], [...i1, z1], [...i0, z1], [-(i1[1] - i0[1]), i1[0] - i0[0], 0]);
  }
  return m;
}

/** An open ring sector (a C shape) from angle a0 to a1, with its two ends closed. */
export function ringSector(rOuter, rInner, a0, a1, height, steps = 48) {
  const m = new Mesh();
  const pt = (r, a, z) => [r * Math.cos(a), r * Math.sin(a), z];
  for (let i = 0; i < steps; i++) {
    const a = a0 + ((a1 - a0) * i) / steps;
    const b = a0 + ((a1 - a0) * (i + 1)) / steps;
    const mid = (a + b) / 2;
    const radial = [Math.cos(mid), Math.sin(mid), 0];
    m.quad(pt(rOuter, a, height), pt(rOuter, b, height), pt(rInner, b, height), pt(rInner, a, height), [0, 0, 1]);
    m.quad(pt(rOuter, a, 0), pt(rOuter, b, 0), pt(rInner, b, 0), pt(rInner, a, 0), [0, 0, -1]);
    m.quad(pt(rOuter, a, 0), pt(rOuter, b, 0), pt(rOuter, b, height), pt(rOuter, a, height), radial);
    m.quad(pt(rInner, a, 0), pt(rInner, b, 0), pt(rInner, b, height), pt(rInner, a, height), radial.map((v) => -v));
  }
  for (const [a, sign] of [[a0, -1], [a1, 1]]) {
    const tangent = [-Math.sin(a) * sign, Math.cos(a) * sign, 0];
    m.quad(pt(rInner, a, 0), pt(rOuter, a, 0), pt(rOuter, a, height), pt(rInner, a, height), tangent);
  }
  return m;
}

/** An axis-aligned box from (x0, y0, z0) to (x1, y1, z1). */
export function box(x0, y0, z0, x1, y1, z1) {
  const m = new Mesh();
  const p = (x, y, z) => [x, y, z];
  m.quad(p(x0, y0, z0), p(x1, y0, z0), p(x1, y1, z0), p(x0, y1, z0), [0, 0, -1]);
  m.quad(p(x0, y0, z1), p(x1, y0, z1), p(x1, y1, z1), p(x0, y1, z1), [0, 0, 1]);
  m.quad(p(x0, y0, z0), p(x1, y0, z0), p(x1, y0, z1), p(x0, y0, z1), [0, -1, 0]);
  m.quad(p(x0, y1, z0), p(x1, y1, z0), p(x1, y1, z1), p(x0, y1, z1), [0, 1, 0]);
  m.quad(p(x0, y0, z0), p(x0, y1, z0), p(x0, y1, z1), p(x0, y0, z1), [-1, 0, 0]);
  m.quad(p(x1, y0, z0), p(x1, y1, z0), p(x1, y1, z1), p(x1, y0, z1), [1, 0, 0]);
  return m;
}

/** Points of a regular polygon, or of a circle when `n` is large. */
export const polygon = (n, radius, phase = 0) =>
  Array.from({ length: n }, (_, i) => {
    const a = phase + (2 * Math.PI * i) / n;
    return [radius * Math.cos(a), radius * Math.sin(a)];
  });

// ---------------------------------------------------------------------------------------------

/** A zip with stored (uncompressed) entries; enough for the inbox and filing to read. */
export function zip(entries) {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc32 = (buf) => {
    let c = 0xffffffff;
    for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (const [name, content] of entries) {
    const data = Buffer.from(content);
    const nameBuf = Buffer.from(name);
    const crc = crc32(data);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0x21, 12); // 1980-01-01
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBuf.length, 26);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(20, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(0x21, 14);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(data.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(nameBuf.length, 28);
    central.writeUInt32LE(offset, 42);
    locals.push(local, nameBuf, data);
    centrals.push(central, nameBuf);
    offset += local.length + nameBuf.length + data.length;
  }
  const cd = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(cd.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, cd, end]);
}
