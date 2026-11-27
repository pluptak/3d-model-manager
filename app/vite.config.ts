import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri loads the dev server at a fixed port (tauri.conf.json, build.devUrl). src-tauri and the dev
// data are ignored: cargo's target folder and the dev store churn and lock files Vite would watch.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1430,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**", "**/dev-data/**"] },
  },
});
