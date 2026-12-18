/** 再生位置の計算（DOM に依存しない） */

/**
 * 予約中の遷移まで、あといくつ小節の区切りを越えるか。
 * 位置は小節が変わるたびに届くので、小節単位で数える（1 なら次の小節で切り替わる）
 */
export function barsUntil(atBeat: number, pos: { beat: number; beatsPerBar: number } | null): number | null {
  if (!pos || pos.beatsPerBar <= 0) return null;
  // 位置の拍は小節の頭（から 1 バッファ程度後）。区切りの拍との差を小節数にする
  const bars = Math.ceil((atBeat - pos.beat) / pos.beatsPerBar - 0.05);
  return Math.max(1, bars);
}
