// The drag-and-drop spike's whole UI and the drag logic under test (docs/spec.md, "Risks to prove early").
//
// Three kinds of drag meet in one window:
// - Explorer → app: Tauri's native drop (dragDropEnabled), which on Windows takes over the webview's
//   OLE drop target. Its position is physical pixels, so it is divided by devicePixelRatio and
//   hit-tested with elementFromPoint; the red dot shows where the app thinks the cursor is.
// - Inside the app: pointer events with pointer capture, not HTML5 drag and drop, which the native
//   drop is expected to break. An HTML5 item is kept to record whether it really does.
// - App → Explorer or slicer: tauri-plugin-drag's startDrag, either from a handle at once, or handed
//   off from an in-app drag when the pointer leaves the window.
//
// Every event goes to the on-screen log and to ../results.log (via the append_log command), and the
// checks panel turns green as each case is seen. "look" means the app saw it but a person has to
// confirm it landed where they meant.

import { useCallback, useEffect, useRef, useState } from "react";
import type { PointerEvent as ReactPointerEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { startDrag } from "@crabnebula/tauri-plugin-drag";

type Entry = { name: string; path: string; is_dir: boolean; size: number };
type Status = "pending" | "pass" | "fail" | "look" | "info";
type Check = { id: string; title: string; how: string; status: Status; detail: string };
type LogLine = { time: string; kind: string; msg: string };

const LIBRARIES = ["Miniatures", "Tools", "Unsorted", "_Hidden"];
const MODELS = ["Goblin", "Benchy", "Cable clip", "Dragon bust"];

const INITIAL_CHECKS: Check[] = [
  {
    id: "explorer-hover",
    title: "Explorer drag: the hover follows the cursor",
    how: "Drag a file from Explorer over the libraries and model tiles without letting go. The red dot should sit at the cursor tip, and the tile under it should light up.",
    status: "pending",
    detail: "",
  },
  {
    id: "explorer-drop",
    title: "Explorer drop lands on the right target",
    how: "Drop a file from Explorer onto a library, then another onto a model tile.",
    status: "pending",
    detail: "",
  },
  {
    id: "pointer-library",
    title: "In-app drag: inbox item onto a library",
    how: "Drag an inbox item by its name onto a library.",
    status: "pending",
    detail: "",
  },
  {
    id: "pointer-model",
    title: "In-app drag: inbox item onto a model tile",
    how: "Drag an inbox item by its name onto a model tile.",
    status: "pending",
    detail: "",
  },
  {
    id: "html5",
    title: "HTML5 drag and drop (expected not to work)",
    how: "Drag the dashed 'HTML5 item' onto the dashed HTML5 drop zone.",
    status: "pending",
    detail: "",
  },
  {
    id: "dragout-handle",
    title: "Drag out from a handle",
    how: "Drag an inbox item's ⇱ handle onto an Explorer folder or the desktop (then try your slicer). A copy should appear there.",
    status: "pending",
    detail: "",
  },
  {
    id: "dragout-handoff",
    title: "An in-app drag hands off when it leaves the window",
    how: "Drag an inbox item by its name, carry it out of the window onto Explorer or the slicer, and let go.",
    status: "pending",
    detail: "",
  },
];

function hitTest(x: number, y: number): string | null {
  const el = document.elementFromPoint(x, y);
  return el?.closest<HTMLElement>("[data-drop]")?.dataset.drop ?? null;
}

function fmtSize(n: number): string {
  return n < 1024 ? `${n} B` : `${(n / 1024).toFixed(1)} KB`;
}

export default function App() {
  const [entries, setEntries] = useState<Entry[]>([]);
  const [checks, setChecks] = useState<Check[]>(INITIAL_CHECKS);
  const [logLines, setLogLines] = useState<LogLine[]>([]);
  const [hover, setHover] = useState<string | null>(null);
  const [dot, setDot] = useState<{ x: number; y: number } | null>(null);
  const [folder, setFolder] = useState("");
  const [lastDrop, setLastDrop] = useState<string>("");

  const iconRef = useRef("");
  const folderRef = useRef("");
  const ghostRef = useRef<HTMLDivElement>(null);
  const hoverRef = useRef<string | null>(null);
  const html5Ref = useRef({ dragstart: false, dragover: false, drop: false });

  const log = useCallback((kind: string, msg: string) => {
    const time = new Date().toISOString();
    setLogLines((ls) => [{ time, kind, msg }, ...ls].slice(0, 400));
    invoke("append_log", { line: `${time} [${kind}] ${msg}` }).catch(() => {});
  }, []);

  const setCheck = useCallback((id: string, status: Status, detail: string) => {
    setChecks((cs) =>
      cs.map((c) => {
        if (c.id !== id) return c;
        // A person's verdict is final: an automatic "look" never overwrites it.
        if ((c.status === "pass" || c.status === "fail") && status === "look") return c;
        return { ...c, status, detail };
      }),
    );
  }, []);

  const setHoverIfChanged = useCallback((target: string | null) => {
    if (hoverRef.current !== target) {
      hoverRef.current = target;
      setHover(target);
    }
  }, []);

  const loadInbox = useCallback(async () => {
    const dir = folderRef.current;
    if (!dir) return;
    try {
      setEntries(await invoke<Entry[]>("list_dir", { path: dir }));
    } catch (err) {
      log("error", `list_dir failed: ${err}`);
    }
  }, [log]);

  // Startup: paths from the Rust side, then the inbox.
  useEffect(() => {
    (async () => {
      folderRef.current = await invoke<string>("test_folder");
      iconRef.current = await invoke<string>("drag_icon");
      setFolder(folderRef.current);
      log(
        "session",
        `start dpr=${window.devicePixelRatio} inner=${window.innerWidth}x${window.innerHeight} screen=${screen.width}x${screen.height} ua=${navigator.userAgent}`,
      );
      await loadInbox();
    })();
  }, [log, loadInbox]);

  // Explorer → app: Tauri's native drop.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    let lastOverLog = 0;
    getCurrentWebview()
      .onDragDropEvent(({ payload }) => {
        if (payload.type === "leave") {
          setDot(null);
          setHoverIfChanged(null);
          log("native", "leave");
          return;
        }
        const dpr = window.devicePixelRatio;
        const x = payload.position.x / dpr;
        const y = payload.position.y / dpr;
        const target = hitTest(x, y);
        const where = `phys=(${payload.position.x},${payload.position.y}) logical=(${x.toFixed(0)},${y.toFixed(0)}) dpr=${dpr} target=${target ?? "-"}`;
        setDot({ x, y });
        setHoverIfChanged(target);
        if (payload.type === "enter") {
          log("native", `enter paths=${JSON.stringify(payload.paths)} ${where}`);
        } else if (payload.type === "over") {
          if (target) setCheck("explorer-hover", "look", `hovered ${target}. Did the dot sit at the cursor tip?`);
          const now = performance.now();
          if (now - lastOverLog > 400) {
            lastOverLog = now;
            log("native", `over ${where}`);
          }
        } else if (payload.type === "drop") {
          setDot(null);
          setHoverIfChanged(null);
          log("native", `drop paths=${JSON.stringify(payload.paths)} ${where}`);
          setLastDrop(`${payload.paths.length} item(s) → ${target ?? "nothing"}`);
          if (folderRef.current && payload.paths.some((p) => p.startsWith(folderRef.current))) {
            log("native", "note: these are the app's own test files, so a drag-out came back into the window");
          }
          if (target) {
            setCheck("explorer-drop", "look", `dropped on ${target}. Is that where you let go?`);
          }
        }
      })
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [log, setCheck, setHoverIfChanged]);

  // App → outside: the drag plugin.
  const dragOut = useCallback(
    (entry: Entry, checkId: "dragout-handle" | "dragout-handoff", kind: string) => {
      startDrag({ item: [entry.path], icon: iconRef.current, mode: "copy" }, (r) => {
        log(kind, `result=${r.result} cursor=(${r.cursorPos.x},${r.cursorPos.y})`);
        if (r.result === "Dropped") {
          setCheck(checkId, "look", "Windows reported Dropped. Did a copy appear where you let go?");
        } else {
          setCheck(checkId, "fail", "Windows reported Cancelled.");
        }
      }).catch((err) => {
        log(kind, `startDrag failed: ${err}`);
        setCheck(checkId, "fail", `startDrag failed: ${err}`);
      });
    },
    [log, setCheck],
  );

  const onHandlePointerDown = (e: ReactPointerEvent<HTMLElement>, entry: Entry) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    log("dragout", `handle drag of ${entry.path}`);
    dragOut(entry, "dragout-handle", "dragout");
  };

  // Inside the app: pointer events with capture.
  const onItemPointerDown = (e: ReactPointerEvent<HTMLElement>, entry: Entry) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const el = e.currentTarget;
    const pointerId = e.pointerId;
    el.setPointerCapture(pointerId);
    const startX = e.clientX;
    const startY = e.clientY;
    let active = false;
    let done = false;

    const ghost = ghostRef.current;
    const finish = () => {
      done = true;
      el.removeEventListener("pointermove", onMove);
      el.removeEventListener("pointerup", onUp);
      el.removeEventListener("pointercancel", onCancel);
      el.removeEventListener("lostpointercapture", onLost);
      if (ghost) ghost.style.display = "none";
      setHoverIfChanged(null);
    };

    const onMove = (ev: PointerEvent) => {
      if (!active) {
        if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 5) return;
        active = true;
        if (ghost) {
          ghost.textContent = entry.name;
          ghost.style.display = "block";
        }
        log("pointer", `drag start ${entry.name}`);
      }
      const outside =
        ev.clientX <= 0 || ev.clientY <= 0 || ev.clientX >= window.innerWidth - 1 || ev.clientY >= window.innerHeight - 1;
      if (outside) {
        finish();
        try {
          el.releasePointerCapture(pointerId);
        } catch {
          /* already released */
        }
        log("handoff", `left the window at (${ev.clientX},${ev.clientY}); starting a native drag of ${entry.path}`);
        dragOut(entry, "dragout-handoff", "handoff");
        return;
      }
      if (ghost) ghost.style.transform = `translate(${ev.clientX + 14}px, ${ev.clientY + 10}px)`;
      setHoverIfChanged(hitTest(ev.clientX, ev.clientY));
    };

    const onUp = (ev: PointerEvent) => {
      finish();
      if (!active) return;
      const target = hitTest(ev.clientX, ev.clientY);
      log("pointer", `drop ${entry.name} on ${target ?? "(nothing)"} at (${ev.clientX},${ev.clientY})`);
      setLastDrop(`${entry.name} → ${target ?? "nothing"}`);
      if (target?.startsWith("library:")) setCheck("pointer-library", "pass", `${entry.name} → ${target}`);
      if (target?.startsWith("model:")) setCheck("pointer-model", "pass", `${entry.name} → ${target}`);
    };

    const onCancel = () => {
      if (done) return;
      finish();
      log("pointer", "pointercancel");
    };

    const onLost = () => {
      if (done) return;
      finish();
      log("pointer", "lostpointercapture before pointerup");
    };

    el.addEventListener("pointermove", onMove);
    el.addEventListener("pointerup", onUp);
    el.addEventListener("pointercancel", onCancel);
    el.addEventListener("lostpointercapture", onLost);
  };

  // HTML5 drag and drop, kept to record what the native drop does to it.
  const html5Summary = () => {
    const h = html5Ref.current;
    return `dragstart: ${h.dragstart ? "yes" : "no"}, dragover on zone: ${h.dragover ? "yes" : "no"}, drop: ${h.drop ? "yes" : "no"}`;
  };

  const verdict = (c: Check, ok: boolean) => {
    log("you", `${c.id}: ${ok ? "worked" : "did not work"}`);
    setCheck(c.id, ok ? "pass" : "fail", `${c.detail ? `${c.detail} ` : ""}(${ok ? "confirmed" : "marked failed"} by you)`);
  };

  // For scripts/cdp-check.mjs.
  useEffect(() => {
    (window as unknown as { __spike: unknown }).__spike = { checks, log: logLines, hover };
  }, [checks, logLines, hover]);

  const dropClass = (id: string) => `drop ${hover === id ? "hover" : ""}`;

  return (
    <div className="app">
      <header>
        <h1>Drag-and-drop spike</h1>
        <span className="meta">
          dpr {window.devicePixelRatio} · results → spikes/drag-drop/results.log
          {lastDrop && <> · last drop: <b>{lastDrop}</b></>}
        </span>
        <button onClick={loadInbox}>Reload inbox</button>
        <button onClick={() => setLogLines([])}>Clear log</button>
      </header>

      <main>
        <section className="col">
          <h2>Libraries</h2>
          {LIBRARIES.map((lib) => (
            <div key={lib} data-drop={`library:${lib}`} className={dropClass(`library:${lib}`)}>
              {lib}
            </div>
          ))}
          <h2>Models in Miniatures</h2>
          <div className="tiles">
            {MODELS.map((m) => (
              <div key={m} data-drop={`model:${m}`} className={`tile ${dropClass(`model:${m}`)}`}>
                <div className="thumb" />
                {m}
              </div>
            ))}
          </div>
        </section>

        <section className="col">
          <h2>Inbox</h2>
          <p className="hint">{folder}</p>
          {entries.map((en) => (
            <div key={en.path} className="item">
              <span
                className="handle"
                title="Drag out to Explorer or a slicer"
                onPointerDown={(e) => onHandlePointerDown(e, en)}
              >
                ⇱
              </span>
              <span className="name" data-inbox-item={en.name} onPointerDown={(e) => onItemPointerDown(e, en)}>
                {en.is_dir ? "📁 " : ""}
                {en.name}
              </span>
              <span className="size">{en.is_dir ? "folder" : fmtSize(en.size)}</span>
            </div>
          ))}

          <h2>HTML5 test</h2>
          <div
            className="html5-item"
            draggable
            onDragStart={(e) => {
              e.dataTransfer.setData("text/plain", "html5 item");
              html5Ref.current.dragstart = true;
              log("html5", "dragstart fired");
            }}
            onDragEnd={() => {
              log("html5", `dragend fired. ${html5Summary()}`);
              setCheck("html5", "info", html5Summary());
            }}
          >
            HTML5 item
          </div>
          <div
            className="html5-zone"
            onDragOver={(e) => {
              e.preventDefault();
              if (!html5Ref.current.dragover) log("html5", "dragover fired on the zone");
              html5Ref.current.dragover = true;
            }}
            onDrop={(e) => {
              e.preventDefault();
              html5Ref.current.drop = true;
              log("html5", "drop fired on the zone");
              setCheck("html5", "info", html5Summary());
            }}
          >
            HTML5 drop zone
          </div>
        </section>

        <section className="col wide">
          <h2>Checks</h2>
          {checks.map((c) => (
            <div key={c.id} className={`check ${c.status}`}>
              <div className="check-head">
                <span className="badge">{c.status}</span>
                <b>{c.title}</b>
              </div>
              <div className="how">{c.how}</div>
              {c.detail && <div className="detail">{c.detail}</div>}
              {(c.status === "pending" || c.status === "look" || c.status === "info") && (
                <div className="verdict">
                  <button onClick={() => verdict(c, true)}>✓ Worked</button>
                  <button onClick={() => verdict(c, false)}>✗ Didn't work</button>
                </div>
              )}
            </div>
          ))}
          <h2>Event log</h2>
          <div className="log">
            {logLines.map((l, i) => (
              <div key={i}>
                <span className="t">{l.time.slice(11, 23)}</span> <span className={`k k-${l.kind}`}>{l.kind}</span>{" "}
                {l.msg}
              </div>
            ))}
          </div>
        </section>
      </main>

      <div ref={ghostRef} className="ghost" />
      {dot && <div className="dot" style={{ left: dot.x, top: dot.y }} />}
    </div>
  );
}
