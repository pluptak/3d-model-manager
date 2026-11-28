// Builds a good-looking store for the README screenshots: turned and extruded shapes instead of the
// dev store's boxes. It replaces app/dev-data (catalog and settings included).
//
//   npm --prefix app run demo-store                start fresh, settings point at the real folders
//   npm --prefix app run demo-store -- --drive Z:  settings say Z:\3D and Z:\Downloads instead
//
// With --drive, map the drive before starting the app, so the sidebar shows a short store path
// rather than your user folder:  subst Z: app\dev-data\demo   (and  subst Z: /d  afterwards).
// Then:  npm --prefix app run app,  node app/scripts/readme-shots.mjs

import { existsSync, mkdirSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { arc, box, extrude, extrudeRing, lathe, polygon, ringSector, zip } from "./mesh-kit.mjs";

const appDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const devData = join(appDir, "dev-data");
const demo = join(devData, "demo");
const store = join(demo, "3D");
const inbox = join(demo, "Downloads");
const driveArg = process.argv.indexOf("--drive");
const drive = driveArg > 0 ? process.argv[driveArg + 1]?.replace(/\\$/, "") : null;

if (existsSync(devData)) rmSync(devData, { recursive: true, force: true });

function write(path, content) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content);
}

// ---------------------------------------------------------------------------------------------
// Shapes (mm)

/** Smooth radius along height through [r, z] control points, sampled every `step` mm. */
function smoothProfile(points, step = 2) {
  const out = [];
  for (let i = 0; i < points.length - 1; i++) {
    const [r0, z0] = points[i];
    const [r1, z1] = points[i + 1];
    for (let z = z0; z < z1; z += step) {
      const t = (z - z0) / (z1 - z0);
      const s = t * t * (3 - 2 * t);
      out.push([r0 + (r1 - r0) * s, z]);
    }
  }
  out.push(points[points.length - 1]);
  return out;
}

const pawn = () =>
  lathe([[0, 0], [11, 0], [11, 2.5], [9.5, 4], [7, 5.5], [4.5, 14], [7, 16], [7, 17.5], [4, 18.5], ...arc(0, 24, 6, -0.84, Math.PI / 2, 16)]);

const rook = () => lathe([[0, 0], [12, 0], [12, 3], [9, 5], [7, 7], [6, 22], [8.5, 24], [8.5, 31], [6.5, 31], [6.5, 28], [0, 28]]);

const king = () =>
  lathe([[0, 0], [13, 0], [13, 3], [10, 5], [7, 8], [5, 27], [8.5, 29], [8.5, 31], [5, 32], [7.5, 37], [7.5, 39], [0, 39]])
    .add(box(-1.6, -1.6, 38, 1.6, 1.6, 50))
    .add(box(-5, -1.6, 43, 5, 1.6, 46.2));

const spinningTop = () => lathe([[0, 0], [3, 2], [20, 10], [22, 12], [20, 14], [6, 16], [4, 18], [4, 32], [0, 32]]);

function budVase() {
  const outer = smoothProfile([[20, 0], [30, 35], [24, 70], [10, 100], [13, 115], [14, 120]]);
  const inner = outer.filter(([, z]) => z >= 3).map(([r, z]) => [r - 2, z]).reverse();
  return lathe([[0, 0], ...outer, ...inner, [0, 3]], 72);
}

const plantPot = () => lathe([[0, 0], [30, 0], [38, 60], [42, 60], [42, 66], [37, 66], [28.5, 4], [0, 4]], 72);

const napkinRing = () =>
  lathe([
    ...arc(23, 2, 2, -Math.PI / 2, 0, 6),
    ...arc(23, 28, 2, 0, Math.PI / 2, 6),
    ...arc(22, 28, 2, Math.PI / 2, Math.PI, 6),
    ...arc(22, 2, 2, Math.PI, (3 * Math.PI) / 2, 6),
  ]);

const cableClip = () => ringSector(8, 5.5, 0.7, 2 * Math.PI - 0.7, 10).add(box(-13, -6, 0, -7.6, 6, 10));

function gear(teeth, rootR, tipR, thickness) {
  const outline = [];
  const p = (2 * Math.PI) / teeth;
  for (let k = 0; k < teeth; k++) {
    const a = k * p;
    for (const [da, r] of [[0, rootR], [0.25, tipR], [0.5, tipR], [0.75, rootR]]) {
      outline.push([r * Math.cos(a + da * p), r * Math.sin(a + da * p)]);
    }
  }
  return extrude(outline, thickness).add(lathe([[0, 0], [rootR * 0.38, 0], [rootR * 0.38, thickness + 6], [0, thickness + 6]]));
}

function hexNut() {
  const corners = polygon(6, 20 / Math.sqrt(3), Math.PI / 6);
  const outer = [];
  for (let e = 0; e < 6; e++) {
    const [x0, y0] = corners[e];
    const [x1, y1] = corners[(e + 1) % 6];
    for (let t = 0; t < 6; t++) outer.push([x0 + ((x1 - x0) * t) / 6, y0 + ((y1 - y0) * t) / 6]);
  }
  const inner = outer.map(([x, y]) => {
    const a = Math.atan2(y, x);
    return [6 * Math.cos(a), 6 * Math.sin(a)];
  });
  return extrudeRing(outer, inner, 9);
}

const spoolHolder = () => lathe([[4, 0], [28, 0], [28, 4], [12, 6], [11, 60], [14, 62], [14, 64], [4, 64]]);

function rocket() {
  const m = lathe([[0, 0], [8, 0], [9, 2], [9, 50], [8.5, 56], [7, 62], [4.5, 68], [2, 72], [0, 74]]);
  for (let k = 0; k < 3; k++) m.add(box(8, -0.8, 0, 19, 0.8, 16).rotateZ((2 * Math.PI * k) / 3));
  return m;
}

const yoyo = () =>
  lathe([[0, 0], [24, 0], [26, 3], [26, 13], [24, 16], [5, 17], [4, 19], [4, 21], [5, 23], [24, 24], [26, 27], [26, 37], [24, 40], [0, 40]]);

function roundedRect(w, h, r) {
  const cx = w / 2 - r;
  const cy = h / 2 - r;
  return [
    ...arc(cx, -cy, r, -Math.PI / 2, 0, 6),
    ...arc(cx, cy, r, 0, Math.PI / 2, 6),
    ...arc(-cx, cy, r, Math.PI / 2, Math.PI, 6),
    ...arc(-cx, -cy, r, Math.PI, (3 * Math.PI) / 2, 6),
  ];
}

const tag = () => extrude(roundedRect(50, 25, 5), 3);

const glider = () =>
  box(-30, -3, 0, 30, 3, 6)
    .add(box(-8, -45, 4, 8, 45, 6))
    .add(box(24, -12, 4, 30, 12, 5.5))
    .add(box(25, -0.8, 5, 30, 0.8, 14));

const frame = () => extrudeRing([[-30, -40], [30, -40], [30, 40], [-30, 40]], [[-25, -35], [25, -35], [25, 35], [-25, 35]], 10);

const hook = () =>
  ringSector(20, 14, Math.PI, 2 * Math.PI, 15)
    .add(box(14, 0, 0, 20, 60, 15))
    .add(box(10, 60, 0, 30, 66, 15));

const gcode = (name, minutes, grams, material) =>
  [
    `; generated by PrusaSlicer 2.8.1`,
    `G28 ; home`,
    `G1 X10 Y10 Z0.2 F3000`,
    `; estimated printing time (normal mode) = ${Math.floor(minutes / 60)}h ${minutes % 60}m 0s`,
    `; filament used [g] = ${grams}`,
    `; layer_height = 0.2`,
    `; printer_model = MK4`,
    `; filament_type = ${material}`,
    `; ${name}`,
    ``,
  ].join("\n");

// ---------------------------------------------------------------------------------------------
// The store

const models = {
  "Games/Chess set": { "pawn.stl": pawn, "rook.stl": rook, "king.stl": king },
  "Games/Spinning top": { "spinning_top.stl": spinningTop },
  "Household/Bud vase": { "bud_vase.stl": budVase },
  "Household/Plant pot": { "plant_pot.stl": plantPot },
  "Household/Napkin ring": { "napkin_ring.stl": napkinRing },
  "Household/Cable clip": { "cable_clip.stl": cableClip },
  "Tools/Spur gear": { "spur_gear_24t.stl": () => gear(24, 26, 30, 8) },
  "Tools/Hex nut M12": { "hex_nut_m12.stl": hexNut },
  "Tools/Spool holder": { "spool_holder.stl": spoolHolder, "spool_holder_0.2mm_PETG_MK4.gcode": gcode("spool holder", 134, 31.6, "PETG") },
  "Toys/Rocket": { "rocket.stl": rocket },
  "Toys/Yo-yo": { "yoyo.stl": yoyo },
  "Unsorted/Luggage tag": { "luggage_tag.stl": tag },
  "_Hidden/Gift for Sam": { "top.stl": spinningTop },
  // Things that don't fit Library\Model yet, for the tidy-up.
  "Toys/Kits/Glider": { "glider.stl": glider },
};
for (const [dir, files] of Object.entries(models)) {
  for (const [name, make] of Object.entries(files)) {
    // A shape builder, or the file's content as it is.
    const content = typeof make === "function" ? make() : make;
    write(join(store, dir, name), typeof content === "string" ? content : content.stl(name));
  }
}
write(join(store, "Tools", "gear-40t.stl"), gear(40, 38, 42, 6).stl("gear-40t"));
write(join(store, "keychain.stl"), tag().stl("keychain"));
mkdirSync(join(store, "_Trash"), { recursive: true });
mkdirSync(join(store, "_Backup"), { recursive: true });

// Inbox items, backdated so they count as settled straight away.
const settled = new Date(Date.now() - 60_000);
const inboxFiles = {
  "dice-set.zip": zip([
    ["dice-set/d6.stl", box(0, 0, 0, 16, 16, 16).stl("d6")],
    ["dice-set/README.txt", "Print at 0.12 mm."],
  ]),
  "headphone-hook/hook.stl": hook().stl("hook"),
  "lithophane-frame.stl": frame().stl("frame"),
};
for (const [rel, content] of Object.entries(inboxFiles)) write(join(inbox, rel), content);
for (const rel of [...Object.keys(inboxFiles), "headphone-hook"]) utimesSync(join(inbox, rel), settled, settled);

const shown = (p) => (drive ? p.replace(demo, drive) : p);
write(
  join(devData, "appdata", "settings.json"),
  JSON.stringify({ storeRoot: shown(store), inboxes: [shown(inbox)], trashDays: 30, backupsKept: 5, rescanMinutes: 10 }, null, 2),
);

console.log(`Demo store: ${store}`);
console.log(`Demo inbox: ${inbox}`);
if (drive) console.log(`Settings use ${shown(store)}; map it first:  subst ${drive} "${demo}"`);
