// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
// Drives the real application through WebView2's debugging port, for testing.
//   Start the app with WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333
//   node scripts/ui-drive.mjs <steps.json> <screenshot-folder>
// A step is one of {"click": text}, {"type": [label, value]}, {"eval": js},
// {"until": js}, {"wait": ms}, {"shot": name}, {"size": [w, h]}, {"fit": true}.
import { readFile, writeFile } from "node:fs/promises";

const [stepsFile, out] = process.argv.slice(2);
const steps = JSON.parse((await readFile(stepsFile, "utf8")).replace(/^﻿/, ""));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let page;
for (let i = 0; i < 60 && !page; i++) {
  try {
    const list = await (await fetch("http://127.0.0.1:9333/json")).json();
    page = list.find((p) => p.type === "page" && !p.url.startsWith("devtools"));
  } catch {}
  if (!page) await sleep(500);
}
if (!page) throw new Error("The app's debugging port did not appear");

const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  ws.onopen = resolve;
  ws.onerror = reject;
});
let next = 0;
const waiting = new Map();
const errors = [];
ws.onmessage = (m) => {
  const d = JSON.parse(m.data);
  if (d.id) waiting.get(d.id)?.(d);
  else if (d.method === "Runtime.exceptionThrown") errors.push(d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text);
  else if (d.method === "Runtime.consoleAPICalled" && d.params.type === "error") errors.push(d.params.args.map((a) => a.value ?? a.description).join(" "));
  else if (d.method === "Log.entryAdded" && d.params.entry.level === "error") {
    // A file Windows cannot preview answers 404, and the app shows an icon.
    if (!d.params.entry.url?.startsWith("http://thumb.localhost/")) errors.push(`${d.params.entry.text} ${d.params.entry.url ?? ""}`);
  }
};
const send = (method, params = {}) =>
  new Promise((resolve, reject) => {
    const id = ++next;
    waiting.set(id, (d) => {
      waiting.delete(id);
      d.error ? reject(new Error(d.error.message)) : resolve(d.result);
    });
    ws.send(JSON.stringify({ id, method, params }));
  });
async function evaluate(expression) {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? "evaluation failed");
  return r.result.value;
}
await send("Runtime.enable");
await send("Log.enable");

const find = (text) => `(() => {
  const wanted = ${JSON.stringify(text)};
  const scope = document.querySelector('dialog[open]') ?? document;
  const all = [...scope.querySelectorAll('button, [role=tab], label, summary')];
  const label = (e) => (e.getAttribute('aria-label') || e.textContent).replace(/\\s+/g, ' ').trim();
  return all.find((e) => !e.disabled && label(e) === wanted) ?? all.find((e) => !e.disabled && label(e).startsWith(wanted));
})()`;

let failed = false;
for (const [n, step] of steps.entries()) {
  try {
    if (step.click) {
      await until(`!!${find(step.click)}`);
      await evaluate(`${find(step.click)}.click()`);
      await sleep(250);
    } else if (step.type) {
      const [label, value] = step.type;
      const q = `[...document.querySelectorAll('input, textarea, select')].find((e) => (e.getAttribute('aria-label') || e.closest('label')?.querySelector('span')?.textContent || e.placeholder || '').includes(${JSON.stringify(label)}))`;
      await until(`!!${q}`);
      await evaluate(`(() => { const e = ${q}; e.value = ${JSON.stringify(value)}; e.dispatchEvent(new Event('input', {bubbles: true})); e.dispatchEvent(new Event('change', {bubbles: true})); })()`);
      await sleep(150);
    } else if (step.eval) {
      const v = await evaluate(step.eval);
      if (v !== undefined) console.log(`step ${n}:`, typeof v === "string" ? v : JSON.stringify(v));
    } else if (step.until) {
      await until(step.until, step.timeout);
    } else if (step.wait) {
      await sleep(step.wait);
    } else if (step.size) {
      // Pretends the page is this big whatever the window is, so give it back
      // with {"fit": true} or the window will look cut off.
      await send("Emulation.setDeviceMetricsOverride", { width: step.size[0], height: step.size[1], deviceScaleFactor: 1, mobile: false });
      await sleep(400);
    } else if (step.fit) {
      await send("Emulation.clearDeviceMetricsOverride");
      await sleep(400);
    } else if (step.shot) {
      await sleep(350);
      const r = await send("Page.captureScreenshot", { format: "jpeg", quality: 80 });
      await writeFile(`${out}/${step.shot}.jpg`, Buffer.from(r.data, "base64"));
    }
  } catch (e) {
    console.log(`step ${n} failed: ${JSON.stringify(step)}: ${e.message}`);
    console.log((await evaluate("document.querySelector('main')?.innerText.slice(0, 1500)")) ?? "");
    failed = true;
    break;
  }
}

async function until(expression, timeout = 20000) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    if (await evaluate(expression)) return;
    await sleep(150);
  }
  throw new Error(`timed out waiting for ${expression}`);
}

console.log(errors.length ? `page errors:\n${errors.join("\n")}` : "no page errors");
ws.close();
process.exit(failed || errors.length ? 1 : 0);
