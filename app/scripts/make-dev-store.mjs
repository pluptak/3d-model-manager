// Builds a throwaway store, inbox and settings under app/dev-data for development runs.
//
//   npm --prefix app run dev-store              build it (keeps an existing dev-data)
//   npm --prefix app run dev-store -- --fresh   delete app/dev-data first
//   npm --prefix app run dev-store -- --no-settings   leave settings out, to see first-run setup
//
// The store deliberately includes things that don't fit the layout (loose files, a grouping
// folder, a photos-only folder), a hidden model and reserved folders.

import { mkdirSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";

const appDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const devData = join(appDir, "dev-data");
const args = new Set(process.argv.slice(2));

if (args.has("--fresh") && existsSync(devData)) rmSync(devData, { recursive: true, force: true });

const store = join(devData, "store");
const inbox = join(devData, "inbox");
const appdata = join(devData, "appdata");

function write(path, content) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content);
}

function stlBox(name, sx, sy, sz) {
  const P = [[0, 0, 0], [sx, 0, 0], [sx, sy, 0], [0, sy, 0], [0, 0, sz], [sx, 0, sz], [sx, sy, sz], [0, sy, sz]];
  const F = [[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7], [0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7]];
  let s = `solid ${name}\n`;
  for (const f of F) {
    s += "  facet normal 0 0 0\n    outer loop\n";
    for (const i of f) s += `      vertex ${P[i].join(" ")}\n`;
    s += "    endloop\n  endfacet\n";
  }
  return s + `endsolid ${name}\n`;
}

// A solid-colour PNG, so photos are real images.
function png(w, h, [r, g, b]) {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (buf) => {
    let c = 0xffffffff;
    for (const byte of buf) c = crcTable[(c ^ byte) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type), data]);
    const c = Buffer.alloc(4);
    c.writeUInt32BE(crc(td));
    return Buffer.concat([len, td, c]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  const row = Buffer.concat([Buffer.from([0]), Buffer.from(Array.from({ length: w }, () => [r, g, b]).flat())]);
  const raw = Buffer.concat(Array.from({ length: h }, () => row));
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

// A zip with stored (uncompressed) entries; enough for the inbox and filing to read.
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

// PrusaSlicer-style G-code with an embedded PNG thumbnail (base64 in comment lines).
function gcode(name, minutes, grams, rgb = [214, 120, 64]) {
  const b64 = png(96, 72, rgb).toString("base64");
  const lines = b64.match(/.{1,78}/g).map((l) => `; ${l}`);
  return [
    `; generated by PrusaSlicer 2.8.1 on 2026-11-20`,
    `; thumbnail begin 96x72 ${b64.length}`,
    ...lines,
    `; thumbnail end`,
    `G28 ; home`,
    `G1 X10 Y10 Z0.2 F3000`,
    `; estimated printing time (normal mode) = ${Math.floor(minutes / 60)}h ${minutes % 60}m 0s`,
    `; filament used [g] = ${grams}`,
    `; layer_height = 0.2`,
    `; printer_model = MK4`,
    `; filament_type = PLA`,
    `; ${name}`,
    ``,
  ].join("\n");
}

// A Y-up OBJ box (OBJ convention), with sizes in whatever unit the caller means.
function objBox(sx, sy, sz) {
  const v = [[0, 0, 0], [sx, 0, 0], [sx, sy, 0], [0, sy, 0], [0, 0, sz], [sx, 0, sz], [sx, sy, sz], [0, sy, sz]];
  const f = [[1, 3, 2], [1, 4, 3], [5, 6, 7], [5, 7, 8], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6], [3, 4, 8], [3, 8, 7], [4, 1, 5], [4, 5, 8]];
  return [...v.map((p) => `v ${p.join(" ")}`), ...f.map((t) => `f ${t.join(" ")}`), ""].join("\n");
}

// A real 3MF: a box mesh plus Metadata/thumbnail.png.
function threeMf(sx, sy, sz, rgb) {
  const P = [[0, 0, 0], [sx, 0, 0], [sx, sy, 0], [0, sy, 0], [0, 0, sz], [sx, 0, sz], [sx, sy, sz], [0, sy, sz]];
  const T = [[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7], [0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5], [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7]];
  const model = `<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
 <resources>
  <object id="1" type="model">
   <mesh>
    <vertices>${P.map(([x, y, z]) => `<vertex x="${x}" y="${y}" z="${z}"/>`).join("")}</vertices>
    <triangles>${T.map(([a, b, c]) => `<triangle v1="${a}" v2="${b}" v3="${c}"/>`).join("")}</triangles>
   </mesh>
  </object>
 </resources>
 <build><item objectid="1"/></build>
</model>`;
  return zip([
    ["[Content_Types].xml", `<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/><Default Extension="png" ContentType="image/png"/></Types>`],
    ["_rels/.rels", `<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/><Relationship Target="/Metadata/thumbnail.png" Id="rel1" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail"/></Relationships>`],
    ["3D/3dmodel.model", model],
    ["Metadata/thumbnail.png", png(96, 96, rgb)],
  ]);
}

const models = {
  "Miniatures/Goblin": { "goblin_body.stl": [25, 18, 40], "goblin_base.stl": [30, 30, 4], "photo.png": [190, 120, 90], "supported/goblin_supported.stl": [25, 18, 44] },
  "Miniatures/Dragon bust": { "dragon_bust.stl": [60, 50, 80], "dragon_bust_0.12mm_PLA.gcode": "gcode" },
  "Miniatures/Benchy": { "3DBenchy.stl": [60, 31, 48], "3DBenchy_0.2mm_PLA_MK4.gcode": "gcode", "benchy.png": [70, 130, 180] },
  "Miniatures/Knight": { "knight.stl": [22, 22, 38] },
  "Tools/Cable clip": { "cable-clip.stl": [30, 8, 5] },
  "Tools/Hex key holder": { "hex_holder.stl": [80, 20, 30], "supported/hex_holder_supports.stl": [80, 20, 30], "README.txt": "Print upright." },
  "Tools/Bit organiser": { "bit_organiser.stl": [120, 60, 20], "bit_organiser.scad": "cube([120,60,20]);" },
  "Tools/Calipers stand": { "stand.stl": [40, 40, 90], "stand.step": "ISO-10303-21;" },
  "Tools/Reference photos": { "bench.png": [120, 120, 120] },
  "Terrain/Ruined wall": { "wall_a.stl": [100, 10, 60], "wall_b.stl": [80, 10, 50] },
  "Terrain/Stone bridge": { "bridge.stl": [150, 50, 40], "bridge.blend": "BLENDER" },
  "Terrain/Crates": { "crate_small.stl": [20, 20, 20], "crate_large.stl": [35, 35, 35], "crates.png": [150, 110, 60] },
  "Household/Plant pot": { "pot.stl": [90, 90, 85] },
  "Household/Drawer label": { "label.stl": [60, 20, 2] },
  "Household/Desk tidy": { "desk_tidy.3mf": threeMf(90, 60, 70, [96, 140, 210]) },
  "Household/Wall hook": { "hook.obj": objBox(0.05, 0.08, 0.02) }, // written in metres
  "Unsorted/Spool holder print": { "spool_holder_0.2mm_PETG.gcode": gcode("spool holder", 222, 48.2, [120, 190, 110]) },
  "Miniatures/DnD/Monsters/Orc": { "orc.stl": [24, 20, 36] },
  "Miniatures/DnD/Heroes/Ranger": { "ranger.stl": [22, 22, 37] },
  "_Hidden/Secret project": { "secret.stl": [50, 50, 50] },
  "Unsorted/benchy-remix": { "benchy_remix.stl": [60, 31, 48] },
};

for (const [dir, files] of Object.entries(models)) {
  for (const [name, spec] of Object.entries(files)) {
    const path = join(store, dir, name);
    if (Array.isArray(spec) && name.endsWith(".png")) write(path, png(64, 48, spec));
    else if (Array.isArray(spec)) write(path, stlBox(name.replace(/\W/g, "_"), ...spec));
    else if (spec === "gcode") write(path, gcode(name, 95, 21.4));
    else write(path, spec); // a string or a Buffer
  }
}
write(join(store, "Tools", "loose-wrench.stl"), stlBox("wrench", 100, 20, 5));
write(join(store, "stray-root-file.stl"), stlBox("stray", 10, 10, 10));
mkdirSync(join(store, "_Trash"), { recursive: true });
mkdirSync(join(store, "_Backup"), { recursive: true });

// Inbox items are backdated by a minute so they count as settled straight away.
const settled = new Date(Date.now() - 60_000);
const inboxFiles = {
  "calibration-cube.stl": stlBox("cube", 20, 20, 20),
  "phone-stand/phone_stand.stl": stlBox("stand", 70, 60, 90),
  "phone-stand/phone_stand.png": png(64, 48, [80, 160, 110]),
  "goblin-v2.zip": zip([
    ["goblin-v2/goblin_v2.stl", stlBox("goblin_v2", 26, 19, 42)],
    ["goblin-v2/images/render.png", png(64, 48, [170, 90, 60])],
    ["goblin-v2/LICENSE.txt", "CC BY 4.0"],
  ]),
  "manual.pdf": "%PDF-1.4 not a 3D file",
  "big-model.zip.crdownload": "partial",
};
for (const [rel, content] of Object.entries(inboxFiles)) write(join(inbox, rel), content);
const { utimesSync } = await import("node:fs");
for (const rel of [...Object.keys(inboxFiles), "phone-stand"]) utimesSync(join(inbox, rel), settled, settled);

// A stand-in slicer: records the paths "Open in slicer" passes it, for ui-check.
const fakeSlicer = join(devData, "fake-slicer.cmd");
write(fakeSlicer, '@echo off\r\necho %*> "%~dp0slicer-args.txt"\r\n');

if (!args.has("--no-settings")) {
  write(
    join(appdata, "settings.json"),
    JSON.stringify(
      { storeRoot: store, inboxes: [inbox], slicerName: "Fake slicer", slicerPath: fakeSlicer, trashDays: 30, backupsKept: 5, rescanMinutes: 10 },
      null,
      2,
    ),
  );
}

console.log(`Dev store: ${store}`);
console.log(`Dev inbox: ${inbox}`);
console.log(args.has("--no-settings") ? "No settings written (first-run setup will show)." : `Settings: ${join(appdata, "settings.json")}`);
