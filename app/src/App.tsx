// The app shell: first-run setup until a store folder is set, then sidebar | toolbar + grid | panel.

import { useEffect } from "react";
import { useApp } from "./store";
import { Sidebar } from "./components/Sidebar";
import { Toolbar } from "./components/Toolbar";
import { ModelGrid } from "./components/ModelGrid";
import { ModelPanel } from "./components/ModelPanel";
import { MisfitsView } from "./components/MisfitsView";
import { SettingsDialog } from "./components/SettingsDialog";
import { Toasts } from "./components/Toasts";

export default function App() {
  const booted = useApp((s) => s.booted);
  const settings = useApp((s) => s.settings);
  const view = useApp((s) => s.view);
  const settingsOpen = useApp((s) => s.settingsOpen);
  const selectedId = useApp((s) => s.selectedId);

  useEffect(() => {
    void useApp.getState().boot();
  }, []);

  if (!booted || !settings) return <div className="splash" />;

  if (!settings.storeRoot) {
    return (
      <>
        <SettingsDialog firstRun />
        <Toasts />
      </>
    );
  }

  return (
    <div className="shell">
      <Sidebar />
      <main className="main">
        <Toolbar />
        {view.kind === "misfits" ? <MisfitsView /> : <ModelGrid />}
      </main>
      {selectedId !== null && <ModelPanel />}
      {settingsOpen && <SettingsDialog />}
      <Toasts />
    </div>
  );
}
