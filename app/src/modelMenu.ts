// The actions on one model, shared by a tile's right-click menu and the panel's "More" button
// (docs/spec.md, "Browsing the store": model actions).

import { api, libraryLabel } from "./api";
import { errorText, useApp, type MenuItem } from "./store";

export function modelMenu(model: { id: number; folder: string; libraryId: number; hidden: boolean }): MenuItem[] {
  const s = useApp.getState();
  const targets = s.libraries.filter((l) => l.id !== model.libraryId && (!l.hidden || s.showHidden));
  return [
    { label: "Open in slicer", onSelect: () => void s.openInSlicer(model.id, []) },
    {
      label: "Open folder",
      onSelect: () =>
        void api
          .getModel(model.id, true)
          .then((d) => d && api.openInExplorer(d.path))
          .catch((e) => s.toast(errorText(e), "error")),
    },
    { label: "Rename…", onSelect: () => void s.renameModel(model.id, model.folder) },
    {
      label: model.hidden ? "Move out of Hidden" : "Move to",
      submenu: targets.map((l) => ({ label: libraryLabel(l.name), onSelect: () => void s.moveModel(model.id, l.id) })),
      disabled: targets.length === 0,
    },
    ...(model.hidden ? [] : [{ label: "Hide", onSelect: () => void s.hideModel(model.id) }]),
    { label: "Delete", danger: true, onSelect: () => void s.trashModel(model.id, model.folder) },
  ];
}
