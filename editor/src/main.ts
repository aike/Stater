import { StateBar } from "./statebar";
import { Autosaver, shouldOfferRecovery } from "./autosave";
import { inlineMeterExtension, paintMeters, setInlineMeterData } from "./widgets/meter";
import { paintPlayheads } from "./widgets/playhead";
import { playersOf } from "./blocks";
import { EditorView } from "@codemirror/view";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ask, message } from "@tauri-apps/plugin-dialog";
import { addRecent, clearRecent, installMenu, recentFiles, removeRecent } from "./menu";
import { createEditor, flash, replaceDoc } from "./editor";
import { changeFontSize, resetFontSize, toggleFullscreen, togglePerformMode } from "./perform";
import { type EvalScope, LcpEngine } from "./engine/lcp-engine";
import type { LogMessage } from "./engine/types";
import { knobExtension } from "./widgets/knob";
import * as file from "./file";
import { setupCommandLine } from "./commandline";
import { IS_MAC, IS_WINDOWS, keyLabel } from "./keys";

const ENGINE_URL = "ws://127.0.0.1:7770/lcp";

const DEFAULT_DOC = keyLabel(`// Live Coding Editor — ⌘↵ eval block at cursor · ⌘⇧↵ eval all · ⌘L command · ⌘. stop
// knob: knob(value, min..max, exp) · steps: beat("x.x. x.xX") · meters: meter.level/scope/spectrum/keys() · ⌘M mute · ⌘⇧M solo
tempo: 120

state main {
    loop_bars: 4

    lane pad {
        osc.saw(freq: 110)
            |> filter.lowpass(cutoff: knob(800, 100..5000, exp))
            |> gain(knob(0.25))
            |> meter.scope()
            |> out
    }

    lane hat {
        pattern: beat("x.x. x.xX x.x. xxxX")
        rate: 1/16
        voice {
            osc.noise() |> filter.highpass(cutoff: 7000) |> eg.perc(decay: 0.04) |> gain(knob(0.3)) |> out
        }
    }
}
`);

const $ = (id: string) => document.getElementById(id)!;
// HTML のキーの説明は macOS の表記で書いてあるので、Mac 以外では書き換える
if (!IS_MAC) {
  for (const el of document.querySelectorAll("#status-hint, .cmd-keys-idle kbd")) el.textContent = keyLabel(el.textContent ?? "");
}
if (IS_WINDOWS) {
  $("status-hint").textContent += ` · ${keyLabel("⌃⌘F")} fullscreen`;
  // スクロールバーを暗い色にする（styles.css。Mac には効かせない）
  document.documentElement.classList.add("platform-windows");
}
const consoleEl = $("console");
const engineStatus = $("status-engine");
const fileStatus = $("status-file");
const appWindow = getCurrentWindow();

// ---- 状態 ----

let currentPath: string | null = null;
let dirty = false;

function updateTitle() {
  const name = currentPath ? file.basename(currentPath) : "untitled";
  const mark = dirty ? " •" : "";
  appWindow.setTitle(`${name}${mark} — Live Coding Editor`).catch(() => {});
  fileStatus.textContent = (currentPath ?? "(unsaved)") + mark;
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

const engine = new LcpEngine({
  url: ENGINE_URL,
  view: () => view,
  path: () => currentPath,
  log,
  onStatus: (st) => {
    engineStatus.textContent = st.connected ? `engine: ${st.label}` : st.label;
    engineStatus.className = st.connected ? "ready" : "error";
  },
  flash,
  onMeter: (id, data) => {
    stateBar.setLevel(id, data);
    setInlineMeterData(id, data);
  },
});

function runEval(scope: EvalScope) {
  engine.evaluate(scope);
}

// エディタが子プロセスとして起動したエンジン（Tauri 側）の状態
invoke<{ spawned: boolean; detail: string }>("engine_info")
  .then((info) => log({ level: info.spawned ? "info" : "error", text: info.detail }))
  .catch(() => {});

// ---- 自動保存 ----

const autosaver = new Autosaver(
  { write: file.writeAutosave, remove: file.removeAutosave },
  (e) => log({ level: "error", text: `Autosave failed: ${e}` }),
);
autosaver.start(3000);

/** 退避ファイルが残っていれば、復元するか尋ねる。復元したら true */
async function offerRecovery(view: EditorView, path: string | null, original: string | null): Promise<boolean> {
  const saved = await file.readAutosave(path).catch(() => null);
  if (!shouldOfferRecovery(original, saved)) {
    if (saved) await autosaver.clear(path);
    return false;
  }
  const when = new Date(saved!.savedAt * 1000).toLocaleString();
  const yes = await ask(
    `${path ? file.basename(path) : "Untitled"} has unsaved changes (autosaved ${when}).\nRestore them?`,
    { title: "Live Coding Editor", kind: "warning", okLabel: "Restore", cancelLabel: "Discard" },
  );
  if (!yes) {
    await autosaver.clear(path);
    return false;
  }
  replaceDoc(view, saved!.text);
  engine.onDocReplaced();
  dirty = false;
  setDirty(true);
  autosaver.changed(saved!.text);
  log({ level: "info", text: `Restored from autosave: ${saved!.autosavePath}` });
  return true;
}

// ---- ファイル操作 ----

/**
 * 未保存の変更があれば、保存するか尋ねる。続けてよければ true（保存した・保存しないを選んだ）。
 * `doing` は続けてする操作（"opening another file" など）
 */
async function confirmDiscard(view: EditorView, doing: string): Promise<boolean> {
  if (!dirty) return true;
  const name = currentPath ? file.basename(currentPath) : "Untitled";
  const r = await message(`Do you want to save the changes to ${name} before ${doing}?\nYour changes will be lost if you don't save them.`, {
    title: "Live Coding Editor",
    kind: "warning",
    buttons: { yes: "Save", no: "Don't Save", cancel: "Cancel" },
  });
  if (r === "Save" || r === "Yes") return saveFile(view);
  if (r === "Don't Save" || r === "No") {
    await autosaver.clear();
    return true;
  }
  return false;
}

// ---- メニュー（File） ----

/** 最近使ったファイルを足し、メニューを作り直す */
function rememberRecent(path: string) {
  addRecent(path);
  refreshMenu();
}

function refreshMenu() {
  installMenu(menuActions, recentFiles()).catch((e) => log({ level: "error", text: `menu: ${e}` }));
}

/**
 * メニューの操作。メニューのショートカットとエディタのキー（⌘S など）が両方届くことがあるので、
 * 同じ操作が続けて来たら 2 回目は無視する。実行中の操作（ダイアログ表示中）の間も無視する
 */
let busy = false;
let lastAction = { name: "", at: 0 };
function fileAction(name: string, fn: () => Promise<unknown>) {
  const now = performance.now();
  if (busy || (lastAction.name === name && now - lastAction.at < 400)) return;
  lastAction = { name, at: now };
  busy = true;
  fn()
    .catch((e) => log({ level: "error", text: `${name}: ${e}` }))
    .finally(() => {
      busy = false;
    });
}

async function openRecentFile(view: EditorView, path: string) {
  if (!(await confirmDiscard(view, "opening another file"))) return;
  try {
    await loadPath(view, path);
    log({ level: "info", text: `opened ${path}` });
  } catch (e) {
    log({ level: "error", text: `open failed: ${e}` });
    removeRecent(path);
    refreshMenu();
  }
}

const menuActions = {
  newFile: () => fileAction("new", () => newFile(view)),
  open: () => fileAction("open", () => openFile(view)),
  openRecent: (p: string) => fileAction("open", () => openRecentFile(view, p)),
  clearRecent: () => {
    clearRecent();
    refreshMenu();
  },
  save: () => fileAction("save", () => saveFile(view)),
  saveAs: () => fileAction("saveAs", () => saveFile(view, true)),
  closeWindow: () => fileAction("close", () => appWindow.close()),
  quit: () => fileAction("close", () => appWindow.close()),
};

async function loadPath(view: EditorView, path: string) {
  const text = await file.readFile(path);
  replaceDoc(view, text);
  engine.onDocReplaced();
  currentPath = path;
  autosaver.setPath(path);
  dirty = false;
  updateTitle();
  await file.setLastFile(path);
  rememberRecent(path);
  await offerRecovery(view, path, text);
}

async function openFile(view: EditorView) {
  if (!(await confirmDiscard(view, "opening another file"))) return;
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
    // 保存した文書の退避ファイルは要らない（名前を付けて保存したら、元の名前の分も消す）
    await autosaver.clear(currentPath);
    currentPath = path;
    autosaver.setPath(path);
    if (changedPath) await autosaver.clear(path);
    dirty = false;
    updateTitle();
    if (changedPath) await file.setLastFile(path);
    rememberRecent(path);
    log({ level: "info", text: `saved ${path}` });
    return true;
  } catch (e) {
    log({ level: "error", text: `save failed: ${e}` });
    return false;
  }
}

async function newFile(view: EditorView) {
  if (!(await confirmDiscard(view, "starting a new file"))) return;
  replaceDoc(view, DEFAULT_DOC);
  engine.onDocReplaced();
  currentPath = null;
  autosaver.setPath(null);
  await autosaver.clear(null);
  dirty = false;
  updateTitle();
  await file.setLastFile(null);
}

// ---- 起動 ----

const run = (fn: (v: EditorView) => unknown) => (v: EditorView) => {
  fn(v);
  return true;
};

// ---- ヘッダ（ステートとレーンの一覧） ----

const stateBar = new StateBar($("statebar"), {
  jump: (b) => {
    view.dispatch({ selection: { anchor: b.from }, effects: EditorView.scrollIntoView(b.from, { y: "start", yMargin: 40 }) });
    view.focus();
  },
  play: (b) => engine.play(b.id),
  mute: (l) => engine.toggleMute(l),
  solo: (l) => engine.toggleSolo(l),
  isMuted: (id) => engine.isMuted(id),
  subscribeMeters: (ids) => engine.setMeterSubscriptions(ids),
  evaluate: () => runEval("cursor"),
  start: () => runEval("all"),
  stop: () => engine.hush(),
});

const view = createEditor({
  parent: $("editor"),
  doc: DEFAULT_DOC,
  onUpdate: (u) => {
    stateBar.update(u.state);
    if (!u.docChanged) return;
    setDirty(true);
    autosaver.changed(u.state.doc.toString());
    engine.onUpdate(u);
  },
  extra: [
    knobExtension({ onChange: (id, value, gesture) => engine.setControl(id, value, gesture) }),
    inlineMeterExtension((ids) => engine.setMeterSubscriptions(ids, "inline")),
  ],
  keys: [
    { key: "Mod-Enter", run: run(() => runEval("cursor")) },
    { key: "Shift-Enter", run: run(() => runEval("line")) },
    { key: "Mod-Shift-Enter", run: run(() => runEval("all")) },
    { key: "Mod-.", run: run(() => engine.hush()), preventDefault: true },
    { key: "Mod-Shift-.", run: run(() => engine.panic()), preventDefault: true },
    { key: "Mod-l", run: run(() => commandLine.focus()), preventDefault: true },
    { key: "Mod-m", run: run(() => engine.toggleMute()), preventDefault: true },
    { key: "Mod-Shift-m", run: run(() => engine.toggleSolo()), preventDefault: true },
    // ⌘1〜⌘9：n 番目のステートへ（次の小節で）
    ...Array.from({ length: 9 }, (_, i) => ({
      key: `Mod-${i + 1}`,
      run: run((v) => {
        const b = playersOf(v.state)[i];
        if (b) engine.play(b.id);
      }),
      preventDefault: true,
    })),
    // メニューにも同じショートカットがある（どちらから来ても 1 回だけ）
    { key: "Mod-s", run: run(() => menuActions.save()), preventDefault: true },
    { key: "Mod-Shift-s", run: run(() => menuActions.saveAs()), preventDefault: true },
    { key: "Mod-o", run: run(() => menuActions.open()), preventDefault: true },
    { key: "Mod-n", run: run(() => menuActions.newFile()), preventDefault: true },
    { key: "Mod-=", run: run(() => changeFontSize(1)), preventDefault: true },
    // ⌘+ も拡大（US 配列では ⌘⇧=、JIS 配列では ⌘⇧;）
    { key: "Mod-+", run: run(() => changeFontSize(1)), preventDefault: true },
    { key: "Mod--", run: run(() => changeFontSize(-1)), preventDefault: true },
    { key: "Mod-0", run: run(() => resetFontSize()), preventDefault: true },
    // フルスクリーン：Mac は ⌃⌘F、それ以外は F11（Ctrl-Mod-f は Windows では Ctrl+F になり、検索とぶつかる）
    { key: IS_MAC ? "Ctrl-Mod-f" : "F11", run: run(() => toggleFullscreen()), preventDefault: true },
    {
      key: "Mod-Shift-f",
      run: run((v) =>
        togglePerformMode((on) => {
          log({ level: "info", text: on ? `Perform mode (${keyLabel("⌘⇧F")} to exit)` : "Left perform mode" });
          requestAnimationFrame(() => v.requestMeasure());
        }),
      ),
      preventDefault: true,
    },
  ],
});

// ---- 毎フレームの表示（L3 の時計：拍の点、遷移までの残り、beat の再生位置、本文中のメーター） ----

const frame = (t: number) => {
  const beat = engine.beatNow();
  stateBar.tick(beat);
  paintPlayheads(view.dom, engine.stepClocks, beat);
  paintMeters(view.dom, t);
  requestAnimationFrame(frame);
};
requestAnimationFrame(frame);
view.focus();
updateTitle();
stateBar.update(view.state);

const commandLine = setupCommandLine({
  input: $("cmd") as HTMLInputElement,
  result: $("cmd-result"),
  run: (text) => engine.command(text),
  back: () => view.focus(),
});
engine.start();

// 前回のファイルを開く
file
  .getLastFile()
  .then(async (p) => {
    if (!p) {
      // 無題の文書の書きかけが残っていれば復元を提案する
      await offerRecovery(view, null, DEFAULT_DOC);
      return;
    }
    try {
      await loadPath(view, p);
    } catch {
      log({ level: "info", text: `last file not found: ${p}` });
      await file.setLastFile(null);
      await offerRecovery(view, null, DEFAULT_DOC);
    }
  })
  .catch(() => {});

// 未保存で閉じようとしたら確認
appWindow.onCloseRequested(async (event) => {
  if (!(await confirmDiscard(view, "closing"))) event.preventDefault();
});

refreshMenu();
