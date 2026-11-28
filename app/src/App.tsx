// The app shell: first-run setup until a store folder is set, then
// sidebar | toolbar + grid + inbox tray | panel (a model, or an inbox item being looked at).

import { useEffect } from "react";
import { useApp } from "./store";
import { listenForExplorerDrops } from "./drag";
import { Sidebar } from "./components/Sidebar";
import { Toolbar } from "./components/Toolbar";
import { ModelGrid } from "./components/ModelGrid";
import { ModelPanel } from "./components/ModelPanel";
import { InboxPanel } from "./components/InboxPanel";
import { MisfitsView } from "./components/MisfitsView";
import { SettingsDialog } from "./components/SettingsDialog";
import { InboxTray } from "./components/InboxTray";
import { ClashDialog } from "./components/ClashDialog";
import { SourceReview } from "./components/SourceReview";
import { TrashView } from "./components/TrashView";
import { Dialog } from "./components/Dialog";
import { ContextMenu } from "./components/ContextMenu";
import { OrphansView } from "./components/OrphansView";
import { ModelPicker } from "./components/ModelPicker";
import { StoreUnavailable } from "./components/StoreUnavailable";
import { TidyView } from "./components/TidyView";
import { Toasts } from "./components/Toasts";

export default function App() {
  const booted = useApp((s) => s.booted);
  const settings = useApp((s) => s.settings);
  const view = useApp((s) => s.view);
  const settingsOpen = useApp((s) => s.settingsOpen);
  const selectedId = useApp((s) => s.selectedId);
  const inboxOpen = useApp((s) => s.inboxOpen);
  const inboxPreview = useApp((s) => s.inboxPreview);
  const unreachable = useApp((s) => !!s.status?.storeRoot && !s.status.storeReachable);

  useEffect(() => {
    void useApp.getState().boot();
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void listenForExplorerDrops().then((fn) => (cancelled ? fn() : (unlisten = fn)));
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  if (!booted || !settings) return <div className="splash" />;

  if (!settings.storeRoot) {
    return (
      <>
        <SettingsDialog firstRun />
        <Dialog />
        <Toasts />
      </>
    );
  }

  const content = unreachable ? (
    <StoreUnavailable />
  ) : view.kind === "misfits" ? (
    <MisfitsView />
  ) : view.kind === "trash" ? (
    <TrashView />
  ) : view.kind === "orphans" ? (
    <OrphansView />
  ) : view.kind === "tidy" ? (
    <TidyView />
  ) : (
    <ModelGrid />
  );

  return (
    <div className="shell">
      <Sidebar />
      <main className="main">
        <Toolbar />
        {content}
        {inboxOpen && <InboxTray />}
      </main>
      {selectedId !== null && !unreachable && <ModelPanel />}
      {selectedId === null && inboxPreview && <InboxPanel />}
      {settingsOpen && <SettingsDialog />}
      <ClashDialog />
      <SourceReview />
      <Dialog />
      <ContextMenu />
      <ModelPicker />
      <Toasts />
      <div id="drag-ghost" className="drag-ghost" />
    </div>
  );
}
