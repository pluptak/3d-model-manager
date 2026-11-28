// A minimal Chrome DevTools Protocol client for the running app's WebView2 (port 9223, opened by
// scripts/dev.mjs). Used by ui-check.mjs to drive and inspect the real window.

import { writeFileSync } from "node:fs";

export async function connect(port = 9223, urlPart = "localhost:1430") {
  let page;
  for (let i = 0; i < 60 && !page; i++) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
      page = targets.find((t) => t.type === "page" && t.url.includes(urlPart));
    } catch {
      /* not up yet */
    }
    if (!page) await sleep(1000);
  }
  if (!page) throw new Error(`No app page on DevTools port ${port}`);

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
    if (r.result?.exceptionDetails) throw new Error(`evaluate failed: ${JSON.stringify(r.result.exceptionDetails)}`);
    return r.result?.result?.value;
  };

  return {
    send,
    evaluate,
    async screenshot(path) {
      const r = await send("Page.captureScreenshot", { format: "png" });
      writeFileSync(path, Buffer.from(r.result.data, "base64"));
      return path;
    },
    async waitFor(expression, timeoutMs = 15000) {
      const start = Date.now();
      while (Date.now() - start < timeoutMs) {
        if (await evaluate(expression)) return true;
        await sleep(200);
      }
      throw new Error(`Timed out waiting for: ${expression}`);
    },
    /** Clicks the first element matching selector, waiting up to 5 s for it (menus and dialogs open a beat later on a busy machine). */
    async click(selector) {
      const start = Date.now();
      while (!(await evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`))) {
        if (Date.now() - start > 5000) throw new Error(`No element for ${selector}`);
        await sleep(100);
      }
      await sleep(250);
    },
    async type(selector, text) {
      // Sets a React-controlled input's value and fires the input event React listens for.
      const ok = await evaluate(`(() => {
        const el = document.querySelector(${JSON.stringify(selector)});
        if (!el) return false;
        el.focus();
        const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
        Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, ${JSON.stringify(text)});
        el.dispatchEvent(new Event('input', { bubbles: true }));
        return true;
      })()`);
      if (!ok) throw new Error(`No element for ${selector}`);
      await sleep(250);
    },
    /** Centre of the first element matching selector, in CSS pixels, or null. */
    async center(selector) {
      return evaluate(`(() => {
        const el = document.querySelector(${JSON.stringify(selector)});
        if (!el) return null;
        el.scrollIntoView({ block: 'nearest' });
        const r = el.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      })()`);
    },
    /**
     * A real pointer drag (press, move in steps, release) from an element to another element or to
     * a point { x, y }. Returns what `probe` says just before the release: by default, the drop
     * target that lights up.
     */
    async drag(fromSelector, toSelector, probe = `document.querySelector('.drop-hover')?.dataset.drop ?? null`) {
      const from = await this.center(fromSelector);
      const to = typeof toSelector === "string" ? await this.center(toSelector) : toSelector;
      if (!from || !to) throw new Error(`drag: missing ${!from ? fromSelector : toSelector}`);
      await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: from.x, y: from.y });
      await send("Input.dispatchMouseEvent", { type: "mousePressed", x: from.x, y: from.y, button: "left", buttons: 1, clickCount: 1 });
      for (let i = 1; i <= 12; i++) {
        const x = from.x + ((to.x - from.x) * i) / 12;
        const y = from.y + ((to.y - from.y) * i) / 12;
        await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "left", buttons: 1 });
        await sleep(20);
      }
      await sleep(80);
      const hover = await evaluate(probe);
      await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: to.x, y: to.y, button: "left", buttons: 0, clickCount: 1 });
      await sleep(300);
      return hover;
    },
    close: () => ws.close(),
  };
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
