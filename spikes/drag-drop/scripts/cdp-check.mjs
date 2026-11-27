// Drives the in-app pointer drags in the running spike over the Chrome DevTools Protocol.
//
// Start the spike with WebView2's debugging port open first (see README.md), then run
// `npm run cdp-check`. It drags the first inbox item onto a library and onto a model tile with
// synthetic mouse input inside the real WebView2, with Tauri's native drop still enabled, and
// reads the result back from window.__spike. It cannot test Explorer drops or drag-out: those are
// OS-level drags, which only a person (or real mouse input) can make.

const PORT = process.env.CDP_PORT ?? "9222";

const targets = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
const page = targets.find((t) => t.type === "page" && t.url.includes("localhost:1420"));
if (!page) {
  console.error("No spike page found on the debugging port. Targets:", targets.map((t) => t.url));
  process.exit(2);
}

const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  ws.onopen = resolve;
  ws.onerror = reject;
});

let nextId = 1;
const pending = new Map();
ws.onmessage = (msg) => {
  const data = JSON.parse(msg.data);
  if (data.id && pending.has(data.id)) {
    pending.get(data.id)(data);
    pending.delete(data.id);
  }
};
const send = (method, params = {}) =>
  new Promise((resolve) => {
    const id = nextId++;
    pending.set(id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });
const evaluate = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  return r.result?.result?.value;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const center = (selector) =>
  evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`);

async function drag(from, to, label) {
  await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: from.x, y: from.y });
  await send("Input.dispatchMouseEvent", { type: "mousePressed", x: from.x, y: from.y, button: "left", buttons: 1, clickCount: 1 });
  let hoverMidway = null;
  const steps = 12;
  for (let i = 1; i <= steps; i++) {
    const x = from.x + ((to.x - from.x) * i) / steps;
    const y = from.y + ((to.y - from.y) * i) / steps;
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "left", buttons: 1 });
    await sleep(25);
  }
  await sleep(100);
  hoverMidway = await evaluate("window.__spike?.hover ?? null");
  await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: to.x, y: to.y, button: "left", buttons: 0, clickCount: 1 });
  await sleep(300);
  console.log(`${label}: hover at the end of the drag = ${hoverMidway}`);
  return hoverMidway;
}

const item = await center("[data-inbox-item]");
const library = await center('[data-drop="library:Tools"]');
const model = await center('[data-drop="model:Goblin"]');
if (!item || !library || !model) {
  console.error("Could not find the inbox item or the drop targets", { item, library, model });
  process.exit(2);
}

const h1 = await drag(item, library, "inbox → library:Tools");
const h2 = await drag(item, model, "inbox → model:Goblin");

const checks = await evaluate("window.__spike.checks");
const log = await evaluate("window.__spike.log.slice(0, 8)");
const byId = Object.fromEntries(checks.map((c) => [c.id, c]));
for (const id of ["pointer-library", "pointer-model"]) {
  console.log(`${id}: ${byId[id].status} ${byId[id].detail}`);
}
console.log("Latest log lines:");
for (const l of log.reverse()) console.log(`  ${l.time} [${l.kind}] ${l.msg}`);

const ok =
  byId["pointer-library"].status === "pass" &&
  byId["pointer-model"].status === "pass" &&
  h1 === "library:Tools" &&
  h2 === "model:Goblin";
console.log(ok ? "CDP CHECK PASSED" : "CDP CHECK FAILED");
ws.close();
process.exit(ok ? 0 : 1);
