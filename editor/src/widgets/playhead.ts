import { currentStep } from "../position";

/**
 * 再生中のステップを光らせる（beat() のボタン列）。
 * DOM を直接書き換える（CodeMirror の装飾は作り直さない）。毎フレーム呼ぶ。
 */
export function paintPlayheads(
  root: HTMLElement,
  clocks: Map<string, { originBeat: number; stepBeats: number; length: number }>,
  beatNow: number | null,
) {
  root.querySelectorAll<HTMLElement>(".lc-beat[data-control-id]").forEach((wrap) => {
    const clock = clocks.get(wrap.dataset.controlId!);
    const steps = wrap.querySelectorAll<HTMLElement>(".lc-beat-step");
    // 書き換えて長さが変わったばかりなら、エンジンの知らせが届くまで出さない
    const i = clock && clock.length === steps.length ? currentStep(clock, beatNow) : null;
    const prev = Number(wrap.dataset.playing ?? -1);
    if (prev === (i ?? -1)) return;
    steps[prev]?.classList.remove("playing");
    if (i !== null) steps[i]?.classList.add("playing");
    wrap.dataset.playing = String(i ?? -1);
  });
}
