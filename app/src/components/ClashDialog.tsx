// The name-clash prompt (docs/spec.md, "Name clashes"): add into the existing model, save as a new
// "Name (2)", or skip this one — optionally for every remaining clash in the same drop.

import { useState } from "react";
import { useApp } from "../store";

export function ClashDialog() {
  const clash = useApp((s) => s.clash);
  const [applyToRest, setApplyToRest] = useState(false);
  if (!clash) return null;
  const { item, remaining, answer } = clash;
  const library = item.libraryName === "_Hidden" ? "Hidden" : item.libraryName;
  const reply = (choice: "merge" | "suffix" | null) => {
    answer(choice, applyToRest);
    setApplyToRest(false);
  };

  return (
    <div className="modal-backdrop">
      <div className="dialog narrow" role="alertdialog" aria-modal="true" aria-labelledby="clash-title">
        <h2 id="clash-title">“{item.modelName}” already exists in {library}</h2>
        <p className="intro">
          What should happen to <b>{item.name}</b>?
        </p>
        <div className="choice-list">
          <button className="choice" onClick={() => reply("merge")} data-choice="merge">
            <b>Add into the existing model</b>
            <span>Identical files are skipped; different files with the same name are kept as “name (2)”.</span>
          </button>
          <button className="choice" onClick={() => reply("suffix")} data-choice="suffix">
            <b>Save as a new model</b>
            <span>Filed as “{item.modelName} (2)”, or the next free number.</span>
          </button>
        </div>
        {remaining > 0 && (
          <label className="check-line">
            <input type="checkbox" checked={applyToRest} onChange={(e) => setApplyToRest(e.target.checked)} />
            Do this for the remaining {remaining} {remaining === 1 ? "clash" : "clashes"}
          </label>
        )}
        <div className="dialog-actions">
          <button className="ghost-button" onClick={() => reply(null)} data-choice="cancel">
            Don't file this one
          </button>
        </div>
      </div>
    </div>
  );
}
