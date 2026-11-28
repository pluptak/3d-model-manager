// Drives first-run setup in the running dev app. Start it from a store without settings:
//
//   npm --prefix app run dev-store -- --fresh --no-settings
//   npm --prefix app run app
//   node app/scripts/ui-first-run.mjs <screenshot-folder>
//
// Checks the setup screen shows, Downloads is suggested as an inbox, and that entering the dev store
// and pressing Start saves settings, scans and shows the models, then offers the tidy-up (the dev
// store doesn't fit Library\Model). The suggested Downloads inbox is removed before saving, so a dev
// run never watches the real Downloads folder.

import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { connect, sleep } from "./cdp.mjs";

const appDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const flags = new Set(process.argv.slice(2).filter((a) => a.startsWith("--")));
const positional = process.argv.slice(2).filter((a) => !a.startsWith("--"));
// --expect-restore: the store already has catalog backups (e.g. after a full ui-check and a clean
// close); setup should offer the latest, and accepting it should bring the tags back.
const expectRestore = flags.has("--expect-restore");
const shots = resolve(positional[0] ?? join(appDir, "dev-data", "screens"));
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
if (expectRestore) {
  await app.waitFor(`document.querySelector('#dialog-title')?.textContent === 'This store has catalog backups'`, 20000);
  check("setup offers the store's latest catalog backup", true);
  await app.screenshot(join(shots, "0c-restore-offer.png"));
  await app.click('[data-dialog="confirm"]');
  await app.waitFor(`document.querySelectorAll('.tile').length > 0`, 60000);
  await app.waitFor(`[...document.querySelectorAll('.tag-cloud .chip')].some(c => c.textContent.startsWith('terrain-kit'))`, 30000);
  check("restored: tags from the backup are back", true);
} else {
  await app.waitFor(`document.querySelectorAll('.tile').length === 19`, 60000);
  check("setup saved, store scanned, models shown", true);
}
check("setup screen gone", !(await app.evaluate(`!!document.querySelector('.first-run')`)));

// The first scan finds things that don't fit Library\Model, so setup offers the tidy-up. (After a
// full ui-check the store may still hold the unticked move, so it's optional with --expect-restore.)
const offered = await app
  .waitFor(`document.querySelector('#dialog-title')?.textContent === 'Tidy up the store?'`, 30000)
  .then(() => true, () => false);
if (!expectRestore) {
  const body = offered ? await app.evaluate(`document.querySelector('.dialog .intro').textContent`) : "";
  check("first run offers the tidy-up", offered && body.startsWith("4 folders and files"), body.slice(0, 60));
  await app.screenshot(join(shots, "0d-tidy-offer.png"));
}
if (offered) {
  await app.click('[data-dialog="cancel"]');
  await sleep(300);
}
await app.screenshot(join(shots, "0b-after-setup.png"));

app.close();
console.log(failures.length ? `\n${failures.length} FAILED` : "\nALL PASSED");
process.exit(failures.length ? 1 : 0);
