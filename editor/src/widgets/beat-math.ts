/**
 * beat の文字列（protocol.md §8.1 の kind "beat"）。DOM に依存しない。
 * `x` 打つ、`X` アクセント、`.` と `~` 休み、空白と `|` は区切り（ステップに数えない）。
 */

export type Step = "." | "x" | "X";

export interface BeatText {
  steps: Step[];
  /** 各ステップの文字の位置（文字列の先頭から。UTF-16） */
  offsets: number[];
  /** 区切りの直前のステップの番号（表示で隙間を空ける） */
  groupEnds: Set<number>;
}

export function parseBeat(text: string): BeatText | null {
  const steps: Step[] = [];
  const offsets: number[] = [];
  const groupEnds = new Set<number>();
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === "x" || c === "X") steps.push(c);
    else if (c === "." || c === "~") steps.push(".");
    else if (c === " " || c === "|" || c === "\t") {
      if (steps.length) groupEnds.add(steps.length - 1);
      continue;
    } else return null;
    offsets.push(i);
  }
  groupEnds.delete(steps.length - 1);
  return steps.length ? { steps, offsets, groupEnds } : null;
}

/** 区切りなしの文字列（control/set で送る値） */
export function canonical(steps: Step[]): string {
  return steps.join("");
}

/** クリック：オフ → x、オン（x / X）→ オフ。Shift+クリック：アクセントの切り替え（. / x → X、X → x） */
export function nextStep(s: Step, accent: boolean): Step {
  if (accent) return s === "X" ? "x" : "X";
  return s === "." ? "x" : ".";
}
