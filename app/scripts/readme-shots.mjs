// Takes the README's screenshots (docs/screenshots) from the running app on the demo store:
//
//   npm --prefix app run demo-store -- --drive Z:
//   subst Z: app\dev-data\demo
//   npm --prefix app run app
//   node app/scripts/readme-shots.mjs
//   subst Z: /d
//
// It tags a few models, waits for every thumbnail on screen, and saves main.png (all models and the
// inbox), viewer.png (a model's parts in the 3D viewer) and tidy-up.png (the tidy-up's review). It
// changes nothing on disk except the catalog's tags.

import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { connect, sleep } from "./cdp.mjs";

const appDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const out = resolve(appDir, "..", "docs", "screenshots");
mkdirSync(out, { recursive: true });

const app = await connect();
const invoke = (cmd, args) => app.evaluate(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`);
const scanIdle = `!document.querySelector('.scan-line')?.textContent.startsWith('Scanning')`;
// Every tile that is at least partly visible has its picture.
const tilesReady = `[...document.querySelectorAll('.tile')]
  .filter((t) => t.getBoundingClientRect().top < document.querySelector('.grid').getBoundingClientRect().bottom)
  .every((t) => { const img = t.querySelector('img'); return img && img.complete && img.naturalWidth > 0; })`;

await app.waitFor(`document.querySelectorAll('.tile').length > 0`, 60000);
await app.waitFor(scanIdle, 60000);

const tags = {
  "Chess set": ["chess", "gift"],
  "Plant pot": ["garden", "planter"],
  "Bud vase": ["planter"],
  "Spur gear": ["functional"],
  "Hex nut M12": ["functional", "hardware"],
  "Cable clip": ["desk", "functional"],
  "Spool holder": ["functional"],
  Rocket: ["kids"],
  "Yo-yo": ["kids"],
};
for (const m of await invoke("list_models", { query: { includeHidden: false } })) {
  if (tags[m.folder]) await invoke("set_model_tags", { id: m.id, tags: tags[m.folder] });
}

// All models, with the inbox open below.
if (await app.evaluate(`!!document.querySelector('.panel-close')`)) await app.click(".panel-close");
await app.click(".sidebar .nav-item");
await app.waitFor(`document.querySelectorAll('.inbox-row .inbox-thumb').length === 3`, 60000);
await app.waitFor(tilesReady, 90000);
await sleep(800);
await app.screenshot(join(out, "main.png"));

// The chess set's three parts in the viewer.
await app.click('.tile[data-model="Chess set"] .tile-name');
await app.waitFor(`document.querySelectorAll('.dims li').length === 3`, 30000);
await sleep(1500);
await app.screenshot(join(out, "viewer.png"));
await app.click(".panel-close");

// The tidy-up's review (not run).
await app.click(".sidebar .nav-item:has(.count.warn)");
await app.click('[data-action="tidy"]');
await app.waitFor(`document.querySelectorAll('.tidy-move').length > 0`, 30000);
await sleep(500);
await app.screenshot(join(out, "tidy-up.png"));
await app.click(".sidebar .nav-item");

app.close();
console.log(`Screenshots: ${out}`);
