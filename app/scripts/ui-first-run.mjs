// Drives first-run setup in the running dev app. Start it from a store without settings:
//
//   npm --prefix app run dev-store -- --fresh --no-settings
//   npm --prefix app run app
//   node app/scripts/ui-first-run.mjs <screenshot-folder>
//
// Checks the setup screen shows, Downloads is suggested as an inbox, and that entering the dev store
// and pressing Start saves settings, scans and shows the models. The suggested Downloads inbox is
// removed before saving, so a dev run never watches the real Downloads folder.

import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { connect, sleep } from "./cdp.mjs";

const appDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const shots = resolve(process.argv[2] ?? join(appDir, "dev-data", "screens"));
mkdirSync(shots, { recursive: true });
const store = join(appDir, "dev-data", "store");

const app = await connect();
const failures = [];
const check = (name, ok, detail = "") => {
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}${detail ? `  (${detail})` : ""}`);
  if (!ok) failures.push(name);
};

await app.waitFor(`document.querySelector('#settings-title')?.textContent === 'Set up 3D Model Manager'`, 60000);
await sleep(800);
const inboxes = await app.evaluate(`[...document.querySelectorAll('.path-list li span')].map(e => e.textContent)`);
check("Downloads suggested as an inbox", inboxes.length === 1 && /downloads$/i.test(inboxes[0]), inboxes.join(", "));
check("Start disabled without a store folder", await app.evaluate(`document.querySelector('.dialog .primary').disabled`));
await app.screenshot(join(shots, "0-first-run.png"));

// Drop the real Downloads folder before saving.
await app.evaluate(`document.querySelectorAll('.path-list li button').forEach(b => b.click())`);
await sleep(200);
await app.type("#store-root", store);
await app.click(".dialog .primary");
await app.waitFor(`document.querySelectorAll('.tile').length === 16`, 60000);
check("setup saved, store scanned, models shown", true);
check("setup screen gone", !(await app.evaluate(`!!document.querySelector('.first-run')`)));
await app.screenshot(join(shots, "0b-after-setup.png"));

app.close();
console.log(failures.length ? `\n${failures.length} FAILED` : "\nALL PASSED");
process.exit(failures.length ? 1 : 0);
