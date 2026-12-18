import { type Diagnostic, forEachDiagnostic, setDiagnostics } from "@codemirror/lint";
import type { ViewUpdate } from "@codemirror/view";
import type { EditorView } from "@codemirror/view";
import {
  type BlockView,
  blocksInRange,
  blocksOf,
  clearBlocks,
  flashApplied,
  markEvaluated,
  setBlockStates,
  setBlocks,
} from "../blocks";
import { type ControlMarker, type ControlView, type Gesture, clearControls, setControls, setMarkers } from "../widgets/knob";
import { childBlockAt } from "../blocks";
import { type Json, LcpClient } from "./lcp-client";
import { DocVersions, type PositionEncoding, type Range } from "./positions";
import type { LogMessage } from "./types";

const PROTOCOL = "lcp/0.1";
const ANALYZE_DEBOUNCE = 150;
/** control/set の最大送信頻度（§8.2：60Hz） */
const CONTROL_INTERVAL = 1000 / 60;

export type EvalScope = "cursor" | "line" | "all";

export interface EngineStatus {
  connected: boolean;
  label: string;
}

export interface LcpEngineOptions {
  url: string;
  view: () => EditorView;
  path: () => string | null;
  log: (m: LogMessage) => void;
  onStatus: (s: EngineStatus) => void;
  flash: (view: EditorView, ranges: Range[]) => void;
}

/** 診断の source に付ける接頭辞。lint の診断として持ち、編集に合わせて位置が動くようにする */
const SRC_PARSE = "parse";
const SRC_EVAL = "eval:";

/**
 * lcp のエンジンとエディタをつなぐ（protocol.md の L1 ＋ ライブコマンド）。
 * エディタは言語を解析しない。ブロックの範囲・状態・診断はすべてエンジンの報告で描画する。
 */
export class LcpEngine {
  private client: LcpClient;
  private versions = new DocVersions();
  private encoding: PositionEncoding = "utf-8";
  private caps: Json = {};
  private sessionId: string | null = null;
  private engineName = "engine";
  private analyzeTimer: number | undefined;
  /** 最後に送った解析要求の版。これより古い応答は捨てる */
  private latestAnalyze = 0;
  /** 送信待ちのノブの値（間引き用） */
  private pendingControls = new Map<string, { value: number | string; gesture: Gesture }>();
  private controlTimer: number | undefined;
  private lastControlSend = 0;
  private solo: string | null = null;

  constructor(private readonly opts: LcpEngineOptions) {
    this.client = new LcpClient(opts.url, {
      onOpen: () => this.handshake(),
      onClose: () => {
        opts.onStatus({ connected: false, label: `${this.engineName}: 切断（再接続中…）` });
        opts.log({ level: "error", text: "エンジンとの接続が切れました。再接続します" });
      },
      onNotify: (m) => this.onNotify(m),
    });
  }

  start() {
    this.opts.onStatus({ connected: false, label: "engine: 接続中…" });
    this.client.start();
  }

  get connected() {
    return this.client.connected;
  }

  get commandsSupported() {
    return !!this.caps.commands;
  }

  // ---- 文書の変更 ----

  onUpdate(u: ViewUpdate) {
    if (!u.docChanged) return;
    this.versions.record(u.changes);
    this.scheduleAnalyze();
  }

  /** 別のファイルを開いた・新規作成した */
  onDocReplaced() {
    this.versions.reset();
    const view = this.opts.view();
    view.dispatch({ effects: [clearBlocks.of(null), clearControls.of(null)] });
    view.dispatch(setDiagnostics(view.state, []));
    this.scheduleAnalyze(0);
  }

  private scheduleAnalyze(delay = ANALYZE_DEBOUNCE) {
    clearTimeout(this.analyzeTimer);
    this.analyzeTimer = window.setTimeout(() => this.analyze(), delay);
  }

  private snapshot(): { text: string; version: number } {
    const text = this.opts.view().state.doc.toString();
    return { text, version: this.versions.remember(text) };
  }

  private async analyze() {
    if (!this.client.connected || !this.caps.analyze) return;
    const { text, version } = this.snapshot();
    this.latestAnalyze = version;
    let res: Json;
    try {
      res = await this.client.request({ type: "doc/analyze", docVersion: version, text, path: this.opts.path() });
    } catch {
      return;
    }
    if (!res.ok || res.docVersion < this.latestAnalyze) return;
    this.applyAnalysis(res);
  }

  private applyAnalysis(res: Json) {
    const view = this.opts.view();
    const v: number = res.docVersion;
    const blocks: BlockView[] = [];
    for (const b of res.blocks ?? []) {
      const r = this.versions.rangeToCurrent(b.range, v, this.encoding);
      if (!r) continue;
      blocks.push({ id: b.id, name: b.name ?? null, kind: b.kind, state: b.state, from: r.from, to: r.to, parent: b.parent ?? null });
    }
    const controls = this.convertControls(res.controls ?? [], v);
    const parse = this.convertDiagnostics(res.diagnostics ?? [], v, SRC_PARSE);
    const kept = this.currentDiagnostics((d) => d.source?.startsWith(SRC_EVAL) ?? false);
    view.dispatch({ effects: [setBlocks.of(blocks), setControls.of(controls)] });
    view.dispatch(setDiagnostics(view.state, [...parse, ...kept]));
  }

  private convertControls(list: Json[], v: number): ControlView[] {
    const out: ControlView[] = [];
    for (const c of list) {
      const r = this.versions.rangeToCurrent(c.range, v, this.encoding);
      const vr = this.versions.rangeToCurrent(c.valueRange, v, this.encoding);
      if (!r || !vr) continue;
      out.push({
        id: c.id,
        kind: c.kind === "beat" ? "beat" : "knob",
        label: c.label ?? c.id,
        min: c.min,
        max: c.max,
        curve: c.curve === "exp" ? "exp" : "lin",
        step: c.step ?? null,
        precision: c.precision ?? 3,
        from: r.from,
        to: r.to,
        vfrom: vr.from,
        vto: vr.to,
      });
    }
    return out;
  }

  private convertDiagnostics(list: Json[], v: number, source: string | ((d: Json) => string)): Diagnostic[] {
    const out: Diagnostic[] = [];
    const len = this.opts.view().state.doc.length;
    for (const d of list) {
      const dv = d.docVersion ?? v;
      const r = this.versions.rangeToCurrent(d.range, dv, this.encoding);
      if (!r) continue;
      const from = Math.min(r.from, len);
      const to = Math.min(Math.max(r.to, from), len);
      const severity = d.severity === "warning" ? "warning" : d.severity === "info" ? "info" : "error";
      const count = d.count > 1 ? `（×${d.count}）` : "";
      out.push({ from, to, severity, message: d.message + count, source: typeof source === "string" ? source : source(d) });
    }
    return out;
  }

  private currentDiagnostics(keep: (d: Diagnostic) => boolean): Diagnostic[] {
    const out: Diagnostic[] = [];
    forEachDiagnostic(this.opts.view().state, (d, from, to) => {
      if (keep(d)) out.push({ ...d, from, to });
    });
    return out;
  }

  // ---- 接続 ----

  private async handshake() {
    let res: Json;
    try {
      res = await this.client.request({
        type: "hello",
        protocol: PROTOCOL,
        client: { name: "lceditor", version: "0.1.0" },
        positionEncodings: ["utf-8", "utf-16"],
      });
    } catch (e) {
      this.opts.log({ level: "error", text: `ハンドシェイクに失敗しました: ${e}` });
      return;
    }
    if (!res.ok) {
      this.opts.log({ level: "error", text: `エンジンに接続できません: ${res.error?.message}` });
      this.opts.onStatus({ connected: false, label: "engine: 非対応" });
      return;
    }
    this.encoding = res.positionEncoding === "utf-16" ? "utf-16" : "utf-8";
    this.caps = res.capabilities ?? {};
    this.engineName = `${res.engine?.name ?? "engine"} ${res.engine?.version ?? ""}`.trim();
    const sid = res.session?.id ?? null;
    if (this.sessionId && sid !== this.sessionId) {
      // §13.3：自動では再評価しない
      this.opts.log({ level: "error", text: "エンジンが再起動しました。⌘⇧↵ で全体を評価し直してください" });
      const view = this.opts.view();
      view.dispatch({ effects: [clearBlocks.of(null), clearControls.of(null)] });
      this.solo = null;
    }
    this.sessionId = sid;
    this.opts.onStatus({ connected: true, label: this.engineName });
    this.opts.log({ level: "info", text: `${this.engineName} に接続しました` });
    this.scheduleAnalyze(0);
  }

  // ---- 評価 ----

  async evaluate(scope: EvalScope) {
    if (!this.client.connected) {
      this.opts.log({ level: "error", text: "エンジンに接続していません" });
      return;
    }
    const view = this.opts.view();
    const state = view.state;
    const { text, version } = this.snapshot();
    const sel = state.selection.main;

    let target: Json;
    let local: BlockView[];
    if (scope === "all") {
      target = { all: true };
      local = blocksOf(state);
    } else {
      const r = scope === "line" && sel.empty ? state.doc.lineAt(sel.head) : { from: sel.from, to: sel.to };
      target = {
        range: {
          from: this.versions.toEngine(text, r.from, this.encoding),
          to: this.versions.toEngine(text, r.to, this.encoding),
        },
      };
      local = blocksInRange(state, r.from, r.to);
    }

    // 評価する本文（成功したら「変更あり」の基準にする）
    const bodies: Record<string, string> = {};
    for (const b of local) bodies[b.id] = state.sliceDoc(b.from, b.to);
    this.opts.flash(view, local.map((b) => ({ from: b.from, to: b.to })));

    let res: Json;
    try {
      res = await this.client.request({ type: "eval", docVersion: version, text, target, path: this.opts.path() });
    } catch (e) {
      this.opts.log({ level: "error", text: `評価に失敗しました: ${e}` });
      return;
    }

    const evalDiags = this.convertDiagnostics(res.diagnostics ?? [], version, (d) => SRC_EVAL + (d.blockId ?? ""));
    if (res.ok) {
      const ids: string[] = (res.scheduled ?? []).map((s: Json) => s.blockId);
      const evaluated: Record<string, string> = {};
      for (const id of ids) if (id in bodies) evaluated[id] = bodies[id];
      // 評価した版のコントロールの ID を、範囲の目印として持つ（§8.3）
      const markers: ControlMarker[] = this.convertControls(res.controls ?? [], version).map((c) => ({
        id: c.id,
        value: c.kind === "beat" ? view.state.sliceDoc(c.vfrom, c.vto) : Number(view.state.sliceDoc(c.vfrom, c.vto)),
        from: c.from,
        to: c.to,
      }));
      const within = local.filter((b) => ids.includes(b.id)).map((b) => ({ from: b.from, to: b.to }));
      view.dispatch({ effects: [markEvaluated.of(evaluated), setMarkers.of({ within, add: markers })] });
      // 評価したブロックの古い評価エラーを消す
      const kept = this.currentDiagnostics((d) => !(d.source?.startsWith(SRC_EVAL) && ids.includes(d.source.slice(SRC_EVAL.length))));
      view.dispatch(setDiagnostics(view.state, [...kept, ...evalDiags]));
      const names = ids.join(", ");
      this.opts.log({ level: "info", text: `評価: ${names}` });
    } else {
      const kept = this.currentDiagnostics((d) => !d.source?.startsWith(SRC_EVAL));
      view.dispatch(setDiagnostics(view.state, [...kept, ...evalDiags]));
      this.opts.log({ level: "error", text: res.error?.message ?? "評価に失敗しました" });
      for (const d of res.diagnostics ?? []) {
        if (d.source !== "parse") this.opts.log({ level: "error", text: `  ${d.blockId ? d.blockId + ": " : ""}${d.message}` });
      }
    }
    this.scheduleAnalyze(0);
  }

  // ---- 再生の操作 ----

  async command(text: string): Promise<boolean> {
    if (!this.client.connected) {
      this.opts.log({ level: "error", text: "エンジンに接続していません" });
      return false;
    }
    if (!this.caps.commands) {
      this.opts.log({ level: "error", text: "このエンジンはライブコマンドに対応していません" });
      return false;
    }
    try {
      const res = await this.client.request({ type: "command/exec", text });
      if (res.ok) {
        this.opts.log({ level: "info", text: `› ${text}  —  ${res.message ?? "ok"}` });
        return true;
      }
      this.opts.log({ level: "error", text: `› ${text}  —  ${res.error?.message ?? "failed"}` });
    } catch (e) {
      this.opts.log({ level: "error", text: `› ${text}  —  ${e}` });
    }
    return false;
  }

  hush() {
    this.client.request({ type: "transport/hush" }).catch(() => {});
  }

  panic() {
    this.client.request({ type: "transport/panic" }).catch(() => {});
  }

  /** ノブの値を送る（§8.2）。60Hz に間引き、ドラッグの開始と終了はすぐ送る */
  setControl(id: string, value: number | string, gesture: Gesture) {
    if (!this.client.connected || !this.caps.controls) return;
    const prev = this.pendingControls.get(id);
    // 間引いても begin / end は失わない
    const g: Gesture = gesture === "change" && prev && prev.gesture !== "change" ? prev.gesture : gesture;
    this.pendingControls.set(id, { value, gesture: g });
    const wait = CONTROL_INTERVAL - (performance.now() - this.lastControlSend);
    if (gesture !== "change" || wait <= 0) this.flushControls();
    else if (this.controlTimer === undefined) this.controlTimer = window.setTimeout(() => this.flushControls(), wait);
  }

  private flushControls() {
    clearTimeout(this.controlTimer);
    this.controlTimer = undefined;
    for (const [id, { value, gesture }] of this.pendingControls) {
      this.client.notify({ type: "control/set", id, value, gesture });
    }
    this.pendingControls.clear();
    this.lastControlSend = performance.now();
  }

  // ---- ミュートとソロ（§7。Stater ではレーン単位） ----

  private laneAtCursor(): BlockView | null {
    const view = this.opts.view();
    const lane = childBlockAt(view.state, view.state.selection.main.head);
    if (!lane) this.opts.log({ level: "error", text: "ミュートとソロはレーンの中で使います" });
    return lane;
  }

  async toggleMute() {
    if (!this.client.connected || !this.caps.mute) return;
    const lane = this.laneAtCursor();
    if (!lane) return;
    // ソロで聞こえないだけのレーンは、ミュートとしては扱わない
    const muted = lane.state === "muted" && this.solo === null;
    const res = await this.client.request({ type: "block/mute", blockId: lane.id, muted: !muted }).catch((e) => ({ ok: false, error: { message: String(e) } }));
    if (!res.ok) this.opts.log({ level: "error", text: res.error?.message ?? "ミュートできません" });
  }

  async toggleSolo() {
    if (!this.client.connected || !this.caps.mute) return;
    const lane = this.laneAtCursor();
    if (!lane) return;
    const next = this.solo === lane.id ? null : lane.id;
    const res = await this.client.request({ type: "block/solo", blockId: next }).catch((e) => ({ ok: false, error: { message: String(e) } }));
    if (!res.ok) this.opts.log({ level: "error", text: res.error?.message ?? "ソロにできません" });
    else this.opts.log({ level: "info", text: next ? `ソロ: ${next}` : "ソロ解除" });
  }

  // ---- 通知 ----

  private onNotify(m: Json) {
    const view = this.opts.view();
    switch (m.type) {
      case "block/state": {
        const states: Record<string, BlockView["state"]> = {};
        for (const b of m.blocks ?? []) states[b.id] = b.state;
        if ("solo" in m) this.solo = m.solo ?? null;
        view.dispatch({ effects: setBlockStates.of(states) });
        break;
      }
      case "eval/applied":
        flashApplied(view, m.blockIds ?? []);
        break;
      case "log": {
        const level = m.level === "error" || m.level === "warning" ? "error" : "info";
        this.opts.log({ level, text: m.message });
        break;
      }
      case "diagnostics/runtime": {
        const add = this.convertDiagnostics(m.diagnostics ?? [], 0, (d) => SRC_EVAL + (d.blockId ?? ""));
        const kept = this.currentDiagnostics(() => true);
        view.dispatch(setDiagnostics(view.state, [...kept, ...add]));
        break;
      }
    }
  }
}
