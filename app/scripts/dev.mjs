// Runs the app in development against app/dev-data, never the real catalog or store:
//
//   npm --prefix app run app
//
// It sets MM_DATA_DIR (the app's catalog, settings and cache folder) to app/dev-data/appdata and
// MM_RECYCLE_DIR to app/dev-data/recycle, opens WebView2's DevTools port 9223 for scripts/ui-check.mjs, puts ~/.cargo/bin on PATH, and
// starts `tauri dev`. Build the dev store first: npm --prefix app run dev-store

import { spawn } from "node:child_process";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const appDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const env = {
  ...process.env,
  MM_DATA_DIR: join(appDir, "dev-data", "appdata"),
  // Recycled files go here instead of the real Recycle Bin.
  MM_RECYCLE_DIR: join(appDir, "dev-data", "recycle"),
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9223",
  PATH: `${join(homedir(), ".cargo", "bin")}${process.platform === "win32" ? ";" : ":"}${process.env.PATH}`,
};

const child = spawn("npx", ["tauri", "dev"], { cwd: appDir, env, stdio: "inherit", shell: true });
child.on("exit", (code) => process.exit(code ?? 0));
