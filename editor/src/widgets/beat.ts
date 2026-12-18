import { Transaction } from "@codemirror/state";
import { EditorView, WidgetType } from "@codemirror/view";
import { type Step, canonical, nextStep, parseBeat } from "./beat-math";
import { type ControlView, controlAt, notify } from "./knob";

/**
 * beat("x.x. x.xX") のボタン列（protocol.md §8.1 の kind "beat"）。
 * クリックでオン／オフ、Shift+クリックでアクセント、ドラッグでまとめて塗る。
 * 押すたびに文字列の 1 文字を書き換え、評価済みならエンジンへ control/set を送る。
 */
export class BeatWidget extends WidgetType {
  constructor(
    readonly c: ControlView,
    readonly text: string,
    readonly evaluated: boolean,
  ) {
    super();
  }

  eq(o: BeatWidget) {
    return this.c.id === o.c.id && this.text === o.text && this.evaluated === o.evaluated;
  }

  toDOM(view: EditorView): HTMLElement {
    const wrap = document.createElement("span");
    wrap.className = "lc-beat";
    this.paint(wrap);
    attachBeatHandlers(wrap, view);
    return wrap;
  }

  updateDOM(dom: HTMLElement): boolean {
    this.paint(dom);
    return true;
  }

  private paint(dom: HTMLElement) {
    const b = parseBeat(this.text);
    const steps = b?.steps ?? [];
    // ボタンの数が同じなら作り直さず、状態だけ変える（ドラッグ中の DOM を保つ）
    if (dom.querySelectorAll(".lc-beat-step").length !== steps.length) {
      dom.textContent = "";
      steps.forEach((_, i) => {
        const el = document.createElement("span");
        el.className = "lc-beat-step";
        el.dataset.index = String(i);
        dom.appendChild(el);
      });
    }
    dom.querySelectorAll<HTMLElement>(".lc-beat-step").forEach((el, i) => {
      const s = steps[i];
      el.classList.toggle("on", s === "x");
      el.classList.toggle("accent", s === "X");
      el.classList.toggle("group-end", b?.groupEnds.has(i) ?? false);
      // 4 拍ごとの目印（グループの区切りとは別に、拍の頭を少し明るく）
      el.classList.toggle("beat-head", i % 4 === 0);
    });
    dom.classList.toggle("lc-knob-unevaluated", !this.evaluated);
    // 再生中のステップの表示（playhead.ts）が ID で探す
    dom.dataset.controlId = this.c.id;
    dom.title =
      `${this.c.label}: ${steps.length} steps\n${this.c.id}` +
      (this.evaluated ? "" : "\nNot evaluated: changes are not heard until you evaluate") +
      "\nClick: on/off / Shift+click: accent / Drag: paint";
  }

  ignoreEvent() {
    return true;
  }
}

/** ステップを書き換える。`addToHistory` が false なら Undo の記録に残さない（ドラッグ中） */
function setStep(view: EditorView, c: ControlView, index: number, to: Step, addToHistory: boolean): boolean {
  const b = parseBeat(view.state.sliceDoc(c.vfrom, c.vto));
  if (!b || index >= b.steps.length || b.steps[index] === to) return false;
  const pos = c.vfrom + b.offsets[index];
  view.dispatch({
    changes: { from: pos, to: pos + 1, insert: to },
    annotations: [Transaction.addToHistory.of(addToHistory), Transaction.userEvent.of("input.beat")],
  });
  return true;
}

function currentSteps(view: EditorView, c: ControlView): string | null {
  const b = parseBeat(view.state.sliceDoc(c.vfrom, c.vto));
  return b ? canonical(b.steps) : null;
}

function attachBeatHandlers(dom: HTMLElement, view: EditorView) {
  const stepIndexAt = (x: number, y: number): number | null => {
    const el = document.elementFromPoint(x, y);
    if (!(el instanceof HTMLElement) || !dom.contains(el) || el.dataset.index === undefined) return null;
    return Number(el.dataset.index);
  };

  dom.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const c = controlAt(view, dom);
    const t = e.target;
    const index = t instanceof HTMLElement && t.dataset.index !== undefined ? Number(t.dataset.index) : null;
    if (!c || index === null) return;
    e.preventDefault();
    const original = view.state.sliceDoc(c.vfrom, c.vto);
    const b = parseBeat(original);
    if (!b) return;
    // 最初に押したボタンの新しい状態で、ドラッグした先も塗る
    const paint = nextStep(b.steps[index], e.shiftKey);
    try {
      dom.setPointerCapture(e.pointerId);
    } catch {
      /* 合成イベントなどでは失敗しうる */
    }
    notify(view, c, canonical(b.steps), "begin");
    const apply = (i: number) => {
      const cur = controlAt(view, dom);
      if (cur && setStep(view, cur, i, paint, false)) {
        const v = currentSteps(view, cur);
        if (v) notify(view, cur, v, "change");
      }
    };
    apply(index);

    const move = (ev: PointerEvent) => {
      const i = stepIndexAt(ev.clientX, ev.clientY);
      if (i !== null) apply(i);
    };
    const up = (ev: PointerEvent) => {
      if (dom.hasPointerCapture(ev.pointerId)) dom.releasePointerCapture(ev.pointerId);
      dom.removeEventListener("pointermove", move);
      dom.removeEventListener("pointerup", up);
      dom.removeEventListener("pointercancel", up);
      const cur = controlAt(view, dom);
      if (!cur) return;
      const final = view.state.sliceDoc(cur.vfrom, cur.vto);
      const v = currentSteps(view, cur);
      if (v) notify(view, cur, v, "end");
      if (final === original) return;
      // 1 回の操作を Undo 1 件にまとめる：元に戻してから、最終結果を履歴付きで入れる
      view.dispatch({ changes: { from: cur.vfrom, to: cur.vto, insert: original }, annotations: Transaction.addToHistory.of(false) });
      view.dispatch({
        changes: { from: cur.vfrom, to: cur.vfrom + original.length, insert: final },
        annotations: Transaction.userEvent.of("input.beat"),
      });
    };
    dom.addEventListener("pointermove", move);
    dom.addEventListener("pointerup", up);
    dom.addEventListener("pointercancel", up);
  });
}
