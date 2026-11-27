// Drives the running dev app (npm --prefix app run app) over DevTools and checks it end to end
// against the generated dev store. Milestone 1: libraries, misfits, search, the hidden library,
// tags and notes. Milestone 2: the inbox, filing by real pointer drags (file, zip, clash, merge
// onto a tile), Ignore and Recycle, checked on disk. Explorer drops can't be scripted.
// Screenshots go to the folder given as the first argument (default app/dev-data/screens).
//
//   npm --prefix app run ui-check -- <screenshot-folder>
//
// Expects a fresh dev store (npm --prefix app run dev-store -- --fresh) so counts are known.

import { existsSync, mkdirSync, readdirSync, utimesSync, writeFileSync } from "node:fs";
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
await sleep(300);
check("zip contents listed from inside", (await text('[data-inbox-item="goblin-v2.zip"] .inbox-files li span:first-child')).join() === "goblin-v2/goblin_v2.stl");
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

app.close();
console.log(failures.length ? `\n${failures.length} FAILED` : "\nALL PASSED");
console.log(`Screenshots: ${shots}`);
process.exit(failures.length ? 1 : 0);
