/** 再生位置の計算（DOM に依存しない） */

export interface BarPos {
  /** いまの小節の頭の通算拍 */
  barStartBeat: number;
  beatsPerBar: number;
}

/**
 * 予約中の遷移まで、あといくつ小節の区切りを越えるか（1 なら次の小節で切り替わる）。
 * 時計が合っていないときに使う
 */
export function barsUntil(atBeat: number, pos: BarPos | null): number | null {
  if (!pos || pos.beatsPerBar <= 0) return null;
  const bars = Math.round((atBeat - pos.barStartBeat) / pos.beatsPerBar);
  return Math.max(1, bars);
}

/** 遷移までの残りの表示。時計が合っていれば、最後の 1 小節は拍で数える */
export function remainingLabel(atBeat: number, pos: BarPos | null, beatNow: number | null): string {
  if (beatNow !== null && pos) {
    const beats = Math.max(1, Math.ceil(atBeat - beatNow - 1e-6));
    if (beats <= pos.beatsPerBar) return ` (in ${beats} beat${beats === 1 ? "" : "s"})`;
  }
  const n = barsUntil(atBeat, pos);
  if (n === null) return "";
  return n <= 1 ? " (next bar)" : ` (in ${n} bars)`;
}

/** 小節の中の拍（0 から）。時計が合っていなければ null */
export function beatInBar(pos: BarPos | null, beatNow: number | null): number | null {
  if (!pos || beatNow === null) return null;
  const b = Math.floor(beatNow - pos.barStartBeat);
  // 次の小節の知らせが届くまでの間は、最後の拍に留める
  return Math.min(Math.max(0, b), pos.beatsPerBar - 1);
}

/** beat() のいまのステップ。時計が合っていなければ null */
export function currentStep(clock: { originBeat: number; stepBeats: number; length: number } | undefined, beatNow: number | null): number | null {
  if (!clock || beatNow === null || clock.stepBeats <= 0 || clock.length <= 0) return null;
  const i = Math.floor((beatNow - clock.originBeat) / clock.stepBeats + 1e-9);
  if (i < 0) return null;
  return i % clock.length;
}
