import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri loads the dev server at a fixed port (tauri.conf.json, build.devUrl).
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  // Ignore src-tauri: its target folder churns during cargo builds and locks files Vite tries to watch.
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
});
