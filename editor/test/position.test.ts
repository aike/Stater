// node --test test/position.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { barsUntil, beatInBar, currentStep, remainingLabel } from "../src/position.ts";

const at = (barStartBeat: number) => ({ barStartBeat, beatsPerBar: 4 });

test("bars until the transition", () => {
  assert.equal(barsUntil(36, at(32)), 1); // 次の小節
  assert.equal(barsUntil(48, at(32)), 4); // ループの終わり（4 小節後）
  assert.equal(barsUntil(32, at(32)), 1);
  assert.equal(barsUntil(40, null), null);
});

test("remaining label counts beats in the last bar", () => {
  assert.equal(remainingLabel(48, at(32), null), " (in 4 bars)");
  assert.equal(remainingLabel(36, at(32), null), " (next bar)");
  assert.equal(remainingLabel(36, at(32), 33.5), " (in 3 beats)");
  assert.equal(remainingLabel(36, at(32), 35.99), " (in 1 beat)");
  assert.equal(remainingLabel(48, at(32), 33), " (in 4 bars)");
});

test("beat in bar and current step", () => {
  assert.equal(beatInBar(at(32), 34.2), 2);
  assert.equal(beatInBar(at(32), 36.1), 3); // 次の小節の知らせ待ち
  assert.equal(beatInBar(at(32), null), null);
  const c = { originBeat: 8, stepBeats: 0.25, length: 16 };
  assert.equal(currentStep(c, 8), 0);
  assert.equal(currentStep(c, 8.6), 2);
  assert.equal(currentStep(c, 12.1), 0); // 1 周（16 × 0.25 = 4 拍）
  assert.equal(currentStep(c, 7.9), null); // まだ始まっていない
  assert.equal(currentStep(undefined, 8), null);
});
