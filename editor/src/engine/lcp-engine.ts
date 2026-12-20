import { type Diagnostic, forEachDiagnostic, setDiagnostics } from "@codemirror/lint";
import type { ViewUpdate } from "@codemirror/view";
import type { EditorView } from "@codemirror/view";
import {
  type BlockView,
  blockSignature,
  blocksField,
  blocksInRange,
  blocksOf,
  clearBlocks,
  flashApplied,
  markEvaluated,
  setBlockStates,
  setBlocks,
} from "../blocks";
import { type ControlMarker, type ControlView, type Gesture, clearControls, setControls, setMarkers } from "../widgets/knob";
import { childBlockAt, sessionInfoField, setSessionInfo } from "../blocks";
import { EngineClock } from "./clock";
import { type InlineMeter, setInlineMeters } from "../widgets/meter";
import { type Json, LcpClient } from "./lcp-client";
import { DocVersions, type PositionEncoding, type Range } from "./positions";
import type { LogMessage } from "./types";
import { keyLabel } from "../keys";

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
  /** レベルメーターの値（§11.3 の level：[rms_l, peak_l, rms_r, peak_r]） */
  onMeter?: (meterId: string, data: Float32Array) => void;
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
  /** ミュート中のレーン（エンジンにも同じ状態がある。表示とトグルの判定用） */
  private mutedIds = new Set<string>();
  /** エンジンの時計（§10） */
  readonly clock = new EngineClock();
  /** `beat(...)` のステップの位置（ID → ステップ 0 の拍、1 ステップの拍数、ステップ数） */
  stepClocks = new Map<string, { originBeat: number; stepBeats: number; length: number }>();
  private pingTimer: number | undefined;
  /** メーターの購読：meterId → streamId と、その逆引き */
  private meterStreams = new Map<string, number>();
  private streamMeters = new Map<number, string>();
  /** 購読したいメーター（接続し直したら購読し直す） */
  private wantedMeters: string[] = [];
  private wantedBy = new Map<string, string[]>();

  constructor(private readonly opts: LcpEngineOptions) {
    this.client = new LcpClient(opts.url, {
      onOpen: () => this.handshake(),
      onBinary: (buf) => this.onFrame(buf),
      onClose: () => {
        clearInterval(this.pingTimer);
        this.clock.reset();
        this.stepClocks.clear();
        opts.onStatus({ connected: false, label: `${this.engineName}: disconnected (reconnecting…)` });
        opts.log({ level: "error", text: "Lost connection to the engine. Reconnecting…" });
      },
      onNotify: (m) => this.onNotify(m),
    });
  }

  start() {
    this.opts.onStatus({ connected: false, label: "engine: connecting…" });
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
    // エンジンに、前の文書で評価した定義（entry やステート）を忘れさせる。
    // 忘れないと、停止中に全体を評価したとき、前の文書の entry から鳴り始めることがある
    if (this.client.connected) this.client.request({ type: "doc/open" }).catch(() => {});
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
      blocks.push({ id: b.id, name: b.name ?? null, kind: b.kind, state: b.state, from: r.from, to: r.to, parent: b.parent ?? null, mixer: !!b.mixer, uses: b.uses ?? [] });
    }
    const controls = this.convertControls(res.controls ?? [], v);
    const meters: InlineMeter[] = [];
    for (const m of res.meters ?? []) {
      if (m.placement !== "replace" || !m.range || !["level", "scope", "spectrum", "keys"].includes(m.kind)) continue;
      const r = this.versions.rangeToCurrent(m.range, v, this.encoding);
      if (r) meters.push({ id: m.id, kind: m.kind, from: r.from, to: r.to });
    }
    const parse = this.convertDiagnostics(res.diagnostics ?? [], v, SRC_PARSE);
    const kept = this.currentDiagnostics((d) => d.source?.startsWith(SRC_EVAL) ?? false);
    view.dispatch({ effects: [setBlocks.of(blocks), setControls.of(controls), setInlineMeters.of(meters)] });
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
      const count = d.count > 1 ? ` (×${d.count})` : "";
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
      this.opts.log({ level: "error", text: `Handshake failed: ${e}` });
      return;
    }
    if (!res.ok) {
      this.opts.log({ level: "error", text: `Cannot connect to the engine: ${res.error?.message}` });
      this.opts.onStatus({ connected: false, label: "engine: unsupported" });
      return;
    }
    this.encoding = res.positionEncoding === "utf-16" ? "utf-16" : "utf-8";
    this.caps = res.capabilities ?? {};
    this.engineName = `${res.engine?.name ?? "engine"} ${res.engine?.version ?? ""}`.trim();
    const sid = res.session?.id ?? null;
    if (this.sessionId && sid !== this.sessionId) {
      // §13.3：自動では再評価しない
      this.opts.log({ level: "error", text: `The engine restarted. Press ${keyLabel("⌘⇧↵")} to evaluate everything again` });
      const view = this.opts.view();
      view.dispatch({ effects: [clearBlocks.of(null), clearControls.of(null)] });
      this.solo = null;
      this.mutedIds.clear();
    }
    this.sessionId = sid;
    this.startClockSync();
    this.meterStreams.clear();
    this.streamMeters.clear();
    void this.syncMeters();
    const labels = this.caps.blockLabels;
    if (labels?.player && labels?.child) {
      this.opts.view().dispatch({ effects: setSessionInfo.of({ labels: { player: labels.player, child: labels.child } }) });
    }
    this.opts.onStatus({ connected: true, label: this.engineName });
    this.opts.log({ level: "info", text: `Connected to ${this.engineName}` });
    this.scheduleAnalyze(0);
  }

  // ---- 評価 ----

  async evaluate(scope: EvalScope) {
    if (!this.client.connected) {
      this.opts.log({ level: "error", text: "Not connected to the engine" });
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
    const all = state.field(blocksField).blocks;
    for (const b of all) if (b.parent === null) bodies[b.id] = blockSignature(state, b, all);
    this.opts.flash(view, local.map((b) => ({ from: b.from, to: b.to })));

    let res: Json;
    try {
      res = await this.client.request({ type: "eval", docVersion: version, text, target, path: this.opts.path() });
    } catch (e) {
      this.opts.log({ level: "error", text: `Evaluation failed: ${e}` });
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
      this.opts.log({ level: "info", text: `Evaluated: ${names}` });
    } else {
      const kept = this.currentDiagnostics((d) => !d.source?.startsWith(SRC_EVAL));
      view.dispatch(setDiagnostics(view.state, [...kept, ...evalDiags]));
      this.opts.log({ level: "error", text: res.error?.message ?? "Evaluation failed" });
      for (const d of res.diagnostics ?? []) {
        if (d.source !== "parse") this.opts.log({ level: "error", text: `  ${d.blockId ? d.blockId + ": " : ""}${d.message}` });
      }
    }
    this.scheduleAnalyze(0);
  }

  // ---- 再生の操作 ----

  async command(text: string): Promise<boolean> {
    if (!this.client.connected) {
      this.opts.log({ level: "error", text: "Not connected to the engine" });
      return false;
    }
    if (!this.caps.commands) {
      this.opts.log({ level: "error", text: "This engine does not support live commands" });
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

  // ---- 時計（§10.2：接続直後に 5 回、以後 5 秒ごとに ping） ----

  private startClockSync() {
    clearInterval(this.pingTimer);
    this.clock.reset();
    const ping = async () => {
      if (!this.client.connected) return;
      const t0 = performance.now() / 1000;
      const res: Json | null = await this.client.request({ type: "ping", t0 }).catch(() => null);
      const t1 = performance.now() / 1000;
      if (res?.ok && typeof res.engineTime === "number") this.clock.addPing(t0, t1, res.engineTime);
    };
    void (async () => {
      for (let i = 0; i < 5; i++) {
        await ping();
        await new Promise((r) => setTimeout(r, 100));
      }
    })();
    this.pingTimer = window.setInterval(ping, 5000);
  }

  /** 今の通算拍（再生中で、時計が合っているとき） */
  beatNow(): number | null {
    return this.clock.beatAt(performance.now() / 1000);
  }

  // ---- メーター（§11。画面に出ているものだけ購読する） ----

  /** 購読したいメーター。`source` ごとに持ち、合わせたものを購読する（ヘッダと本文） */
  setMeterSubscriptions(ids: string[], source = "header") {
    this.wantedBy.set(source, ids);
    this.wantedMeters = [...new Set([...this.wantedBy.values()].flat())];
    void this.syncMeters();
  }

  private async syncMeters() {
    if (!this.client.connected || !(this.caps.meters ?? []).includes("level")) return;
    const want = new Set(this.wantedMeters);
    const drop = [...this.meterStreams].filter(([m]) => !want.has(m));
    if (drop.length) {
      for (const [m, s] of drop) {
        this.meterStreams.delete(m);
        this.streamMeters.delete(s);
      }
      this.client.notify({ type: "stream/unsubscribe", streamIds: drop.map(([, s]) => s) });
    }
    const add = [...want].filter((m) => !this.meterStreams.has(m));
    if (!add.length) return;
    for (const m of add) this.meterStreams.set(m, -1); // 応答待ち（二重に購読しない）
    const res: Json = await this.client.request({ type: "stream/subscribe", meterIds: add, rate: 30 }).catch(() => ({ ok: false }));
    for (const s of res.ok ? (res.streams ?? []) : []) {
      if (this.wantedMeters.includes(s.meterId)) {
        this.meterStreams.set(s.meterId, s.streamId);
        this.streamMeters.set(s.streamId, s.meterId);
      } else {
        this.client.notify({ type: "stream/unsubscribe", streamIds: [s.streamId] });
      }
    }
    for (const m of add) if (this.meterStreams.get(m) === -1) this.meterStreams.delete(m);
  }

  private onFrame(buf: ArrayBuffer) {
    if (buf.byteLength < 16) return;
    const dv = new DataView(buf);
    if (dv.getUint8(0) !== 1) return;
    const meter = this.streamMeters.get(dv.getUint16(2, true));
    const n = dv.getUint32(12, true);
    if (!meter || buf.byteLength < 16 + n * 4) return;
    const data = new Float32Array(n);
    for (let i = 0; i < n; i++) data[i] = dv.getFloat32(16 + i * 4, true);
    this.opts.onMeter?.(meter, data);
  }

  // ---- 再生（block/play。Stater ではステートへ次の小節で切り替える） ----

  get canPlay(): boolean {
    return this.client.connected && !!this.caps.play;
  }

  async play(blockId: string) {
    if (!this.canPlay) return;
    const res: Json = await this.client.request({ type: "block/play", blockId }).catch((e) => ({ ok: false, error: { message: String(e) } }));
    if (!res.ok) this.opts.log({ level: "error", text: res.error?.message ?? `Cannot play ${blockId}` });
    else if (res.message) this.opts.log({ level: "info", text: res.message });
  }

  // ---- ミュートとソロ（§7。Stater ではレーン単位） ----

  private laneAtCursor(): BlockView | null {
    const view = this.opts.view();
    const pos = view.state.selection.main.head;
    // レーン（子ブロック）か、バス（トップレベルのトラック）
    const lane = childBlockAt(view.state, pos) ?? blocksOf(view.state).find((b) => b.mixer && b.from <= pos && pos <= b.to) ?? null;
    if (!lane) this.opts.log({ level: "error", text: "Put the cursor in a lane to mute or solo it (buses can be muted too)" });
    return lane;
  }

  async toggleMute(lane: BlockView | null = this.laneAtCursor()) {
    if (!this.client.connected || !this.caps.mute || !lane) return;
    // ソロで聞こえないだけのレーンは、ミュートとしては扱わない
    const muted = this.mutedIds.has(lane.id);
    const res = await this.client.request({ type: "block/mute", blockId: lane.id, muted: !muted }).catch((e) => ({ ok: false, error: { message: String(e) } }));
    if (!res.ok) this.opts.log({ level: "error", text: res.error?.message ?? "Cannot mute" });
    else if (muted) this.mutedIds.delete(lane.id);
    else this.mutedIds.add(lane.id);
  }

  /** ミュート中（ソロで聞こえないだけのものは含まない）の子ブロック */
  isMuted(id: string): boolean {
    return this.mutedIds.has(id);
  }

  async toggleSolo(lane: BlockView | null = this.laneAtCursor()) {
    if (!this.client.connected || !this.caps.mute || !lane) return;
    const next = this.solo === lane.id ? null : lane.id;
    const res = await this.client.request({ type: "block/solo", blockId: next }).catch((e) => ({ ok: false, error: { message: String(e) } }));
    if (!res.ok) this.opts.log({ level: "error", text: res.error?.message ?? "Cannot solo" });
    else this.opts.log({ level: "info", text: next ? `Solo: ${next}` : "Solo off" });
  }

  // ---- 通知 ----

  private onNotify(m: Json) {
    const view = this.opts.view();
    switch (m.type) {
      case "block/state": {
        const states: Record<string, BlockView["state"]> = {};
        for (const b of m.blocks ?? []) states[b.id] = b.state;
        if ("solo" in m) this.solo = m.solo ?? null;
        // ステートが切り替わるとエンジンがレーンのソロ・ミュートを外すので、それに合わせる
        if (Array.isArray(m.muted)) this.mutedIds = new Set(m.muted);
        view.dispatch({
          effects: [setBlockStates.of(states), setSessionInfo.of({ solo: this.solo, next: m.next ?? null })],
        });
        break;
      }
      case "transport": {
        const playing = m.playing && m.state !== undefined;
        this.clock.setAnchor(playing && typeof m.engineTime === "number" ? { engineTime: m.engineTime, beat: m.beat ?? 0, tempo: m.tempo ?? 120 } : null);
        this.stepClocks = new Map(playing ? (m.steps ?? []).map((s: Json) => [s.id, s]) : []);
        const position = playing
          ? {
              state: m.state,
              loopCount: m.loopCount ?? 0,
              bar: m.bar ?? 0,
              loopBars: m.loopBars ?? 1,
              tempo: m.tempo ?? 0,
              barStartBeat: m.barStartBeat ?? m.beat ?? 0,
              beatsPerBar: m.beatsPerBar ?? 4,
            }
          : null;
        // 毎秒の時計合わせでは中身が変わらないので、変わったときだけ流す
        const cur = view.state.field(sessionInfoField).position;
        if (JSON.stringify(cur) !== JSON.stringify(position)) view.dispatch({ effects: setSessionInfo.of({ position }) });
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
