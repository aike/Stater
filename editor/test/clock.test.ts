// node --test test/clock.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { EngineClock } from "../src/engine/clock.ts";

test("offset is the median of ping samples", () => {
  const c = new EngineClock();
  // エンジン時刻はエディタ時刻 + 100 秒。往復 10ms、1 回だけ大きく遅れたものがある
  c.addPing(1.0, 1.01, 101.005);
  c.addPing(2.0, 2.01, 102.005);
  c.addPing(3.0, 3.5, 103.4); // 外れ値
  assert.ok(Math.abs(c.offset! - 100) < 1e-9);
});

test("beat advances with tempo from the anchor", () => {
  const c = new EngineClock();
  c.addPing(0, 0, 50); // offset 50
  c.setAnchor({ engineTime: 60, beat: 16, tempo: 120 });
  // エディタ時刻 11 → エンジン時刻 61 → 1 秒後 → 2 拍進む
  assert.equal(c.beatAt(11), 18);
  c.setAnchor(null);
  assert.equal(c.beatAt(11), null);
});
