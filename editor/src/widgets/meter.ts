import { type EditorState, type Extension, type Range, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";

/**
 * 本文中のメーター（protocol.md §11.1。placement "replace"）。
 * エンジンが報告した範囲（Stater では `meter.level()` などの呼び出し）をメーターの絵に置き換える。
 * カーソルが触れると元の文字に戻る（ノブと同じ）。値は毎フレーム `paintMeters` で描く。
 */

export interface InlineMeter {
  id: string;
  kind: "level" | "scope" | "spectrum";
  from: number;
  to: number;
}

export const setInlineMeters = StateEffect.define<InlineMeter[]>();

export const inlineMetersField = StateField.define<InlineMeter[]>({
  create: () => [],
  update(value, tr) {
    let v = value;
    if (tr.docChanged) {
      v = v.map((m) => {
        const from = tr.changes.mapPos(m.from, 1);
        return { ...m, from, to: Math.max(from, tr.changes.mapPos(m.to, -1)) };
      });
    }
    for (const e of tr.effects) if (e.is(setInlineMeters)) v = e.value;
    return v;
  },
});

const SIZE: Record<InlineMeter["kind"], [number, number]> = {
  level: [48, 10],
  scope: [120, 22],
  spectrum: [120, 22],
};

class MeterWidget extends WidgetType {
  constructor(readonly m: InlineMeter) {
    super();
  }

  eq(o: MeterWidget) {
    return o.m.id === this.m.id && o.m.kind === this.m.kind;
  }

  toDOM(): HTMLElement {
    const [w, h] = SIZE[this.m.kind];
    const c = document.createElement("canvas");
    c.className = `lc-meter lc-meter-${this.m.kind}`;
    c.dataset.meterId = this.m.id;
    c.dataset.kind = this.m.kind;
    const dpr = window.devicePixelRatio || 1;
    c.width = Math.round(w * dpr);
    c.height = Math.round(h * dpr);
    c.style.width = `${w}px`;
    c.style.height = `${h}px`;
    c.title = `${this.m.id}（meter.${this.m.kind}）\nクリックで元の文字を編集`;
    return c;
  }

  ignoreEvent() {
    return false;
  }
}

function touches(state: EditorState, from: number, to: number) {
  return state.selection.ranges.some((r) => r.from <= to && r.to >= from);
}

function build(state: EditorState): DecorationSet {
  const out: Range<Decoration>[] = [];
  for (const m of state.field(inlineMetersField)) {
    if (m.to <= m.from || touches(state, m.from, m.to)) continue;
    out.push(Decoration.replace({ widget: new MeterWidget(m) }).range(m.from, m.to));
  }
  return Decoration.set(out, true);
}

const meterDecorations = StateField.define<DecorationSet>({
  create: build,
  update: (d, tr) =>
    tr.docChanged || tr.selection || tr.startState.field(inlineMetersField) !== tr.state.field(inlineMetersField) ? build(tr.state) : d,
  provide: (f) => EditorView.decorations.from(f),
});

/** 画面に出ているメーターの ID（購読するものだけに絞る） */
export function visibleMeterIds(view: EditorView): string[] {
  const ids = new Set<string>();
  for (const m of view.state.field(inlineMetersField)) {
    if (view.visibleRanges.some((r) => r.from <= m.to && m.from <= r.to)) ids.add(m.id);
  }
  return [...ids];
}

export function inlineMeterExtension(onVisible: (ids: string[]) => void): Extension {
  let last = "";
  const report = (view: EditorView) => {
    const ids = visibleMeterIds(view);
    const key = ids.join("\n");
    if (key !== last) {
      last = key;
      onVisible(ids);
    }
  };
  return [
    inlineMetersField,
    meterDecorations,
    ViewPlugin.define((view) => {
      report(view);
      return {
        update(u: ViewUpdate) {
          if (u.viewportChanged || u.docChanged || u.startState.field(inlineMetersField) !== u.state.field(inlineMetersField)) report(u.view);
        },
      };
    }),
  ];
}

// ---- 描画 ----

/** 届いた最新の値（ID ごと） */
const latest = new Map<string, Float32Array>();
/** レベルのピーク保持（ID ごと：値と、保持を始めた時刻） */
const holds = new Map<string, { v: number; at: number }>();

export function setInlineMeterData(id: string, data: Float32Array) {
  latest.set(id, data);
}

const FLOOR_DB = -48;
const norm = (amp: number) => {
  const db = 20 * Math.log10(Math.max(amp, 1e-6));
  return Math.min(1, Math.max(0, (db - FLOOR_DB) / -FLOOR_DB));
};

/** 毎フレーム呼ぶ。画面にあるメーターの絵を最新の値で描き直す */
export function paintMeters(root: HTMLElement, now: number) {
  root.querySelectorAll<HTMLCanvasElement>("canvas.lc-meter").forEach((c) => {
    const ctx = c.getContext("2d");
    if (!ctx) return;
    const data = latest.get(c.dataset.meterId!);
    const { width: w, height: h } = c;
    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = "#1c1f26";
    ctx.fillRect(0, 0, w, h);
    if (!data) return;
    switch (c.dataset.kind) {
      case "level":
        drawLevel(ctx, w, h, data, c.dataset.meterId!, now);
        break;
      case "scope":
        drawScope(ctx, w, h, data);
        break;
      case "spectrum":
        drawSpectrum(ctx, w, h, data);
        break;
    }
  });
}

function drawLevel(ctx: CanvasRenderingContext2D, w: number, h: number, d: Float32Array, id: string, now: number) {
  const half = h / 2;
  for (let ch = 0; ch < 2; ch++) {
    const rms = norm(d[ch * 2] ?? 0);
    const peak = norm(d[ch * 2 + 1] ?? 0);
    const y = ch * half + 1;
    ctx.fillStyle = "#3d6b4a";
    ctx.fillRect(0, y, peak * w, half - 2);
    ctx.fillStyle = rms > 0.95 ? "#e06c75" : "#98c379";
    ctx.fillRect(0, y, rms * w, half - 2);
  }
  const p = Math.max(norm(d[1] ?? 0), norm(d[3] ?? 0));
  const hold = holds.get(id);
  if (!hold || p >= hold.v || now - hold.at > 800) holds.set(id, { v: p, at: now });
  const hv = holds.get(id)!.v;
  if (hv > 0) {
    ctx.fillStyle = hv > 0.98 ? "#e06c75" : "#e5c07b";
    ctx.fillRect(Math.min(w - 2, hv * w), 0, 2, h);
  }
}

function drawScope(ctx: CanvasRenderingContext2D, w: number, h: number, d: Float32Array) {
  const n = Math.floor(d.length / 2);
  if (n < 2) return;
  ctx.strokeStyle = "#2c313c";
  ctx.beginPath();
  ctx.moveTo(0, h / 2);
  ctx.lineTo(w, h / 2);
  ctx.stroke();
  ctx.strokeStyle = "#61afef";
  ctx.lineWidth = Math.max(1, w / 120);
  ctx.beginPath();
  for (let i = 0; i < n; i++) {
    const v = 0.5 * (d[i] + d[n + i]);
    const x = (i / (n - 1)) * w;
    const y = h / 2 - Math.max(-1, Math.min(1, v)) * (h / 2 - 1);
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  ctx.stroke();
}

function drawSpectrum(ctx: CanvasRenderingContext2D, w: number, h: number, d: Float32Array) {
  const n = d.length;
  if (!n) return;
  const bw = w / n;
  ctx.fillStyle = "#c678dd";
  for (let i = 0; i < n; i++) {
    // -72〜0 dB を高さに
    const v = Math.min(1, Math.max(0, (d[i] + 72) / 72));
    ctx.fillRect(i * bw, h - v * h, Math.max(1, bw - 1), v * h);
  }
}
