import { EditorState, StateEffect, StateField, Transaction, type Extension, type Range } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, WidgetType } from "@codemirror/view";
import { type KnobRange, formatValue, fromNorm, toNorm } from "./knob-math";
import { BeatWidget } from "./beat";

/**
 * ノブ（protocol.md §8）。エディタは言語を解析しない。どこにノブがあるか・範囲・書き戻す桁数は、
 * すべてエンジンの報告（analyze の controls）で決まる。エディタはそれを描き、値をテキストに書き戻す。
 *
 * ID は §8.3 のとおり、評価した時点の ID を範囲の目印（マーカー）として持つ。まだ評価していない
 * ノブは半透明にし、エンジンへは送らない（テキストの書き換えだけ行う）。
 */

/** エンジンが報告したノブ。位置は現在の文書の UTF-16 */
export interface ControlView extends KnobRange {
  id: string;
  /** knob はノブ、beat はステップのボタン列（protocol.md §8.1） */
  kind: "knob" | "beat";
  label: string;
  /** knob(...) / beat(...) 全体 */
  from: number;
  to: number;
  /** 値のリテラル */
  vfrom: number;
  vto: number;
}

/** 評価した時点の ID と値（ダブルクリックで戻す先） */
export interface ControlMarker {
  id: string;
  /** knob は数値、beat は区切りなしのステップ列 */
  value: number | string;
  from: number;
  to: number;
}

export type Gesture = "begin" | "change" | "end";

export interface KnobCallbacks {
  /** ノブが操作された（評価済みのノブだけ）。エンジンへ control/set を送る */
  onChange(id: string, value: number | string, gesture: Gesture): void;
}

interface ControlsValue {
  controls: ControlView[];
  markers: ControlMarker[];
}

export const setControls = StateEffect.define<ControlView[]>();
/** 評価が成功した：`within` の範囲の古い目印を消し、`add` を目印にする */
export const setMarkers = StateEffect.define<{ within: { from: number; to: number }[]; add: ControlMarker[] }>();
export const clearControls = StateEffect.define<null>();

export const controlsField = StateField.define<ControlsValue>({
  create: () => ({ controls: [], markers: [] }),
  update(value, tr) {
    let { controls, markers } = value;
    if (tr.docChanged) {
      const ch = tr.changes;
      controls = controls.map((c) => {
        const from = ch.mapPos(c.from, 1);
        const to = Math.max(from, ch.mapPos(c.to, -1));
        // 値の書き換え（置換）を値の範囲に含めるため、内側は外向きに写す
        const vfrom = ch.mapPos(c.vfrom, -1);
        const vto = Math.max(vfrom, ch.mapPos(c.vto, 1));
        return { ...c, from, to, vfrom, vto };
      });
      markers = markers.map((m) => {
        const from = ch.mapPos(m.from, 1);
        return { ...m, from, to: Math.max(from, ch.mapPos(m.to, -1)) };
      });
    }
    for (const e of tr.effects) {
      if (e.is(setControls)) controls = e.value;
      else if (e.is(setMarkers)) {
        const inside = (m: ControlMarker) => e.value.within.some((r) => r.from <= m.from && m.to <= r.to);
        markers = [...markers.filter((m) => !inside(m)), ...e.value.add];
      } else if (e.is(clearControls)) {
        controls = [];
        markers = [];
      }
    }
    return controls === value.controls && markers === value.markers ? value : { controls, markers };
  },
});

const knobCallbacks = StateField.define<KnobCallbacks | null>({ create: () => null, update: (v) => v });

export function markerFor(state: EditorState, c: ControlView): ControlMarker | null {
  return state.field(controlsField).markers.find((m) => m.from < c.to && c.from < m.to) ?? null;
}

function valueOf(state: EditorState, c: ControlView): number {
  const v = Number(state.sliceDoc(c.vfrom, c.vto));
  return Number.isFinite(v) ? v : c.min;
}

// ---- 描画 ----

const SIZE = 22;
const START = 135; // 度。7 時半の位置から 270° 回る
const SWEEP = 270;

function polar(cx: number, cy: number, r: number, deg: number) {
  const rad = (deg * Math.PI) / 180;
  return [cx + r * Math.cos(rad), cy + r * Math.sin(rad)];
}

function arcPath(r: number, fromDeg: number, toDeg: number) {
  const c = SIZE / 2;
  const [x1, y1] = polar(c, c, r, fromDeg);
  const [x2, y2] = polar(c, c, r, toDeg);
  const large = toDeg - fromDeg > 180 ? 1 : 0;
  return `M ${x1} ${y1} A ${r} ${r} 0 ${large} 1 ${x2} ${y2}`;
}

const SVG_NS = "http://www.w3.org/2000/svg";

function drawKnob(svg: SVGSVGElement, norm: number) {
  const r = SIZE / 2 - 2.5;
  const end = START + SWEEP * norm;
  const [, track, value, pointer] = Array.from(svg.children) as SVGElement[];
  track.setAttribute("d", arcPath(r, START, START + SWEEP));
  value.setAttribute("d", norm > 0.001 ? arcPath(r, START, end) : "");
  const c = SIZE / 2;
  const [px, py] = polar(c, c, r - 3.5, end);
  pointer.setAttribute("x1", String(c));
  pointer.setAttribute("y1", String(c));
  pointer.setAttribute("x2", String(px));
  pointer.setAttribute("y2", String(py));
}

class KnobWidget extends WidgetType {
  constructor(
    readonly c: ControlView,
    readonly value: number,
    readonly evaluated: boolean,
  ) {
    super();
  }

  eq(o: KnobWidget) {
    const a = this.c;
    const b = o.c;
    return (
      a.id === b.id && a.min === b.min && a.max === b.max && a.curve === b.curve && a.precision === b.precision &&
      a.label === b.label && this.value === o.value && this.evaluated === o.evaluated
    );
  }

  toDOM(view: EditorView): HTMLElement {
    const wrap = document.createElement("span");
    wrap.className = "lc-knob";
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("width", String(SIZE));
    svg.setAttribute("height", String(SIZE));
    svg.setAttribute("viewBox", `0 0 ${SIZE} ${SIZE}`);
    const body = document.createElementNS(SVG_NS, "circle");
    body.setAttribute("class", "lc-knob-body");
    body.setAttribute("cx", String(SIZE / 2));
    body.setAttribute("cy", String(SIZE / 2));
    body.setAttribute("r", String(SIZE / 2 - 5));
    svg.appendChild(body);
    for (const [tag, cls] of [
      ["path", "lc-knob-track"],
      ["path", "lc-knob-value"],
      ["line", "lc-knob-pointer"],
    ]) {
      const el = document.createElementNS(SVG_NS, tag);
      el.setAttribute("class", cls);
      svg.appendChild(el);
    }
    wrap.appendChild(svg);
    // 値ラベル。幅は min/max の表示桁数で固定し、桁数の変化で後ろの文字がずれないようにする
    const label = document.createElement("span");
    label.className = "lc-knob-label";
    const c = this.c;
    const width = Math.max(formatValue(c, c.min).length, formatValue(c, c.max).length);
    label.style.minWidth = `${width}ch`;
    wrap.appendChild(label);
    this.paint(wrap);
    attachKnobHandlers(wrap, view);
    return wrap;
  }

  updateDOM(dom: HTMLElement): boolean {
    this.paint(dom);
    return true;
  }

  private paint(dom: HTMLElement) {
    const c = this.c;
    drawKnob(dom.querySelector("svg")!, toNorm(c, this.value));
    dom.querySelector<HTMLElement>(".lc-knob-label")!.textContent = formatValue(c, this.value);
    dom.classList.toggle("lc-knob-unevaluated", !this.evaluated);
    dom.title =
      `${c.label}: ${formatValue(c, this.value)}  [${c.min} – ${c.max}${c.curve === "exp" ? ", exp" : ""}]\n${c.id}` +
      (this.evaluated ? "" : "\nNot evaluated: changes are not heard until you evaluate") +
      "\nDrag: change / Shift+drag: fine / Wheel / Double-click: reset to the evaluated value";
  }

  ignoreEvent() {
    return true; // マウス操作はウィジェット側で処理する
  }
}

// ---- 操作 ----

/** ウィジェット DOM の位置から、対応するノブを探す（ドラッグ中に再描画されても追従する） */
export function controlAt(view: EditorView, dom: HTMLElement): ControlView | null {
  let pos: number;
  try {
    pos = view.posAtDOM(dom);
  } catch {
    return null;
  }
  return view.state.field(controlsField).controls.find((c) => c.from === pos) ?? null;
}

function setKnobValue(view: EditorView, c: ControlView, value: number, addToHistory: boolean, gesture: Gesture) {
  const text = formatValue(c, value);
  if (text !== view.state.sliceDoc(c.vfrom, c.vto)) {
    view.dispatch({
      changes: { from: c.vfrom, to: c.vto, insert: text },
      // input.type.* は CodeMirror の履歴で連続操作が 1 件にまとまる（ホイール用）
      annotations: [Transaction.addToHistory.of(addToHistory), Transaction.userEvent.of("input.type.knob")],
    });
  }
  notify(view, c, Number(text), gesture);
}

export function notify(view: EditorView, c: ControlView, value: number | string, gesture: Gesture) {
  const marker = markerFor(view.state, c);
  if (marker) view.state.field(knobCallbacks)?.onChange(marker.id, value, gesture);
}

/** ドラッグ開始時の文字列に戻してから最終値を 1 回だけ履歴付きで適用 → Undo 1 回で戻る */
function commitDrag(view: EditorView, dom: HTMLElement, originalText: string) {
  const c = controlAt(view, dom);
  if (!c) return;
  const finalText = view.state.sliceDoc(c.vfrom, c.vto);
  notify(view, c, Number(finalText), "end");
  if (finalText === originalText) return;
  view.dispatch({
    changes: { from: c.vfrom, to: c.vto, insert: originalText },
    annotations: Transaction.addToHistory.of(false),
  });
  view.dispatch({
    changes: { from: c.vfrom, to: c.vfrom + originalText.length, insert: finalText },
    annotations: Transaction.userEvent.of("input.knob"),
  });
}

const DRAG_PIXELS = 200; // 全範囲を動かすのに必要な縦移動量
const FINE_FACTOR = 10;

function attachKnobHandlers(dom: HTMLElement, view: EditorView) {
  dom.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const c = controlAt(view, dom);
    if (!c) return;
    e.preventDefault();
    try {
      dom.setPointerCapture(e.pointerId);
    } catch {
      /* 合成イベントなどでは失敗しうる */
    }
    dom.classList.add("dragging");
    const originalText = view.state.sliceDoc(c.vfrom, c.vto);
    let lastY = e.clientY;
    let norm = toNorm(c, valueOf(view.state, c));
    notify(view, c, valueOf(view.state, c), "begin");

    const move = (ev: PointerEvent) => {
      const cur = controlAt(view, dom);
      if (!cur) return;
      const dy = lastY - ev.clientY;
      lastY = ev.clientY;
      norm += dy / (DRAG_PIXELS * (ev.shiftKey ? FINE_FACTOR : 1));
      norm = Math.min(1, Math.max(0, norm));
      setKnobValue(view, cur, fromNorm(cur, norm), false, "change");
    };
    const up = (ev: PointerEvent) => {
      if (dom.hasPointerCapture(ev.pointerId)) dom.releasePointerCapture(ev.pointerId);
      dom.classList.remove("dragging");
      dom.removeEventListener("pointermove", move);
      dom.removeEventListener("pointerup", up);
      dom.removeEventListener("pointercancel", up);
      commitDrag(view, dom, originalText);
    };
    dom.addEventListener("pointermove", move);
    dom.addEventListener("pointerup", up);
    dom.addEventListener("pointercancel", up);
  });

  dom.addEventListener(
    "wheel",
    (e) => {
      const c = controlAt(view, dom);
      if (!c) return;
      e.preventDefault();
      const norm = toNorm(c, valueOf(view.state, c)) - e.deltaY / (DRAG_PIXELS * (e.shiftKey ? FINE_FACTOR : 1) * 4);
      setKnobValue(view, c, fromNorm(c, norm), true, "change");
    },
    { passive: false },
  );

  dom.addEventListener("dblclick", (e) => {
    const c = controlAt(view, dom);
    if (!c) return;
    e.preventDefault();
    const m = markerFor(view.state, c);
    if (m && typeof m.value === "number") setKnobValue(view, c, m.value, true, "change");
  });
}

// ---- デコレーション ----

/** 選択範囲がノブに触れていたら、生のテキストを見せる（§8.1） */
function touchesSelection(state: EditorState, from: number, to: number) {
  return state.selection.ranges.some((r) => r.from <= to && r.to >= from);
}

function buildDecorations(state: EditorState): DecorationSet {
  const ranges: Range<Decoration>[] = [];
  for (const c of state.field(controlsField).controls) {
    if (c.to <= c.from || touchesSelection(state, c.from, c.to)) continue;
    const evaluated = markerFor(state, c) !== null;
    const widget =
      c.kind === "beat"
        ? new BeatWidget(c, state.sliceDoc(c.vfrom, c.vto), evaluated)
        : new KnobWidget(c, valueOf(state, c), evaluated);
    ranges.push(Decoration.replace({ widget }).range(c.from, c.to));
  }
  return Decoration.set(ranges, true);
}

const knobDecorations = StateField.define<DecorationSet>({
  create: buildDecorations,
  update: (deco, tr) =>
    tr.docChanged || tr.selection || tr.startState.field(controlsField) !== tr.state.field(controlsField)
      ? buildDecorations(tr.state)
      : deco,
  provide: (f) => EditorView.decorations.from(f),
});

export function knobExtension(callbacks: KnobCallbacks): Extension {
  return [knobCallbacks.init(() => callbacks), controlsField, knobDecorations];
}
