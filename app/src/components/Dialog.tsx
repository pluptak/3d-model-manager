// The app's one confirmation / one-line prompt dialog (useApp.ask). Enter confirms, Escape cancels.

import { useEffect, useRef, useState } from "react";
import { useApp } from "../store";

export function Dialog() {
  const dialog = useApp((s) => s.dialog);
  const [value, setValue] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const confirmRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!dialog) return;
    setValue(dialog.input ?? "");
    setTimeout(() => {
      if (dialog.input !== undefined) {
        inputRef.current?.focus();
        inputRef.current?.select();
      } else {
        confirmRef.current?.focus();
      }
    }, 0);
  }, [dialog]);

  if (!dialog) return null;
  const confirm = () => dialog.resolve(dialog.input !== undefined ? value : true);
  const cancel = () => dialog.resolve(null);

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && cancel()}>
      <div
        className="dialog narrow"
        role="dialog"
        aria-modal="true"
        aria-labelledby="dialog-title"
        onKeyDown={(e) => {
          if (e.key === "Escape") cancel();
          if (e.key === "Enter" && dialog.input !== undefined) confirm();
        }}
      >
        <h2 id="dialog-title">{dialog.title}</h2>
        {dialog.body && <p className="intro">{dialog.body}</p>}
        {dialog.input !== undefined && (
          <input ref={inputRef} className="dialog-input" value={value} onChange={(e) => setValue(e.target.value)} aria-label={dialog.title} />
        )}
        <div className="dialog-actions">
          <button className="ghost-button" onClick={cancel} data-dialog="cancel">
            {dialog.cancelLabel ?? "Cancel"}
          </button>
          <button
            ref={confirmRef}
            className={`primary ${dialog.danger ? "danger" : ""}`}
            onClick={confirm}
            disabled={dialog.input !== undefined && !value.trim()}
            data-dialog="confirm"
          >
            {dialog.confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
