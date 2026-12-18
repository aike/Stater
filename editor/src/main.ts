import type { EditorView } from "@codemirror/view";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ask } from "@tauri-apps/plugin-dialog";
import { blockRangeAt, changeFontSize, createEditor, flash, replaceDoc, setErrorLine } from "./editor";
import { StaterFileAdapter } from "./engine/stater-file";
import type { EngineAdapter, LogMessage, ParamBinding } from "./engine/types";
import { knobExtension, knobsOf } from "./widgets/knob";
import * as file from "./file";

const DEFAULT_DOC = `// lceditor — ⌘↵ で保存（stater がホットリロード）
tempo: 120

state main {
    loop_bars: 4

    lane pad {
        osc.saw(freq: 110, detune: 0.08)
            |> filter.lowpass(cutoff: 800 /*@knob 100 5000 curve=exp name=cutoff*/)
            |> gain(0.25 /*@knob 0 1 name=gain*/)
            |> out
    }
}
`;

const $ = (id: string) => document.getElementById(id)!;
const consoleEl = $("console");
const engineStatus = $("status-engine");
const fileStatus = $("status-file");
const appWindow = getCurrentWindow();

// ---- 状態 ----

let currentPath: string | null = null;
let dirty = false;
let engineReady = false;
/** 最後に評価したときのノブの値（ダブルクリックで戻す先） */
const evaluatedValues = new Map<string, number>();

function updateTitle() {
  const name = currentPath ? file.basename(currentPath) : "untitled";
  const mark = dirty ? " •" : "";
  appWindow.setTitle(`${name}${mark} — lceditor`).catch(() => {});
  fileStatus.textContent = (currentPath ?? "(未保存)") + mark;
}

function setDirty(d: boolean) {
  if (dirty === d) return;
  dirty = d;
  updateTitle();
}

// ---- コンソール ----

function log(msg: LogMessage) {
  const line = document.createElement("div");
  line.className = `log-${msg.level}`;
  const t = new Date().toLocaleTimeString("ja-JP", { hour12: false });
  line.textContent = `${t}  ${msg.text}`;
  consoleEl.appendChild(line);
  while (consoleEl.childElementCount > 300) consoleEl.firstElementChild!.remove();
  consoleEl.scrollTop = consoleEl.scrollHeight;
}

// ---- エンジン ----

// view は後で生成されるが、評価時（＝保存時）には存在する
const engine: EngineAdapter = new StaterFileAdapter(async () => ((await saveFile(view)) ? currentPath : null));
engine.onLog(log);

engine
  .init()
  .then(() => {
    engineReady = true;
    engineStatus.textContent = `engine: ${engine.name}`;
    engineStatus.className = "ready";
  })
  .catch((e) => {
    engineStatus.textContent = `engine: ${engine.name} (init failed)`;
    engineStatus.className = "error";
    log({ level: "error", text: `engine init failed: ${e?.message ?? e}` });
  });

async function runEval(view: EditorView, scope: "auto" | "line" | "document") {
  if (!engineReady) {
    log({ level: "error", text: "engine is not ready yet" });
    return;
  }
  const state = view.state;
  let range: { from: number; to: number };
  if (scope === "document" || engine.evalScope === "document") {
    range = { from: 0, to: state.doc.length };
  } else if (scope === "line") {
    const sel = state.selection.main;
    range = sel.empty ? state.doc.lineAt(sel.head) : { from: sel.from, to: sel.to };
  } else {
    range = blockRangeAt(state, state.selection.main.head);
  }
  const code = state.sliceDoc(range.from, range.to);
  if (!code.trim()) return;

  // 評価範囲内のノブ（位置は評価コード基準に変換）
  const params: ParamBinding[] = knobsOf(state)
    .filter((k) => k.numFrom >= range.from && k.to <= range.to)
    .map((k) => ({ id: k.id, value: k.value, numFrom: k.numFrom - range.from, to: k.to - range.from }));

  flash(view, range.from, range.to);
  setErrorLine(view, null);
  const res = await engine.evaluate(code, params);
  if (res.ok) for (const p of params) evaluatedValues.set(p.id, p.value);
  if (!res.ok && res.error.line != null) {
    // 評価コード内の行番号 → 文書上の行番号
    const baseLine = view.state.doc.lineAt(Math.min(range.from, view.state.doc.length)).number;
    setErrorLine(view, baseLine + res.error.line - 1);
  }
}

// ---- ファイル操作 ----

async function confirmDiscard(): Promise<boolean> {
  if (!dirty) return true;
  return ask("保存されていない変更があります。破棄しますか？", { title: "lceditor", kind: "warning" });
}

async function loadPath(view: EditorView, path: string) {
  const text = await file.readFile(path);
  replaceDoc(view, text);
  currentPath = path;
  dirty = false;
  updateTitle();
  await file.setLastFile(path);
}

async function openFile(view: EditorView) {
  if (!(await confirmDiscard())) return;
  const path = await file.pickOpenPath();
  if (!path) return;
  try {
    await loadPath(view, path);
    log({ level: "info", text: `opened ${path}` });
  } catch (e) {
    log({ level: "error", text: `open failed: ${e}` });
  }
}

async function saveFile(view: EditorView, saveAs = false): Promise<boolean> {
  let path = currentPath;
  if (saveAs || !path) {
    path = await file.pickSavePath(currentPath);
    if (!path) return false;
  }
  try {
    await file.writeFile(path, view.state.doc.toString());
    const changedPath = path !== currentPath;
    currentPath = path;
    dirty = false;
    updateTitle();
    if (changedPath) await file.setLastFile(path);
    log({ level: "info", text: `saved ${path}` });
    return true;
  } catch (e) {
    log({ level: "error", text: `save failed: ${e}` });
    return false;
  }
}

async function newFile(view: EditorView) {
  if (!(await confirmDiscard())) return;
  replaceDoc(view, DEFAULT_DOC);
  currentPath = null;
  dirty = false;
  updateTitle();
  await file.setLastFile(null);
}

// ---- 起動 ----

const run = (fn: (v: EditorView) => unknown) => (v: EditorView) => {
  fn(v);
  return true;
};

const view = createEditor({
  parent: $("editor"),
  doc: DEFAULT_DOC,
  onChange: () => setDirty(true),
  extra: [
    knobExtension({
      onChange: (id, value) => {
        if (engineReady) engine.setParam(id, value);
      },
      resetValue: (id) => evaluatedValues.get(id) ?? null,
    }),
  ],
  keys: [
    { key: "Mod-Enter", run: run((v) => runEval(v, "auto")) },
    { key: "Shift-Enter", run: run((v) => runEval(v, "line")) },
    { key: "Mod-Shift-Enter", run: run((v) => runEval(v, "document")) },
    { key: "Mod-.", run: run(() => engine.hush()), preventDefault: true },
    { key: "Mod-s", run: run((v) => saveFile(v)), preventDefault: true },
    { key: "Mod-Shift-s", run: run((v) => saveFile(v, true)), preventDefault: true },
    { key: "Mod-o", run: run((v) => openFile(v)), preventDefault: true },
    { key: "Mod-n", run: run((v) => newFile(v)), preventDefault: true },
    { key: "Mod-=", run: run(() => changeFontSize(1)), preventDefault: true },
    { key: "Mod--", run: run(() => changeFontSize(-1)), preventDefault: true },
  ],
});
view.focus();
updateTitle();

// 前回のファイルを開く
file
  .getLastFile()
  .then(async (p) => {
    if (!p) return;
    try {
      await loadPath(view, p);
    } catch {
      log({ level: "info", text: `last file not found: ${p}` });
      await file.setLastFile(null);
    }
  })
  .catch(() => {});

// 未保存で閉じようとしたら確認
appWindow.onCloseRequested(async (event) => {
  if (!dirty) return;
  const discard = await ask("保存されていない変更があります。破棄して終了しますか？", {
    title: "lceditor",
    kind: "warning",
  });
  if (!discard) event.preventDefault();
});
