// Drives the running dev app (npm --prefix app run app) over DevTools and checks milestone 1 end to
// end against the generated dev store: libraries, misfits, search, the hidden library, tags and
// notes. Screenshots go to the folder given as the first argument (default app/dev-data/screens).
//
//   npm --prefix app run ui-check -- <screenshot-folder>
//
// Expects a fresh dev store (npm --prefix app run dev-store -- --fresh) so counts are known.

import { mkdirSync } from "node:fs";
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
check("all models count", (await count(".tile")) === 16, `${await count(".tile")} tiles`);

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

await app.type("#notes", "0.12 mm layers, no supports");
await app.evaluate(`document.querySelector('#notes').blur()`);
await sleep(400);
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

app.close();
console.log(failures.length ? `\n${failures.length} FAILED` : "\nALL PASSED");
console.log(`Screenshots: ${shots}`);
process.exit(failures.length ? 1 : 0);
