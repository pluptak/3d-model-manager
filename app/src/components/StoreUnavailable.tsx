// Shown instead of the store while it can't be reached (docs/spec.md, "When the store is
// unreachable"). The inbox keeps working, filing waits, and the app checks again every 15 s.

import { useState } from "react";
import { useApp } from "../store";
import { Icon } from "./Icon";

export function StoreUnavailable() {
  const root = useApp((s) => s.status?.storeRoot ?? "");
  const { retryStore, openSettings } = useApp.getState();
  const [trying, setTrying] = useState(false);

  return (
    <div className="unavailable" role="alert">
      <Icon name="alert" size={34} />
      <h2>Store unavailable</h2>
      <p>
        Can't reach <code>{root}</code>. Is the server on and the network connected? Your inbox still works, and filing will
        be possible again once the store is back. The app keeps checking every 15 seconds.
      </p>
      <div className="row">
        <button
          className="primary"
          disabled={trying}
          onClick={async () => {
            setTrying(true);
            await retryStore();
            setTrying(false);
          }}
        >
          {trying ? "Checking…" : "Retry"}
        </button>
        <button className="ghost-button" onClick={() => openSettings(true)}>
          Settings
        </button>
      </div>
    </div>
  );
}
