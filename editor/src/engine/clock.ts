/**
 * エンジンの時計に合わせる（protocol.md §10）。
 * ping の往復からエンジン時刻とエディタ時刻（performance.now）の差を推定し、
 * 最後に届いた transport（拍とエンジン時刻）から、今の拍を計算する。
 */

export interface TransportAnchor {
  engineTime: number;
  beat: number;
  tempo: number;
}

const SAMPLES = 9;

export class EngineClock {
  private offsets: number[] = [];
  private anchor: TransportAnchor | null = null;

  /** ping の結果。`t0` と `t1` はエディタ時刻（秒）、`engineTime` はエンジンの応答 */
  addPing(t0: number, t1: number, engineTime: number) {
    // 往復の半分で、エンジンが応答した瞬間のエディタ時刻を見積もる
    this.offsets.push(engineTime - (t0 + t1) / 2);
    if (this.offsets.length > SAMPLES) this.offsets.shift();
  }

  /** エンジン時刻 − エディタ時刻（秒）。移動中央値で揺れを抑える */
  get offset(): number | null {
    if (!this.offsets.length) return null;
    const s = [...this.offsets].sort((a, b) => a - b);
    return s[Math.floor(s.length / 2)];
  }

  setAnchor(a: TransportAnchor | null) {
    this.anchor = a;
  }

  reset() {
    this.offsets = [];
    this.anchor = null;
  }

  /** 今の通算拍（停止中、まだ合わせていないときは null）。`now` はエディタ時刻（秒） */
  beatAt(now: number): number | null {
    const off = this.offset;
    if (off === null || !this.anchor) return null;
    const engineNow = now + off;
    return this.anchor.beat + ((engineNow - this.anchor.engineTime) * this.anchor.tempo) / 60;
  }
}
