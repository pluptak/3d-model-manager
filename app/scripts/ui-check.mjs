// Drives the running dev app (npm --prefix app run app) over DevTools and checks it end to end
// against the generated dev store. Milestone 1: libraries, misfits, search, the hidden library,
// tags and notes. Milestone 2: the inbox, filing by real pointer drags (file, zip, clash, merge
// onto a tile), Ignore and Recycle, checked on disk. Then, in order: thumbnails, the viewer and
// G-code (3); library and model operations, the trash and the slicer (4); the watcher, orphans,
// backups and the unreachable store (5); the tidy-up (6); then splitting an inbox folder into
// models and dropping on the open library; then merging models, the tray's height, inbox items in
// the side panel, reviewing details from a source page, dragging out, and splitting a model.
// Explorer drops can't be scripted, nor a drop into another app.
// Screenshots go to the folder given as the first argument (default app/dev-data/screens).
//
//   npm --prefix app run ui-check -- <screenshot-folder>
//
// Expects a fresh dev store (npm --prefix app run dev-store -- --fresh) so counts are known.

import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { connect, sleep } from "./cdp.mjs";

const appDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const shots = resolve(process.argv[2] ?? join(appDir, "dev-data", "screens"));
mkdirSync(shots, { recursive: true });

const app = await connect();
const failures = [];
const check = (name, ok, detail = "") => {
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}${detail ? `  (${detail})` : ""}`);
  if (!ok) failures.push(name);
};
const text = (sel) => app.evaluate(`[...document.querySelectorAll(${JSON.stringify(sel)})].map(e => e.textContent.trim())`);
const count = (sel) => app.evaluate(`document.querySelectorAll(${JSON.stringify(sel)}).length`);
const scanIdle = `!document.querySelector('.scan-line')?.textContent.startsWith('Scanning')`;

await app.waitFor(`document.querySelectorAll('.tile').length > 0`, 60000);
await app.waitFor(scanIdle, 60000);

// Start from the launch state, whatever someone clicked in the window before.
if (await count('.toolbar .icon-button[aria-pressed="true"]')) await app.click('.toolbar .icon-button[aria-pressed="true"]');
await app.type(".search input", "");
if (await count(".toolbar .chip.active")) await app.click(".toolbar .chip.active");
await app.evaluate(`(() => { const s = document.querySelector('.toolbar select'); if (s && s.value) { Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(s, ''); s.dispatchEvent(new Event('change', { bubbles: true })); } })()`);
await app.click(".sidebar .nav-item");
if (await count(".panel-close")) await app.click(".panel-close");
await sleep(600);
await app.screenshot(join(shots, "1-all-models.png"));

const libs = await text("[data-library] .label");
check("libraries listed, hidden one absent", JSON.stringify(libs) === JSON.stringify(["Household", "Miniatures", "Terrain", "Tools", "Unsorted"]), libs.join(", "));
check("all models count", (await count(".tile")) === 19, `${await count(".tile")} tiles`);

const misfitCount = await app.evaluate(`document.querySelector('.nav-item .count.warn')?.textContent`);
check("misfits counted", misfitCount === "4", `count ${misfitCount}`);

await app.type(".search input", "secret");
await sleep(600);
check("hidden model not found by search", (await count(".tile")) === 0);

await app.click(".toolbar .icon-button[aria-pressed]");
await sleep(600);
check("show hidden: search finds it", (await count(".tile")) === 1);
check("show hidden: library listed", (await text("[data-library] .label")).includes("Hidden"));
await app.screenshot(join(shots, "2-show-hidden.png"));
await app.click(".toolbar .icon-button[aria-pressed]");
await sleep(600);
check("hide again: gone", (await count(".tile")) === 0 && !(await text("[data-library] .label")).includes("Hidden"));

await app.type(".search input", "");
await sleep(600);
await app.click('[data-library="Miniatures"]');
await sleep(500);
check("library view", (await count(".tile")) === 5, `${await count(".tile")} tiles`);

await app.click('.tile[data-model="Goblin"]');
await app.waitFor(`document.querySelector('.panel h2')?.textContent === 'Goblin'`);
check("panel lists Goblin's files", (await count(".files li")) === 4, `${await count(".files li")} files`);

await app.type(".tag-editor input", "DnD,");
await sleep(600);
check("tag added and normalised", (await text(".tag-editor .chip")).join() === "dnd");
check("tag appears in sidebar", (await text(".tag-cloud .chip")).some((t) => t.startsWith("dnd")));

// Switch models straight after typing (no blur, under the autosave delay): the unmount flush saves.
await app.type("#notes", "0.12 mm layers, no supports");
await app.click('.tile[data-model="Knight"]');
await app.waitFor(`document.querySelector('.panel h2')?.textContent === 'Knight'`);
await app.click('.tile[data-model="Goblin"]');
await app.waitFor(`document.querySelector('.panel h2')?.textContent === 'Goblin'`);
check("notes saved", (await app.evaluate(`document.querySelector('#notes').value`)) === "0.12 mm layers, no supports");
await app.screenshot(join(shots, "3-model-panel.png"));

await app.click(".tag-cloud .chip");
await sleep(500);
check("tag filter", (await count(".tile")) === 1);
await app.click(".tag-cloud .chip");
await sleep(300);

await app.click(".nav-item .count.warn");
await sleep(500);
const misfitRows = await count(".misfits tbody tr");
check("misfits view", misfitRows === 4, `${misfitRows} rows`);
await app.screenshot(join(shots, "4-misfits.png"));
await app.click(".nav-item");
await sleep(400);

const devData = join(appDir, "dev-data");
const files = (dir) => (existsSync(dir) ? readdirSync(dir, { recursive: true }).map((f) => String(f).replace(/\\/g, "/")).sort() : []);

// ---------------------------------------------------------------- milestone 3: previews
const tileImg = (name) => `.tile[data-model="${name}"] .thumb img`;
const openModel = async (name) => {
  await app.click(`.tile[data-model="${name}"]`);
  await app.waitFor(`document.querySelector('.panel h2')?.textContent === ${JSON.stringify(name)}`);
};
const dims = () => text(".dims .dims-value");

for (const name of ["Desk tidy", "Spool holder print", "Knight", "Goblin", "Reference photos", "DnD", "Wall hook", "Benchy"]) {
  await app.center(`.tile[data-model="${name}"]`); // scrolls it into view
  try {
    await app.waitFor(`!!document.querySelector(${JSON.stringify(tileImg(name))})`, 30000);
    check(`thumbnail shown: ${name}`, true);
  } catch {
    check(`thumbnail shown: ${name}`, false);
  }
}
const cached = files(join(devData, "appdata", "cache", "thumbs")).filter((f) => f.endsWith(".png"));
check("thumbnails cached as PNG files", cached.length >= 8, `${cached.length} cached`);
await app.evaluate(`document.querySelector('.grid').scrollTop = 0`);
await sleep(300);
await app.screenshot(join(shots, "9-thumbnails.png"));

await openModel("Knight");
await app.waitFor(`document.querySelectorAll('.dims li').length === 1`, 20000);
check("viewer: Knight measures 22 × 22 × 38 mm", (await dims()).join() === "22.0 × 22.0 × 38.0 mm", (await dims()).join());

await openModel("Desk tidy");
await app.waitFor(`document.querySelectorAll('.dims li').length === 1`, 20000);
check("viewer: 3MF loads standing up, 90 × 60 × 70 mm", (await dims()).join() === "90.0 × 60.0 × 70.0 mm", (await dims()).join());

await openModel("Goblin");
await app.waitFor(`document.querySelectorAll('.dims li').length === 2`, 20000);
check("viewer: only the parts directly in the folder", JSON.stringify(await text(".dims .dims-name")) === JSON.stringify(["goblin_base.stl", "goblin_body.stl"]));
await app.click('[data-file="supported/goblin_supported.stl"]');
await app.waitFor(`document.querySelectorAll('.dims li').length === 3`, 20000);
check("viewer: a selected subfolder file joins, highlighted", (await app.evaluate(`document.querySelector('.dims li.selected')?.dataset.part`)) === "supported/goblin_supported.stl");
await sleep(400);
await app.screenshot(join(shots, "10-viewer-goblin.png"));

// Pinning a cover gives a new thumbnail; unpinning brings the old one back.
await app.center('.tile[data-model="Goblin"]');
await app.waitFor(`!!document.querySelector(${JSON.stringify(tileImg("Goblin"))})`, 30000);
const before = await app.evaluate(`document.querySelector(${JSON.stringify(tileImg("Goblin"))})?.src`);
await app.click('[aria-label="Use goblin_body.stl as cover"]');
await app.waitFor(`(() => { const s = document.querySelector(${JSON.stringify(tileImg("Goblin"))})?.src; return s && s !== ${JSON.stringify(before)}; })()`, 30000);
check("pinned cover: the tile re-renders", true);
check("pinned cover: badge shown", (await text('[data-file="goblin_body.stl"] .cover-badge')).join() === "Cover");
await app.click('[aria-label="Unpin goblin_body.stl as cover"]');
await app.waitFor(`document.querySelector(${JSON.stringify(tileImg("Goblin"))})?.src === ${JSON.stringify(before)}`, 30000);
check("unpinned: back to the photo cover", true);

await openModel("Wall hook");
await app.waitFor(`document.querySelectorAll('.dims li').length === 1`, 20000);
await app.evaluate(`(() => { const s = document.querySelector('.dims select'); Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(s, 'm'); s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
await app.waitFor(`document.querySelector('.dims .dims-value')?.textContent === '50.0 × 20.0 × 80.0 mm'`, 20000);
check("OBJ in metres: unit set to m gives 50 × 20 × 80 mm", true);
await app.screenshot(join(shots, "11-wall-hook-metres.png"));

await openModel("Benchy");
await app.waitFor(`!!document.querySelector('.gcode-card dl') && !!document.querySelector('.gcode-card img')`, 20000);
const gcodeText = await app.evaluate(`document.querySelector('.gcode-card dl').textContent`);
for (const want of ["1h 35m", "21.4 g", "PLA", "0.2 mm", "MK4", "PrusaSlicer 2.8.1"]) {
  check(`G-code info shows ${want}`, gcodeText.includes(want));
}
await app.screenshot(join(shots, "12-benchy-gcode.png"));
await app.click(".panel-close");

await app.waitFor(`document.querySelectorAll('.inbox-row .inbox-thumb').length === 3`, 30000);
check("inbox items show thumbnails (file, folder, zip)", true);

// ---------------------------------------------------------------- milestone 2: inbox and filing
const store = join(devData, "store");
const inboxDir = join(devData, "inbox");
const recycleDir = join(devData, "recycle");
const dropIn = (name, content = "solid test\nendsolid test\n") => {
  const p = join(inboxDir, name);
  writeFileSync(p, content);
  const old = new Date(Date.now() - 60_000);
  utimesSync(p, old, old);
};
const inboxNames = () => text(".inbox-row .inbox-name");
const waitInbox = (cond) => app.waitFor(`(() => { const n = [...document.querySelectorAll('.inbox-row .inbox-name')].map(e => e.textContent); return ${cond}; })()`, 15000);

await app.waitFor(`document.querySelectorAll('.inbox-row').length > 0`, 15000);
const initial = await inboxNames();
check(
  "inbox lists the zip, the file and the folder only",
  JSON.stringify([...initial].sort()) === JSON.stringify(["calibration-cube.stl", "goblin-v2.zip", "phone-stand"]),
  initial.join(", "),
);
check("partial download counted as still downloading", /1 still downloading/.test(await app.evaluate(`document.querySelector('.tray-status').textContent`)));
await app.click('[data-inbox-item="goblin-v2.zip"] .icon-only[aria-expanded]');
await app.click('[data-inbox-item="goblin-v2.zip"] [data-inbox-part="goblin-v2"] .icon-only[aria-expanded]');
const zipParts = await app.evaluate(`[...document.querySelectorAll('[data-inbox-item="goblin-v2.zip"] [data-inbox-part]')].map((li) => li.dataset.inboxPart).join()`);
check("zip contents listed from inside, as a tree", zipParts === "goblin-v2,goblin-v2/goblin_v2.stl", zipParts);
check("a zip's parts say to extract it first", (await text('[data-inbox-item="goblin-v2.zip"] .parts-hint')).join().startsWith("Extract the zip"));
await app.screenshot(join(shots, "5-inbox.png"));

// A loose file onto a library.
let hover = await app.drag('[data-inbox-item="calibration-cube.stl"] .inbox-name', '[data-library="Tools"]');
check("drag highlights the library under the pointer", hover?.startsWith("library:"), hover);
await waitInbox(`!n.includes('calibration-cube.stl')`);
check("file filed as its own model folder", files(join(store, "Tools", "calibration-cube")).join() === "calibration-cube.stl");
check("original removed from the inbox folder", !existsSync(join(inboxDir, "calibration-cube.stl")));
await app.waitFor(`document.querySelector('.panel h2')?.textContent === 'calibration-cube'`);
check("filed model opens in the panel", true);

// A zip onto a library: extracted without its wrapper folder, zip recycled.
await app.drag('[data-inbox-item="goblin-v2.zip"] .inbox-name', '[data-library="Miniatures"]');
await waitInbox(`!n.includes('goblin-v2.zip')`);
check("zip extracted without its wrapper", files(join(store, "Miniatures", "goblin-v2")).join() === "LICENSE.txt,goblin_v2.stl,images,images/render.png", files(join(store, "Miniatures", "goblin-v2")).join());
check("zip went to the (dev) Recycle Bin", existsSync(join(recycleDir, "goblin-v2.zip")));

// A name clash: ask, then save as "(2)".
dropIn("Cable clip.stl");
await waitInbox(`n.includes('Cable clip.stl')`);
await app.drag('[data-inbox-item="Cable clip.stl"] .inbox-name', '[data-library="Tools"]');
await app.waitFor(`!!document.querySelector('#clash-title')`);
check("clash prompt names the model and library", (await app.evaluate(`document.querySelector('#clash-title').textContent`)) === "“Cable clip” already exists in Tools");
await app.screenshot(join(shots, "6-clash.png"));
await app.click('[data-choice="suffix"]');
await waitInbox(`!n.includes('Cable clip.stl')`);
check("saved as Cable clip (2)", files(join(store, "Tools", "Cable clip (2)")).join() === "Cable clip.stl");
check("original model untouched", files(join(store, "Tools", "Cable clip")).join() === "cable-clip.stl");

// A folder onto a model tile: merged into it.
await app.click('[data-library="Miniatures"]');
await app.waitFor(`!!document.querySelector('.tile[data-model="Knight"]')`);
hover = await app.drag('[data-inbox-item="phone-stand"] .inbox-name', '.tile[data-model="Knight"]');
check("drag highlights the model tile", hover?.startsWith("model:"), hover);
await waitInbox(`!n.includes('phone-stand')`);
check("folder merged into the model", files(join(store, "Miniatures", "Knight")).join() === "knight.stl,phone_stand.png,phone_stand.stl", files(join(store, "Miniatures", "Knight")).join());

// Ignore and Recycle.
dropIn("ignore-me.stl");
dropIn("recycle-me.stl");
await waitInbox(`n.includes('ignore-me.stl') && n.includes('recycle-me.stl')`);
await app.click('[aria-label="Ignore ignore-me.stl"]');
await waitInbox(`!n.includes('ignore-me.stl')`);
check("ignored item leaves the inbox but stays on disk", existsSync(join(inboxDir, "ignore-me.stl")));
await app.click('[aria-label="Recycle recycle-me.stl"]');
await waitInbox(`!n.includes('recycle-me.stl')`);
check("recycled item moved out of the inbox folder", !existsSync(join(inboxDir, "recycle-me.stl")) && existsSync(join(recycleDir, "recycle-me.stl")));

await app.click(".sidebar-foot .ghost-button");
await app.waitFor(`[...document.querySelectorAll('.path-list li span')].some(s => s.textContent.endsWith('ignore-me.stl'))`);
check("settings lists the ignored item", true);
await app.screenshot(join(shots, "7-settings-ignored.png"));
await app.evaluate(`[...document.querySelectorAll('.path-list li')].find(li => li.textContent.includes('ignore-me.stl')).querySelector('button').click()`);
await sleep(300);
await app.click(".dialog-actions .ghost-button");
await waitInbox(`n.includes('ignore-me.stl')`);
check("un-ignored item comes back", true);
await app.click('[aria-label="Recycle ignore-me.stl"]');
await waitInbox(`!n.includes('ignore-me.stl')`);
await app.screenshot(join(shots, "8-after-filing.png"));

// ---------------------------------------------------------------- milestone 4: store operations
const contextMenu = (sel) =>
  app.evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(sel)});
    el.scrollIntoView({ block: 'nearest' });
    const r = el.getBoundingClientRect();
    el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: r.left + 20, clientY: r.top + 20 }));
  })()`);
const answer = async (value) => {
  await app.waitFor(`!!document.querySelector('#dialog-title')`);
  if (value !== undefined) await app.type(".dialog-input", value);
  await app.click('[data-dialog="confirm"]');
};
const toastText = () => app.evaluate(`[...document.querySelectorAll('.toast')].map(t => t.textContent).join(' | ')`);
const exists = (rel) => existsSync(join(store, ...rel.split("/")));

// Libraries: create, rename.
await app.click('[aria-label="New library"]');
await answer("Prints");
await app.waitFor(`!!document.querySelector('[data-library="Prints"]')`);
await app.waitFor(`document.querySelector('.toolbar h1')?.textContent === 'Prints'`, 15000).catch(() => {});
check("new library: listed, folder created, opened", exists("Prints") && (await app.evaluate(`document.querySelector('.toolbar h1').textContent`)) === "Prints");
await contextMenu('[data-library="Prints"]');
await app.click('[data-menu="Rename…"]');
await answer("Printed parts");
await app.waitFor(`!!document.querySelector('[data-library="Printed parts"]')`);
check("library renamed on disk", exists("Printed parts") && !exists("Prints"));

// Models: move by dragging a tile onto a library, rename, move back through the menu.
await app.click('[data-library="Household"]');
await app.waitFor(`!!document.querySelector('.tile[data-model="Drawer label"]')`);
hover = await app.drag('.tile[data-model="Drawer label"] .tile-name', '[data-library="Printed parts"]');
check("tile drag highlights the library", hover?.startsWith("library:"), hover);
await app.waitFor(`!document.querySelector('.tile[data-model="Drawer label"]')`);
check("model moved by drag", exists("Printed parts/Drawer label/label.stl") && !exists("Household/Drawer label"));

await app.click('[data-library="Printed parts"]');
await openModel("Drawer label");
await app.click('[aria-label="More actions"]');
await app.click('[data-menu="Rename…"]');
await answer("Drawer label v2");
await app.waitFor(`document.querySelector('.panel h2')?.textContent === 'Drawer label v2'`);
check("model renamed on disk", exists("Printed parts/Drawer label v2/label.stl"));
await app.click('[aria-label="More actions"]');
await app.click('[data-menu="Move to"]');
await app.click('[data-menu="Household"]');
await app.waitFor(`!document.querySelector('.tile[data-model="Drawer label v2"]')`);
check("model moved back through the menu", exists("Household/Drawer label v2/label.stl"));

// A move onto a name that's taken asks, then numbers.
mkdirSync(join(store, "Printed parts", "Plant pot"), { recursive: true });
writeFileSync(join(store, "Printed parts", "Plant pot", "other.stl"), "solid other\nendsolid other\n");
await app.click('[data-library="Household"]');
await app.waitFor(`!!document.querySelector('.tile[data-model="Plant pot"]')`);
await app.drag('.tile[data-model="Plant pot"] .tile-name', '[data-library="Printed parts"]');
await app.waitFor(`document.querySelector('#dialog-title')?.textContent.includes('already exists')`);
await app.click('[data-dialog="confirm"]');
await app.waitFor(`!document.querySelector('.tile[data-model="Plant pot"]')`);
check("move clash: saved as Plant pot (2)", exists("Printed parts/Plant pot (2)/pot.stl") && exists("Printed parts/Plant pot/other.stl"));

// Hide, then bring it back.
await contextMenu('.tile[data-model="Desk tidy"]');
await app.click('[data-menu="Hide"]');
await app.waitFor(`!document.querySelector('.tile[data-model="Desk tidy"]')`);
check("hidden: gone from view, moved to _Hidden", exists("_Hidden/Desk tidy/desk_tidy.3mf"));
await app.click('.toolbar .icon-button[aria-pressed]');
await app.click('[data-library="_Hidden"]');
await app.waitFor(`!!document.querySelector('.tile[data-model="Desk tidy"]')`);
await contextMenu('.tile[data-model="Desk tidy"]');
await app.click('[data-menu="Move out of Hidden"]');
await app.click('[data-menu="Household"]');
await app.waitFor(`!document.querySelector('.tile[data-model="Desk tidy"]')`);
check("unhidden back to Household", exists("Household/Desk tidy/desk_tidy.3mf"));
await app.click('.toolbar .icon-button[aria-pressed="true"]');

// Delete with Undo.
await app.click('[data-library="Household"]');
await contextMenu('.tile[data-model="Wall hook"]');
await app.click('[data-menu="Delete"]');
await app.waitFor(`!document.querySelector('.tile[data-model="Wall hook"]')`);
check("deleted to _Trash", exists("_Trash/Household/Wall hook/hook.obj"));
await app.click(".toast-action");
await app.waitFor(`!!document.querySelector('.tile[data-model="Wall hook"]')`);
check("Undo restores it", exists("Household/Wall hook/hook.obj") && !exists("_Trash/Household/Wall hook"));

// Delete, restore from the trash view: tags come back.
await app.click('[data-library="Miniatures"]');
await openModel("Benchy");
await app.type(".tag-editor input", "keepme,");
await sleep(500);
await app.click('[aria-label="More actions"]');
await app.click('[data-menu="Delete"]');
await app.waitFor(`!document.querySelector('.tile[data-model="Benchy"]')`);
await app.click('[data-nav="trash"]');
await app.waitFor(`!!document.querySelector('[data-trash="Benchy"]')`);
await app.screenshot(join(shots, "14-trash.png"));
await app.evaluate(`document.querySelector('[data-trash="Benchy"] button').click()`);
await app.waitFor(`!document.querySelector('[data-trash="Benchy"]')`);
await app.click('[data-library="Miniatures"]');
await openModel("Benchy");
check("restored with its tags", (await text(".tag-editor .chip")).some((t) => t.startsWith("keepme")) && exists("Miniatures/Benchy/3DBenchy.stl"));

// Empty the trash for good.
await app.click('[data-library="Unsorted"]');
await contextMenu('.tile[data-model="benchy-remix"]');
await app.click('[data-menu="Delete"]');
await app.waitFor(`!document.querySelector('.tile[data-model="benchy-remix"]')`);
await app.click('[data-nav="trash"]');
await app.click(".trash-head .ghost-button");
await answer();
await app.waitFor(`!document.querySelector('[data-trash]')`);
check("empty trash removes it for good", !exists("_Trash/Unsorted/benchy-remix") && !exists("Unsorted/benchy-remix"));

// Deleting a library: refused while it has models; fine when empty.
await contextMenu('[data-library="Printed parts"]');
await app.click('[data-menu="Delete"]');
await answer();
await sleep(500);
check("non-empty library is not deleted", exists("Printed parts") && /move or delete them first/.test(await toastText()));
await app.click('[aria-label="New library"]');
await answer("Scratch");
await app.waitFor(`!!document.querySelector('[data-library="Scratch"]')`);
await contextMenu('[data-library="Scratch"]');
await app.click('[data-menu="Delete"]');
await answer();
await app.waitFor(`!document.querySelector('[data-library="Scratch"]')`);
check("empty library deleted", !exists("Scratch"));

// Open in slicer (the dev slicer records its arguments).
const argsFile = join(devData, "slicer-args.txt");
if (existsSync(argsFile)) writeFileSync(argsFile, "");
await app.click('[data-library="Miniatures"]');
await openModel("Knight");
await app.click(".panel-actions .ghost-button");
const started = Date.now();
while (Date.now() - started < 10000 && !(existsSync(argsFile) && readFileSync(argsFile, "utf8").includes("knight.stl"))) await sleep(200);
const slicerArgs = existsSync(argsFile) ? readFileSync(argsFile, "utf8") : "";
check("open in slicer passes the model's meshes", slicerArgs.includes("knight.stl") && slicerArgs.includes("phone_stand.stl"), slicerArgs.trim().slice(-80));
await app.screenshot(join(shots, "15-after-store-ops.png"));

// ---------------------------------------------------------------- milestone 5: keeping in step
// Changes are made on disk, as in Explorer; the store watcher has to notice them.
const invoke = (cmd, args) => app.evaluate(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`);
const idOf = async (folder) =>
  (await invoke("list_models", { query: { includeHidden: true } })).find((m) => m.folder === folder)?.id ?? null;
const tagsOf = async (id) => (await invoke("get_model", { id, includeHidden: true }))?.tags ?? [];
const waitScanIdle = () => app.waitFor(`!document.querySelector('.scan-line')?.textContent.startsWith('Scanning')`, 60000);
const S = (...p) => join(store, ...p);
await app.click(".panel-close");
await app.click(".sidebar .nav-item");

const goblinId = await idOf("Goblin");
renameSync(S("Miniatures", "Goblin"), S("Miniatures", "Goblin warrior"));
await app.waitFor(`!!document.querySelector('.tile[data-model="Goblin warrior"]')`, 45000);
check("watcher: an Explorer rename is picked up", true);
check("rename keeps the same model and its tags", (await idOf("Goblin warrior")) === goblinId && (await tagsOf(goblinId)).includes("dnd"));

renameSync(S("Miniatures", "Goblin warrior"), S("Terrain", "Goblin warrior"));
await app.waitFor(`document.querySelector('.tile[data-model="Goblin warrior"] .tile-meta')?.textContent.startsWith('Terrain')`, 45000);
check("a move to another library keeps the model", (await idOf("Goblin warrior")) === goblinId);

// Half the files still match: an orphan with a suggestion.
await waitScanIdle();
const cratesId = await idOf("Crates");
await invoke("set_model_tags", { id: cratesId, tags: ["terrain-kit"] });
renameSync(S("Terrain", "Crates"), S("Terrain", "Crates new"));
rmSync(S("Terrain", "Crates new", "crate_small.stl"));
writeFileSync(S("Terrain", "Crates new", "lid.stl"), "solid lid\nendsolid lid\n");
await app.waitFor(`!!document.querySelector('[data-nav="orphans"]')`, 45000);
await waitScanIdle();
await app.click('[data-nav="orphans"]');
await app.waitFor(`!!document.querySelector('[data-orphan="Crates"] .orphan-suggestion')`);
check("orphan suggests the folder with half its files", (await app.evaluate(`document.querySelector('[data-orphan="Crates"] .orphan-suggestion').textContent`)).includes("Crates new"));
await app.screenshot(join(shots, "16-orphans.png"));
await app.click('[data-orphan="Crates"] [data-action="reattach-suggested"]');
await app.waitFor(`!document.querySelector('[data-orphan="Crates"]')`);
check("reattached: same model, tags back", (await idOf("Crates new")) === cratesId && (await tagsOf(cratesId)).includes("terrain-kit"));

// No match at all: reattach through the picker; and a deleted folder: forget it.
await waitScanIdle();
const bitsId = await idOf("Bit organiser");
renameSync(S("Tools", "Bit organiser"), S("Tools", "Bits"));
writeFileSync(S("Tools", "Bits", "bit_organiser.stl"), "solid changed\nendsolid changed\n");
rmSync(S("Tools", "Calipers stand"), { recursive: true });
await app.waitFor(`document.querySelectorAll('[data-nav="orphans"]').length && document.querySelector('[data-nav="orphans"] .count')?.textContent === '2'`, 45000);
await waitScanIdle();
await app.click('[data-nav="orphans"]');
await app.waitFor(`!!document.querySelector('[data-orphan="Bit organiser"]') && !!document.querySelector('[data-orphan="Calipers stand"]')`);
check("no suggestion when no files match", !(await app.evaluate(`!!document.querySelector('[data-orphan="Calipers stand"] .orphan-suggestion')`)));
await app.click('[data-orphan="Bit organiser"] [data-action="reattach-pick"]');
await app.waitFor(`!!document.querySelector('#picker-title')`);
await app.type(".dialog-input", "Bits");
await app.waitFor(`!!document.querySelector('[data-pick="Bits"]')`);
await app.click('[data-pick="Bits"]');
await app.waitFor(`!document.querySelector('[data-orphan="Bit organiser"]')`);
check("reattached through the picker", (await idOf("Bits")) === bitsId);
await app.click('[data-orphan="Calipers stand"] [data-action="forget"]');
await answer();
await app.waitFor(`!document.querySelector('[data-nav="orphans"]')`);
check("forgotten orphan is gone", (await idOf("Calipers stand")) === null);

// Backups: back up now, change a tag, restore.
await waitScanIdle();
const knightId = await idOf("Knight");
const backupsBefore = files(S("_Backup")).filter((f) => f.startsWith("catalog-2")).length;
await app.click(".sidebar-foot .ghost-button");
await app.click('[data-action="backup-now"]');
await app.waitFor(`document.querySelectorAll('[data-backup^="catalog-2"]').length > ${backupsBefore}`, 20000);
check("back up now writes to _Backup", files(S("_Backup")).filter((f) => f.startsWith("catalog-2")).length === backupsBefore + 1);
await app.click(".dialog-actions .ghost-button");
await invoke("set_model_tags", { id: knightId, tags: ["after-backup"] });
await waitScanIdle();
await app.click(".sidebar-foot .ghost-button");
await app.waitFor(`!!document.querySelector('[data-backup^="catalog-2"] button')`);
await app.click('[data-backup^="catalog-2"] button');
await answer();
await app.waitFor(`!document.querySelector('#settings-title')`, 20000);
check("restore brings the catalog back", !(await tagsOf(knightId)).includes("after-backup"));
check("the replaced catalog was saved first", files(S("_Backup")).some((f) => f.startsWith("catalog-before-restore-")));

// The store goes away and comes back.
await waitScanIdle();
let movedAway = false;
try {
  renameSync(store, `${store}-offline`);
  movedAway = true;
} catch (err) {
  console.log(`(couldn't take the store offline: ${err.code}; skipping that check)`);
}
if (movedAway) {
  await app.click(".toolbar .icon-button:not([aria-pressed])");
  await app.waitFor(`!!document.querySelector('.unavailable')`, 30000);
  check("unreachable store shows 'Store unavailable'", (await app.evaluate(`document.querySelector('.unavailable h2').textContent`)) === "Store unavailable");
  await app.screenshot(join(shots, "17-unavailable.png"));
  renameSync(`${store}-offline`, store);
  await app.click(".unavailable .primary");
  await app.waitFor(`!document.querySelector('.unavailable') && document.querySelectorAll('.tile').length > 0`, 30000);
  check("Retry brings the store back", true);
}

// ---------------------------------------------------------------- milestone 6: the tidy-up
// More mess, written on disk as in Explorer: a loose file with its photo, a model in a grouping
// folder whose name is taken, a top-level folder that is really a model, and a download with its
// files in files\ (which fits).
await waitScanIdle();
const misfitsNow = () => invoke("list_misfits", { includeHidden: false }).then((m) => m.map((x) => x.relPath).sort());
const stl = (name) => `solid ${name}\nendsolid ${name}\n`;
writeFileSync(S("Tools", "clamp.stl"), stl("clamp"));
writeFileSync(S("Tools", "clamp.png"), readFileSync(S("Miniatures", "Benchy", "benchy.png")));
mkdirSync(S("Tools", "Storage", "Cable clip"), { recursive: true });
writeFileSync(S("Tools", "Storage", "Cable clip", "clip_v2.stl"), stl("clip_v2"));
mkdirSync(S("Keychain"), { recursive: true });
writeFileSync(S("Keychain", "keychain.stl"), stl("keychain"));
mkdirSync(S("Household", "Lamp shade", "files"), { recursive: true });
mkdirSync(S("Household", "Lamp shade", "images"), { recursive: true });
writeFileSync(S("Household", "Lamp shade", "files", "shade.stl"), stl("shade"));
writeFileSync(S("Household", "Lamp shade", "images", "shade.png"), readFileSync(S("Miniatures", "Benchy", "benchy.png")));
await app.waitFor(`(async () => (await window.__TAURI_INTERNALS__.invoke("list_misfits", { includeHidden: false })).some((m) => m.relPath === "Tools/Storage"))()`, 45000);
await waitScanIdle();
const misfitsBefore = await misfitsNow();
check("a download's files\\ folder fits the layout", !misfitsBefore.some((p) => p.startsWith("Household/Lamp shade")), misfitsBefore.join(", "));

await app.click(".sidebar .nav-item:has(.count.warn)");
await app.click('[data-action="tidy"]');
await app.waitFor(`document.querySelectorAll('.tidy-move').length > 0`, 30000);
const proposed = await app.evaluate(`[...document.querySelectorAll('.tidy-move')].map(li => li.dataset.move + ' -> ' + li.querySelector('.tidy-to b').textContent)`);
const expected = [
  "Miniatures\\DnD\\Heroes\\Ranger -> Miniatures\\Ranger",
  "Miniatures\\DnD\\Monsters\\Orc -> Miniatures\\Orc",
  "Tools\\clamp.stl -> Tools\\clamp",
  "Tools\\loose-wrench.stl -> Tools\\loose-wrench",
  "Tools\\Storage\\Cable clip -> Tools\\Cable clip (3)",
  "stray-root-file.stl -> Unsorted\\stray-root-file",
  "Keychain -> Unsorted\\Keychain",
];
check("tidy-up proposes the spec's moves", JSON.stringify(proposed) === JSON.stringify(expected), proposed.join(" | "));
// Labels hold backslashes, which a CSS attribute selector would read as escapes: match on dataset.
const moveText = (label) =>
  app.evaluate(`[...document.querySelectorAll('.tidy-move')].find((li) => li.dataset.move === ${JSON.stringify(label)})?.textContent ?? ''`);
check("in-between folders become tags", (await moveText("Miniatures\\DnD\\Monsters\\Orc")).includes("+dnd") && (await moveText("Miniatures\\DnD\\Monsters\\Orc")).includes("+monsters"));
check("a loose file takes its same-named photo", (await moveText("Tools\\clamp.stl")).includes("with clamp.png"));
check("a taken name is shown", (await moveText("Tools\\Storage\\Cable clip")).includes("name taken"));
check("a top-level model is flagged", (await moveText("Keychain")).includes("Looks like a model"));

await app.click('.tidy-move[data-move="Keychain"] input');
check("unticking counts", (await app.evaluate(`document.querySelector('.tidy-bar .subtle').textContent`)) === "6 of 7 moves ticked");
await app.screenshot(join(shots, "18-tidy-review.png"));
await app.click('[data-action="run-tidy"]');
await app.waitFor(`!!document.querySelector('[data-tidy="summary"]')`, 60000);
const summary = await app.evaluate(`document.querySelector('[data-tidy="summary"]').textContent`);
check("summary: all six moved, empty folders removed", summary.includes("Moved 6 models") && summary.includes("Removed 4 folders left empty"), summary.slice(0, 120));
await app.screenshot(join(shots, "19-tidy-done.png"));

const onDisk = [
  "Miniatures/Orc/orc.stl",
  "Miniatures/Ranger/ranger.stl",
  "Tools/clamp/clamp.stl",
  "Tools/clamp/clamp.png",
  "Tools/loose-wrench/loose-wrench.stl",
  "Tools/Cable clip (3)/clip_v2.stl",
  "Unsorted/stray-root-file/stray-root-file.stl",
  "Keychain/keychain.stl",
];
const absent = onDisk.filter((rel) => !exists(rel));
check("moves done on disk, the unticked one left", absent.length === 0, absent.join(", "));
check("emptied grouping folders removed", !exists("Miniatures/DnD") && !exists("Tools/Storage"));
const logName = files(S("_Backup")).find((f) => f.startsWith("tidy-up-") && f.endsWith(".csv"));
const logText = logName ? readFileSync(S("_Backup", logName), "utf8") : "";
check("every move logged to _Backup", logText.includes("Miniatures\\DnD\\Monsters\\Orc,Miniatures\\Orc,moved") && logText.includes("Tools\\clamp.png,Tools\\clamp\\clamp.png,moved"), logName ?? "no log");

await app.click('[data-action="tidy-done"]');
await waitScanIdle();
await app.waitFor(`(async () => (await window.__TAURI_INTERNALS__.invoke("list_misfits", { includeHidden: false })).length === 2)()`, 30000).catch(() => {});
const misfitsAfter = await misfitsNow();
check("left as misfits: only the unticked file and the photos folder", JSON.stringify(misfitsAfter) === JSON.stringify(["Keychain/keychain.stl", "Tools/Reference photos"]), misfitsAfter.join(", "));
const orcId = await idOf("Orc");
check("the moved model has its folder tags", orcId !== null && JSON.stringify(await tagsOf(orcId)) === JSON.stringify(["dnd", "monsters"]));
check("no orphans from the tidy-up", !(await app.evaluate(`!!document.querySelector('[data-nav="orphans"]')`)));

// ---------------------------------------------------------------- inbox parts and the open library
// A download holding several unrelated models: its parts are picked out and filed one by one, the
// open library's grid takes drops between its tiles, and the tray stays at the bottom however few
// tiles there are.
const pack = join(inboxDir, "model-pack");
const packFiles = {
  "Bracket/bracket.stl": stl("bracket"),
  "Bracket/bracket.png": readFileSync(S("Miniatures", "Benchy", "benchy.png")),
  "Hook/files/hook.stl": stl("hook"),
  "spacer.stl": stl("spacer"),
  "Thumbs.db": "clutter",
};
for (const [rel, content] of Object.entries(packFiles)) {
  mkdirSync(dirname(join(pack, rel)), { recursive: true });
  writeFileSync(join(pack, rel), content);
}
const settledAt = new Date(Date.now() - 60_000);
for (const rel of [...Object.keys(packFiles), "Bracket", "Hook/files", "Hook", "."]) utimesSync(join(pack, rel), settledAt, settledAt);
await app.click(".sidebar .nav-item");
await waitInbox(`n.includes('model-pack')`);
await app.click('[data-inbox-item="model-pack"] .icon-only[aria-expanded]');
const topParts = await app.evaluate(`[...document.querySelectorAll('[data-inbox-item="model-pack"] .inbox-part')].map((li) => li.dataset.inboxPart).join()`);
check("an opened folder lists its parts, folders first", topParts === "Bracket,Hook,spacer.stl", topParts);

// One part onto a library in the sidebar.
hover = await app.drag('[data-inbox-part="Bracket"] .part-name', '[data-library="Tools"]');
check("a part drags onto a library", hover?.startsWith("library:"), hover);
await app.waitFor(`!document.querySelector('[data-inbox-part="Bracket"]')`, 15000);
check("the part is filed as a model of its own", files(S("Tools", "Bracket")).join() === "bracket.png,bracket.stl", files(S("Tools", "Bracket")).join());
check("the rest of the download stays in the inbox", !existsSync(join(pack, "Bracket")) && (await inboxNames()).includes("model-pack"));

// Picking several parts; parts can't be ignored, only filed or recycled.
const clickWith = (sel, mods) =>
  app.evaluate(`document.querySelector(${JSON.stringify(sel)}).dispatchEvent(new MouseEvent('click', { bubbles: true, ...${JSON.stringify(mods)} }))`);
await app.click('[data-inbox-part="Hook"] .part-name');
await clickWith('[data-inbox-part="spacer.stl"] .part-name', { shiftKey: true });
await sleep(200);
check("Shift+click picks a range of parts", (await text(".tray-head .subtle")).includes("2 selected"));
check("Ignore is off for parts", await app.evaluate(`[...document.querySelectorAll('.tray-head button')].find((b) => b.textContent.includes('Ignore'))?.disabled === true`));
await app.screenshot(join(shots, "20-inbox-parts.png"));
await clickWith('[data-inbox-part="spacer.stl"] .part-name', { ctrlKey: true });
await sleep(200);
check("Ctrl+click drops one again", (await text(".tray-head .subtle")).includes("1 selected"));

// An empty library takes the drop on its empty grid.
const binId = await invoke("create_library", { name: "Parts bin" });
await app.waitFor(`!!document.querySelector('[data-library="Parts bin"]')`, 30000);
await app.click('[data-library="Parts bin"]');
await app.waitFor(`!!document.querySelector('.empty[data-drop]')`);
hover = await app.drag('[data-inbox-part="Hook"] .part-name', ".empty", `document.querySelector('.drop-area')?.dataset.drop ?? null`);
check("the open library's empty grid lights up as a drop target", hover === `library:${binId}`, hover);
await app.waitFor(`!!document.querySelector('.tile[data-model="Hook"]')`, 15000);
check("dropped on the grid: filed into that library", files(S("Parts bin", "Hook")).join() === "files,files/hook.stl", files(S("Parts bin", "Hook")).join());

// One tile: the tray stays at the bottom, and the free space under the tile takes the drop.
const trayGap = await app.evaluate(`document.querySelector('.main').getBoundingClientRect().bottom - document.querySelector('.tray').getBoundingClientRect().bottom`);
check("the tray stays at the bottom with one model", Math.abs(trayGap) < 2, `${trayGap}px from the bottom`);
const free = await app.evaluate(`(() => {
  const g = document.querySelector('.grid').getBoundingClientRect();
  const t = document.querySelector('.grid .tile').getBoundingClientRect();
  return { x: t.left + t.width / 2, y: (t.bottom + g.bottom) / 2 };
})()`);
hover = await app.drag('[data-inbox-part="spacer.stl"] .part-name', free, `document.querySelector('.drop-area')?.dataset.drop ?? null`);
check("the space between tiles takes the drop", hover === `library:${binId}`, hover);
await app.waitFor(`!!document.querySelector('.tile[data-model="spacer"]')`, 15000);
check("a loose part becomes its own model", files(S("Parts bin", "spacer")).join() === "spacer.stl");
await waitInbox(`!n.includes('model-pack')`);
check("filing the last part removes the emptied download folder", !existsSync(pack));
await app.screenshot(join(shots, "21-library-drop.png"));

// ---------------------------------------------------------------- merging, the tray, a closer look, source details
// A model tile dropped on another merges it in: the one dropped on keeps its name.
const hookId = await idOf("Hook");
const spacerId = await idOf("spacer");
await invoke("set_model_tags", { id: spacerId, tags: ["round"] });
await invoke("update_model_meta", { id: spacerId, patch: { designer: "Ann" } });
hover = await app.drag('.tile[data-model="spacer"]', '.tile[data-model="Hook"]');
check("a model tile drags onto another", hover === `model:${hookId}`, hover);
await app.waitFor(`!!document.querySelector('.dialog [data-dialog="confirm"]')`);
const mergeTitle = (await text(".dialog h2")).join();
check("merging asks first", mergeTitle.includes("Merge “spacer” into “Hook”"), mergeTitle);
await app.click('.dialog [data-dialog="confirm"]');
await app.waitFor(`!document.querySelector('.tile[data-model="spacer"]')`, 15000);
check("the files move in, with their folders", files(S("Parts bin", "Hook")).join() === "files,files/hook.stl,spacer.stl", files(S("Parts bin", "Hook")).join());
check("the merged model's folder is gone", !existsSync(S("Parts bin", "spacer")));
const merged = await invoke("get_model", { id: hookId, includeHidden: true });
check("tags and designer come along", merged.tags.includes("round") && merged.designer === "Ann", `${merged.tags} / ${merged.designer}`);
await app.waitFor(`document.querySelector('.panel h2')?.textContent === 'Hook'`);
check("the kept model opens in the panel", true);
await app.screenshot(join(shots, "22-merged.png"));

// The tray's height: drag its top edge, kept within bounds, double-click for the usual size.
const trayHeight = () => app.evaluate(`document.querySelector('.tray').getBoundingClientRect().height`);
const edge = await app.evaluate(`(() => { const r = document.querySelector('.tray').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top }; })()`);
const trayBefore = await trayHeight();
await app.drag(".tray-resize", { x: edge.x, y: edge.y - 150 }, "null");
const taller = await trayHeight();
check("dragging the tray's top edge resizes it", Math.abs(taller - trayBefore - 150) < 4, `${trayBefore} → ${taller}`);
check("the height is remembered", Number(await app.evaluate(`localStorage.getItem('inboxTrayHeight')`)) === Math.round(taller));
await app.drag(".tray-resize", { x: edge.x, y: 5 }, "null");
const gridLeft = await app.evaluate(`document.querySelector('.main').clientHeight - document.querySelector('.tray').getBoundingClientRect().height`);
check("the grid keeps room above a tall tray", gridLeft >= 159, `${gridLeft}px left`);
await app.evaluate(`document.querySelector('.tray-resize').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))`);
await sleep(200);
check("double-click gives the usual height back", Math.round(await trayHeight()) === 290, `${await trayHeight()}`);

// A closer look at an inbox item: a plain click shows it in the side panel, in 3D.
const kit = join(inboxDir, "lamp-kit");
mkdirSync(join(kit, "parts"), { recursive: true });
writeFileSync(join(kit, "parts", "knight.stl"), readFileSync(S("Miniatures", "Knight", "knight.stl")));
writeFileSync(join(kit, "parts", "stand.stl"), readFileSync(S("Miniatures", "Knight", "phone_stand.stl")));
for (const rel of ["parts/knight.stl", "parts/stand.stl", "parts", "."]) utimesSync(join(kit, rel), settledAt, settledAt);
await waitInbox(`n.includes('lamp-kit')`);
await app.click('[data-inbox-item="lamp-kit"] .inbox-name');
await app.waitFor(`document.querySelector('.panel')?.getAttribute('aria-label') === 'Inbox item'`);
await app.waitFor(`document.querySelectorAll('.panel .dims li').length === 2`, 20000);
check("an inbox item opens in the side panel with its meshes in 3D", (await text(".panel h2")).join() === "lamp-kit");
check("the previewed row is marked", (await count('[data-inbox-item="lamp-kit"].previewed')) === 1);
await app.screenshot(join(shots, "23-inbox-preview.png"));
await app.click('[data-inbox-item="lamp-kit"] .icon-only[aria-expanded]');
await app.click('[data-inbox-part="parts"] .part-name');
await app.waitFor(`document.querySelector('.panel h2')?.textContent === 'parts'`);
check("a part opens on its own", (await text(".panel .panel-kicker")).join().includes("in lamp-kit"));
await app.click('.tile[data-model="Hook"]');
await app.waitFor(`document.querySelector('.panel')?.getAttribute('aria-label') === 'Model details'`);
check("selecting a model replaces the inbox item in the panel", true);

// Details from the source page, reviewed before saving. The page is served from here, so the real
// fetch and parsing run without the internet (source.rs's live test covers the real sites).
const page = `<html><head><title>Wall hook XL | Example</title>
<script type="application/ld+json">${JSON.stringify({
  "@type": "Product",
  name: "Wall hook XL",
  description: "<p>Strong hook.</p><p>Print at 0.2&nbsp;mm.</p>",
  author: { name: "Bob" },
  keywords: "hook, wall, round",
})}</script></head><body></body></html>`;
const server = createServer((req, res) => res.writeHead(200, { "content-type": "text/html" }).end(page));
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const pageUrl = `http://127.0.0.1:${server.address().port}/model/123-wall-hook`;
await app.type("#source-url", pageUrl);
check("Fetch details needs a web address", !(await app.evaluate(`document.querySelector('[data-action="fetch-source"]').disabled`)));
await app.click('[data-action="fetch-source"]');
await app.waitFor(`!!document.querySelector('.source-review')`);
check("the review shows what the page says", (await text(".source-review h2")).join() === "Details from 127.0.0.1");
check("a designer already typed isn't replaced unless ticked", !(await app.evaluate(`document.querySelector('[data-source="designer"]').checked`)));
check("tags already there are shown as such", (await count('.source-tags button[data-tag]')) === 2);
await app.click('.source-tags [data-tag="wall"]');
await app.screenshot(join(shots, "24-source-review.png"));
await app.click('[data-source="save"]');
await app.waitFor(`document.querySelector('.panel h2')?.textContent === 'Wall hook XL'`, 15000);
const fetched = await invoke("get_model", { id: hookId, includeHidden: true });
check("the picked details are saved", fetched.folder === "Wall hook XL" && fetched.designer === "Ann" && fetched.tags.join() === "hook,round" && fetched.notes.includes("Print at 0.2 mm."), JSON.stringify({ f: fetched.folder, d: fetched.designer, t: fetched.tags }));
check("the model folder is renamed on disk", existsSync(S("Parts bin", "Wall hook XL", "spacer.stl")));
server.close();

// ---------------------------------------------------------------- dragging out, and splitting a model
// A file dragged out of the window is handed to Windows. With no real button held the drag is
// cancelled at once, and the app carries on (the old drag-out took the whole app down on a share).
await app.drag('.panel [data-file="spacer.stl"] .file-name', { x: 0, y: 300 }, "null");
await sleep(1000);
check("dragging a file out of the window leaves the app running", (await text(".panel h2")).join() === "Wall hook XL");
check("and reports no error", !(await text(".toast.error")).some((t) => /drag/i.test(t)), (await text(".toast.error")).join(" | "));

// Ticked files dragged onto a library become a new model there. Toasts float over the panel's
// file list, so the drags wait for them to go.
const noToasts = () => app.waitFor(`!document.querySelector('.toast')`, 20000);
await app.click('.panel [data-file="spacer.stl"] .file-tick');
await noToasts();
check("ticking a file says what dragging it does", (await text(".pick-bar")).join().includes("1 file picked"));
const toolsId = await app.evaluate(`document.querySelector('[data-library="Tools"]').dataset.drop`);
hover = await app.drag('.panel [data-file="spacer.stl"] .file-name', '[data-library="Tools"]');
check("picked files drag onto a library", hover === toolsId, hover);
await app.waitFor(`!!document.querySelector('.dialog [data-dialog="confirm"]')`);
const splitTitle = (await text(".dialog h2")).join();
check("splitting asks first", splitTitle.includes("Make a new model from “spacer.stl”"), splitTitle);
await app.screenshot(join(shots, "25-split-confirm.png"));
await app.click('.dialog [data-dialog="confirm"]');
await app.waitFor(`document.querySelector('.panel h2')?.textContent === 'Wall hook XL' && !document.querySelector('.panel [data-file="spacer.stl"]')`, 15000);
check("the file becomes a model of its own", files(S("Tools", "spacer")).join() === "spacer.stl", files(S("Tools", "spacer")).join());
check("and leaves the model it was in", files(S("Parts bin", "Wall hook XL")).join() === "files,files/hook.stl", files(S("Parts bin", "Wall hook XL")).join());

// A file dragged onto another model's tile moves into it.
await app.click(".sidebar .nav-item");
await openModel("Knight");
await noToasts();
const spacerTile = await idOf("spacer");
hover = await app.drag('.panel [data-file="phone_stand.stl"] .file-name', '.tile[data-model="spacer"]');
check("a file drags onto another model", hover === `model:${spacerTile}`, hover);
await app.waitFor(`!!document.querySelector('.dialog [data-dialog="confirm"]')`);
check("moving files asks first", (await text(".dialog h2")).join().includes("Move “phone_stand.stl” into “spacer”"), (await text(".dialog h2")).join());
await app.click('.dialog [data-dialog="confirm"]');
await app.waitFor(`document.querySelector('.panel h2')?.textContent === 'Knight' && !document.querySelector('.panel [data-file="phone_stand.stl"]')`, 15000);
check("the file moves into that model", files(S("Tools", "spacer")).join() === "phone_stand.stl,spacer.stl", files(S("Tools", "spacer")).join());
check("the rest stays", files(S("Miniatures", "Knight")).join() === "knight.stl,phone_stand.png", files(S("Miniatures", "Knight")).join());
await app.screenshot(join(shots, "26-split-done.png"));

// Every file of a model dragged onto another is the model merging, as its tile would.
await openModel("Wall hook XL");
await noToasts();
await app.drag('.panel [data-file="files/hook.stl"] .file-name', '.tile[data-model="Knight"]');
await app.waitFor(`!!document.querySelector('.dialog [data-dialog="cancel"]')`);
check("all of a model's files is a merge", (await text(".dialog h2")).join().includes("Merge “Wall hook XL” into “Knight”"), (await text(".dialog h2")).join());
await app.click('.dialog [data-dialog="cancel"]');
await sleep(300);
check("cancelled: nothing moved", files(S("Parts bin", "Wall hook XL")).join() === "files,files/hook.stl");

app.close();
console.log(failures.length ? `\n${failures.length} FAILED` : "\nALL PASSED");
console.log(`Screenshots: ${shots}`);
process.exit(failures.length ? 1 : 0);
