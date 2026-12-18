/** ノブの値 ⇔ 回転位置（0..1）の変換と、書き戻すときの書式。DOM に依存しない。 */

export type Curve = "lin" | "exp";

export interface KnobRange {
  min: number;
  max: number;
  curve: Curve;
  step: number | null;
  /** 書き戻すときの小数桁数（エンジンが決める。protocol.md §8.1） */
  precision: number;
}

export function toNorm(k: Pick<KnobRange, "min" | "max" | "curve">, v: number): number {
  v = Math.min(k.max, Math.max(k.min, v));
  const n = k.curve === "exp" ? Math.log(v / k.min) / Math.log(k.max / k.min) : (v - k.min) / (k.max - k.min);
  return Math.min(1, Math.max(0, n));
}

export function fromNorm(k: KnobRange, n: number): number {
  n = Math.min(1, Math.max(0, n));
  let v = k.curve === "exp" ? k.min * Math.pow(k.max / k.min, n) : k.min + (k.max - k.min) * n;
  if (k.step) v = k.min + Math.round((v - k.min) / k.step) * k.step;
  return Math.min(k.max, Math.max(k.min, v));
}

/** precision 桁に丸めて文字列にする（末尾の 0 は付けない） */
export function formatValue(k: Pick<KnobRange, "precision">, v: number): string {
  const s = Number(v.toFixed(k.precision)).toString();
  return s === "-0" ? "0" : s;
}
