import { EditorState, Facet, StateField, Transaction, type Extension, type Range } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, WidgetType } from "@codemirror/view";
import {
  type Annotation,
  type KnobSpec,
  formatValue,
  fromNorm,
  parseAnnotations,
  toNorm,
} from "./annotations";

// ---- 外部との接続 ----

export interface KnobCallbacks {
  /** ノブ操作で値が変わった（パラメータ直送用） */
  onChange(id: string, value: number): void;
  /** ダブルクリック時に戻す値（評価時の値）。なければ null */
  resetValue(id: string): number | null;
}

export const knobCallbacks = Facet.define<KnobCallbacks, KnobCallbacks | null>({
  combine: (v) => v[0] ?? null,
});

// ---- 注釈の解析結果 ----

export const annotationsField = StateField.define<Annotation[]>({
  create: (s) => parseAnnotations(s.doc.toString()),
  update: (a, tr) => (tr.docChanged ? parseAnnotations(tr.newDoc.toString()) : a),
});

export function knobsOf(state: EditorState): KnobSpec[] {
  return state.field(annotationsField).filter((a): a is KnobSpec => a.kind === "knob");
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
  const [track, value, pointer] = Array.from(svg.children) as SVGElement[];
  track.setAttribute("d", arcPath(r, START, START + SWEEP));
  value.setAttribute("d", norm > 0.001 ? arcPath(r, START, end) : "");
  const c = SIZE / 2;
  const [px, py] = polar(c, c, r - 4, end);
  pointer.setAttribute("x1", String(c));
  pointer.setAttribute("y1", String(c));
  pointer.setAttribute("x2", String(px));
  pointer.setAttribute("y2", String(py));
}

class KnobWidget extends WidgetType {
  constructor(readonly spec: KnobSpec) {
    super();
  }

  eq(other: KnobWidget) {
    const a = this.spec;
    const b = other.spec;
    return a.id === b.id && a.min === b.min && a.max === b.max && a.curve === b.curve && a.value === b.value;
  }

  toDOM(view: EditorView): HTMLElement {
    const wrap = document.createElement("span");
    wrap.className = "lc-knob";
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("width", String(SIZE));
    svg.setAttribute("height", String(SIZE));
    svg.setAttribute("viewBox", `0 0 ${SIZE} ${SIZE}`);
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
    // 値ラベル（ノブの右側）。幅は min/max の表示桁数で固定し、桁数変化で後続がずれないようにする
    const label = document.createElement("span");
    label.className = "lc-knob-label";
    const s = this.spec;
    const width = Math.max(formatValue(s, s.min).length, formatValue(s, s.max).length, String(s.value).length);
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
    const s = this.spec;
    drawKnob(dom.querySelector("svg")!, toNorm(s, s.value));
    dom.querySelector<HTMLElement>(".lc-knob-label")!.textContent = String(s.value);
    dom.title = `${s.id}: ${s.value}  [${s.min} – ${s.max}${s.curve === "exp" ? ", exp" : ""}]\n` +
      "ドラッグ: 変更 / Shift+ドラッグ: 微調整 / ホイール / ダブルクリック: 評価時の値に戻す";
  }

  ignoreEvent() {
    return true; // マウス操作はウィジェット側で処理する
  }
}

class InvalidWidget extends WidgetType {
  constructor(readonly message: string) {
    super();
  }
  eq(o: InvalidWidget) {
    return o.message === this.message;
  }
  toDOM() {
    const el = document.createElement("span");
    el.className = "lc-knob-invalid";
    el.textContent = "⚠ knob";
    el.title = this.message;
    return el;
  }
}

// ---- 操作 ----

/** ウィジェット DOM の現在位置から対応するノブを探す（ドラッグ中に再描画されても追従する） */
function specAt(view: EditorView, dom: HTMLElement): KnobSpec | null {
  let pos: number;
  try {
    pos = view.posAtDOM(dom);
  } catch {
    return null;
  }
  // ウィジェットは数値リテラル先頭から注釈末尾までを置き換えている
  return knobsOf(view.state).find((k) => k.numFrom === pos) ?? null;
}

function setKnobValue(view: EditorView, spec: KnobSpec, value: number, addToHistory: boolean) {
  const text = formatValue(spec, value);
  const current = view.state.sliceDoc(spec.numFrom, spec.numTo);
  if (text !== current) {
    view.dispatch({
      changes: { from: spec.numFrom, to: spec.numTo, insert: text },
      // input.type.* は CodeMirror の履歴で連続操作が 1 件にまとまる（ホイール用）
      annotations: [Transaction.addToHistory.of(addToHistory), Transaction.userEvent.of("input.type.knob")],
    });
  }
  view.state.facet(knobCallbacks)?.onChange(spec.id, Number(text));
}

/** ドラッグ開始時の文字列に戻してから最終値を 1 回だけ履歴付きで適用 → Undo 1 回で戻る */
function commitDrag(view: EditorView, dom: HTMLElement, originalText: string) {
  const spec = specAt(view, dom);
  if (!spec) return;
  const finalText = view.state.sliceDoc(spec.numFrom, spec.numTo);
  if (finalText === originalText) return;
  view.dispatch({
    changes: { from: spec.numFrom, to: spec.numTo, insert: originalText },
    annotations: Transaction.addToHistory.of(false),
  });
  view.dispatch({
    changes: { from: spec.numFrom, to: spec.numFrom + originalText.length, insert: finalText },
    annotations: Transaction.userEvent.of("input.knob"),
  });
}

const DRAG_PIXELS = 200; // 全範囲を動かすのに必要な縦移動量
const FINE_FACTOR = 10;

function attachKnobHandlers(dom: HTMLElement, view: EditorView) {
  dom.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const spec = specAt(view, dom);
    if (!spec) return;
    e.preventDefault();
    try {
      dom.setPointerCapture(e.pointerId);
    } catch {
      /* 合成イベントなどでは失敗しうる */
    }
    dom.classList.add("dragging");
    const originalText = view.state.sliceDoc(spec.numFrom, spec.numTo);
    let lastY = e.clientY;
    let norm = toNorm(spec, spec.value);

    const move = (ev: PointerEvent) => {
      const cur = specAt(view, dom);
      if (!cur) return;
      const dy = lastY - ev.clientY;
      lastY = ev.clientY;
      norm += dy / (DRAG_PIXELS * (ev.shiftKey ? FINE_FACTOR : 1));
      norm = Math.min(1, Math.max(0, norm));
      setKnobValue(view, cur, fromNorm(cur, norm), false);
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
      const spec = specAt(view, dom);
      if (!spec) return;
      e.preventDefault();
      const dy = -e.deltaY;
      const norm = toNorm(spec, spec.value) + dy / (DRAG_PIXELS * (e.shiftKey ? FINE_FACTOR : 1) * 4);
      setKnobValue(view, spec, fromNorm(spec, norm), true);
    },
    { passive: false },
  );

  dom.addEventListener("dblclick", (e) => {
    const spec = specAt(view, dom);
    if (!spec) return;
    e.preventDefault();
    const v = view.state.facet(knobCallbacks)?.resetValue(spec.id);
    if (v != null) setKnobValue(view, spec, v, true);
  });
}

// ---- デコレーション ----

/** 選択範囲が注釈に触れていたら生テキストを見せる */
function touchesSelection(state: EditorState, from: number, to: number) {
  return state.selection.ranges.some((r) => r.from <= to && r.to >= from);
}

function buildDecorations(state: EditorState): DecorationSet {
  const ranges: Range<Decoration>[] = [];
  for (const a of state.field(annotationsField)) {
    // ノブは数値リテラルごと置き換える（ノブ位置を数値の桁数に依存させない）
    const from = a.kind === "knob" ? a.numFrom : a.from;
    if (touchesSelection(state, from, a.to)) continue;
    const widget = a.kind === "knob" ? new KnobWidget(a) : new InvalidWidget(a.message);
    ranges.push(Decoration.replace({ widget }).range(from, a.to));
  }
  return Decoration.set(ranges, true);
}

const knobDecorations = StateField.define<DecorationSet>({
  create: buildDecorations,
  update: (deco, tr) => (tr.docChanged || tr.selection ? buildDecorations(tr.state) : deco),
  provide: (f) => EditorView.decorations.from(f),
});

export function knobExtension(callbacks: KnobCallbacks): Extension {
  return [knobCallbacks.of(callbacks), annotationsField, knobDecorations];
}
