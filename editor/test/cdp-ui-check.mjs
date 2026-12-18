// node test/cdp-ui-check.mjs <port> <url> <screenshot.png>
import { writeFileSync } from "node:fs";
const [port, url, shot] = process.argv.slice(2);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let targets;
for (let i = 0; i < 50; i++) { try { targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json(); break; } catch { await sleep(200); } }
const ws = new WebSocket(targets.find((t) => t.type === "page").webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
let id = 0; const pending = new Map();
ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); pending.get(m.id)?.(m); pending.delete(m.id); });
const send = (method, params) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
await send("Emulation.setDeviceMetricsOverride", { width: 900, height: 260, deviceScaleFactor: 2, mobile: false });
await send("Page.navigate", { url });
for (let i = 0; i < 100; i++) { const r = await send("Runtime.evaluate", { expression: "window.ready===true", returnByValue: true }); if (r.result?.result?.value) break; await sleep(200); }
await sleep(300);
const pre = await send("Page.captureScreenshot", { format: "png" });
writeFileSync(shot, Buffer.from(pre.result.data, "base64"));
const r = await send("Runtime.evaluate", { expression: "runUi()", awaitPromise: true, returnByValue: true });
console.log(JSON.stringify(r.result?.exceptionDetails ? r.result.exceptionDetails.exception?.description : r.result?.result?.value, null, 1));
ws.close(); process.exit(0);
