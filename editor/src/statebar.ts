import type { EditorState } from "@codemirror/state";
import { keyLabel } from "./keys";
import { type BarPos, beatInBar, remainingLabel } from "./position";
import { type BlockView, blocksField, childrenOf, isEvaluated, playersOf, sessionInfoField, topTracksOf } from "./blocks";

/**
 * ヘッダ：ステート（再生用のトップレベルのブロック）の一覧と、再生中のステートのレーン（子ブロック）の一覧。
 * 中身はすべてエンジンの報告（blocks / block/state）から作る。エディタは言語を解析しない。
 */
export interface StateBarActions {
  /** カーソルをブロックへ移す */
  jump(b: BlockView): void;
  /** ブロックを鳴らす（block/play） */
  play(b: BlockView): void;
  mute(lane: BlockView): void;
  solo(lane: BlockView): void;
  isMuted(id: string): boolean;
  /** 表示中のトラックのメーターを購読する */
  subscribeMeters(ids: string[]): void;
  /** ヘッダのボタン：カーソルのブロックを評価（⌘↵）、全体を評価して再生（⌘⇧↵）、止める（⌘.） */
  evaluate(): void;
  start(): void;
  stop(): void;
}

/** ヘッダのボタン。押してもエディタからフォーカスを奪わない（カーソル位置で評価するため） */
function headerButton(cls: string, icon: string, label: string, keys: string, title: string, onClick: () => void) {
  const b = document.createElement("button");
  b.className = `sb-btn ${cls}`;
  b.title = title;
  const i = document.createElement("span");
  i.className = "sb-btn-icon";
  i.textContent = icon;
  const l = document.createElement("span");
  l.className = "sb-btn-label";
  l.textContent = label;
  const k = document.createElement("kbd");
  k.textContent = keys;
  b.append(i, l, k);
  b.addEventListener("mousedown", (e) => e.preventDefault());
  b.addEventListener("click", onClick);
  return b;
}

/** メーターの表示：dBFS の範囲 */
const METER_FLOOR_DB = -48;

function toMeterFraction(amp: number): number {
  if (amp <= 0) return 0;
  const db = 20 * Math.log10(amp);
  return Math.max(0, Math.min(1, (db - METER_FLOOR_DB) / -METER_FLOOR_DB));
}

/** トラック 1 本のメーター。ピークは保持して少しずつ下げる */
class TrackMeter {
  readonly el: HTMLElement;
  private rms: HTMLElement;
  private peak: HTMLElement;
  private peakValue = 0;
  private peakAt = 0;

  constructor(extraClass = "") {
    this.el = document.createElement("span");
    this.el.className = `sb-meter ${extraClass}`.trim();
    this.rms = document.createElement("span");
    this.rms.className = "sb-meter-rms";
    this.peak = document.createElement("span");
    this.peak.className = "sb-meter-peak";
    this.el.append(this.rms, this.peak);
  }

  set(data: Float32Array) {
    const rms = Math.max(data[0] ?? 0, data[2] ?? 0);
    const peak = Math.max(data[1] ?? 0, data[3] ?? 0);
    const now = performance.now();
    // ピークホールド：0.8 秒保持してから、1 秒で 24dB ほど下げる
    const held = this.peakValue * (now - this.peakAt > 800 ? Math.pow(10, -24 / 20 / 30) : 1);
    if (peak >= held) {
      this.peakValue = peak;
      this.peakAt = now;
    } else {
      this.peakValue = held;
    }
    this.rms.style.width = `${toMeterFraction(rms) * 100}%`;
    this.peak.style.left = `${toMeterFraction(this.peakValue) * 100}%`;
    this.el.classList.toggle("clip", peak >= 0.999);
  }
}

export class StateBar {
  private lastKey = "";
  private meters = new Map<string, TrackMeter>();

  /** 左端の eval と、右端のスタート・ストップ（作り直さない） */
  private readonly rows: HTMLElement;
  private readonly startBtn: HTMLButtonElement;
  private readonly stopBtn: HTMLButtonElement;

  constructor(
    el: HTMLElement,
    private readonly actions: StateBarActions,
  ) {
    const evalBtn = headerButton("sb-eval", "↵", "Eval", keyLabel("⌘↵"), `Evaluate the block at the cursor (${keyLabel("⌘↵")})`, () => actions.evaluate());
    this.rows = document.createElement("div");
    this.rows.className = "sb-rows";
    // スタートとストップは eval から離して右端に置く（うっかり押さないように）
    const transport = document.createElement("div");
    transport.className = "sb-transport";
    this.startBtn = headerButton("sb-start", "▶", "Start", keyLabel("⌘⇧↵"), `Evaluate everything and play (${keyLabel("⌘⇧↵")})`, () => actions.start());
    this.stopBtn = headerButton("sb-stop", "■", "Stop", keyLabel("⌘."), `Stop everything (${keyLabel("⌘.")})`, () => actions.stop());
    transport.append(this.startBtn, this.stopBtn);
    el.replaceChildren(evalBtn, this.rows, transport);
  }

  /** 毎フレーム動かす部分（拍の点、遷移までの残り） */
  private live: { dots?: HTMLElement; next?: { el: HTMLElement; label: string; atBeat: number }; pos?: BarPos | null; lastBeat: number; lastText?: string } = { lastBeat: -1 };

  /** 毎フレーム呼ぶ。`beatNow` はエンジンの時計で合わせた今の通算拍（合っていなければ null） */
  tick(beatNow: number | null) {
    const pos = this.live.pos ?? null;
    const b = beatInBar(pos, beatNow) ?? -1;
    if (this.live.dots && b !== this.live.lastBeat) {
      this.live.lastBeat = b;
      [...this.live.dots.children].forEach((d, i) => d.classList.toggle("on", i === b));
    }
    const n = this.live.next;
    if (n) {
      const text = n.label + remainingLabel(n.atBeat, pos, beatNow);
      if (text !== this.live.lastText) {
        this.live.lastText = text;
        n.el.textContent = text;
      }
    }
  }

  update(state: EditorState) {
    const info = state.field(sessionInfoField);
    const v = state.field(blocksField);
    const players = playersOf(state);
    const live = players.filter((b) => b.state === "live");
    const lanes = live.flatMap((p) => childrenOf(state, p.id).map((l) => ({ l, p })));
    // バスもミキサーのトラックとしてレーンの後ろに並べる
    const buses = topTracksOf(state);
    // 変化がなければ DOM を作り直さない（入力のたびに呼ばれる）
    const key = JSON.stringify([
      info,
      players.map((b) => [b.id, b.name, b.state, v.modified.has(b.id), isEvaluated(state, b.id)]),
      lanes.map(({ l }) => [l.id, l.name, l.state, this.actions.isMuted(l.id)]),
      buses.map((b) => [b.id, b.name, b.state, this.actions.isMuted(b.id)]),
    ]);
    if (key === this.lastKey) return;
    this.lastKey = key;
    this.live = { lastBeat: -1, pos: info.position };

    const row = (label: string) => {
      const r = document.createElement("div");
      r.className = "sb-row";
      const h = document.createElement("span");
      h.className = "sb-label";
      h.textContent = label.toUpperCase();
      r.appendChild(h);
      return r;
    };

    // 1 行目：ステート
    const top = row(info.labels.player);
    players.forEach((b, i) => {
      const chip = document.createElement("button");
      chip.className = `sb-chip sb-${b.state}`;
      if (v.modified.has(b.id)) chip.classList.add("sb-modified");
      if (!isEvaluated(state, b.id)) chip.classList.add("sb-unevaluated");
      if (info.next?.blockId === b.id) chip.classList.add("sb-next");
      chip.textContent = b.name ?? b.id;
      const key = i < 9 ? keyLabel(`⌘${i + 1}`) : "";
      chip.title =
        `${b.id}${v.modified.has(b.id) ? " (changed since last eval)" : ""}${isEvaluated(state, b.id) ? "" : " (not evaluated)"}\n` +
        `Click: jump to it / ${keyLabel("⌘+click")}${key ? ` or ${key}` : ""}: switch to this state at the next bar`;
      chip.addEventListener("click", (e) => (e.metaKey || e.ctrlKey ? this.actions.play(b) : this.actions.jump(b)));
      top.appendChild(chip);
    });
    if (!players.length) top.appendChild(note("(none)"));
    const pos = info.position;
    if (info.next) {
      const target = players.find((b) => b.id === info.next!.blockId);
      const label = info.next.blockId === null ? "→ silence" : `→ ${target?.name ?? info.next.blockId}`;
      const n = note(label + remainingLabel(info.next.atBeat, pos, null));
      n.classList.add("sb-next-label");
      this.live.next = { el: n, label, atBeat: info.next.atBeat };
      n.title = `Scheduled transition (expected at beat ${info.next.atBeat.toFixed(1)})`;
      top.appendChild(n);
    }

    // 右端：テンポ、ループ内の小節、loop_count、全体のメーター
    const right = document.createElement("span");
    right.className = "sb-position";
    const field = (label: string, value: string, title: string, cls = "") => {
      const f = document.createElement("span");
      f.className = `sb-field ${cls}`.trim();
      f.title = title;
      const l = document.createElement("span");
      l.className = "sb-pos-label";
      l.textContent = label;
      const v = document.createElement("span");
      v.className = "sb-pos-value";
      v.textContent = value;
      f.append(l, v);
      right.appendChild(f);
    };
    field("♩", pos ? formatTempo(pos.tempo) : "–", "Tempo (BPM)");
    field("bar", pos ? `${pos.bar + 1}/${pos.loopBars}` : "–", "Bar in the loop / bars per loop (loop_bars)", "sb-bar");
    // 拍の点（エンジンの時計に合わせて、毎フレーム tick で動かす）
    const dots = document.createElement("span");
    dots.className = "sb-beats";
    dots.title = "Beat in the bar";
    for (let i = 0; i < (pos?.beatsPerBar ?? 4); i++) dots.appendChild(document.createElement("i"));
    right.appendChild(dots);
    this.live.dots = dots;
    this.live.lastBeat = -1;
    field("loop_count", pos ? String(pos.loopCount) : "–", `${pos?.state ?? ""}: loops completed (loop_count)`);
    const master = this.meters.get("master") ?? new TrackMeter("sb-meter-master");
    master.el.title = "Master output";
    right.appendChild(master.el);
    top.appendChild(right);

    // 2 行目：ミキサーのトラック。再生中のステートのレーン（クロスフェード中などで複数あれば、ステート名を添える）と、バス
    const bottom = row(info.labels.child);
    const meters = new Map<string, TrackMeter>([["master", master]]);
    const track = (b: BlockView, label: string, soloable: boolean, kindClass: string) => {
      const chip = document.createElement("span");
      chip.className = `sb-chip sb-lane ${kindClass} sb-${b.state}`;
      const name = document.createElement("button");
      name.className = "sb-lane-name";
      name.textContent = label;
      name.title = `${b.id}\nClick: jump to it`;
      name.addEventListener("click", () => this.actions.jump(b));
      const meter = this.meters.get(b.id) ?? new TrackMeter();
      meters.set(b.id, meter);
      const m = document.createElement("button");
      m.className = "sb-toggle";
      m.textContent = "M";
      m.title = `Mute (${keyLabel("⌘M")})`;
      m.classList.toggle("on", this.actions.isMuted(b.id));
      m.addEventListener("click", () => this.actions.mute(b));
      chip.append(name, meter.el, m);
      if (soloable) {
        const s = document.createElement("button");
        s.className = "sb-toggle";
        s.textContent = "S";
        s.title = `Solo (${keyLabel("⌘⇧M")})`;
        s.classList.toggle("on", info.solo === b.id);
        s.addEventListener("click", () => this.actions.solo(b));
        chip.appendChild(s);
      }
      bottom.appendChild(chip);
    };
    for (const { l, p } of lanes) track(l, live.length > 1 ? `${p.name}.${l.name}` : (l.name ?? l.id), true, "");
    if (!lanes.length) bottom.appendChild(note(live.length ? "(none)" : "stopped"));
    if (buses.length) {
      const sep = document.createElement("span");
      sep.className = "sb-sep";
      sep.textContent = "BUS";
      bottom.appendChild(sep);
      for (const b of buses) track(b, b.name ?? b.id, false, "sb-bus");
    }
    this.meters = meters;
    this.actions.subscribeMeters([...meters.keys()]);

    this.rows.replaceChildren(top, bottom);
    const playing = !!info.position;
    this.startBtn.classList.toggle("on", playing);
    this.stopBtn.classList.toggle("on", playing);
  }

  /** エンジンからのメーターの値（DOM を作り直さず、幅だけ変える） */
  setLevel(id: string, data: Float32Array) {
    this.meters.get(id)?.set(data);
  }
}

function note(text: string) {
  const s = document.createElement("span");
  s.className = "sb-note";
  s.textContent = text;
  return s;
}

function formatTempo(t: number): string {
  return Number.isInteger(t) ? String(t) : t.toFixed(1);
}

