// node --test test/position.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { barsUntil } from "../src/position.ts";

const at = (beat: number) => ({ beat, beatsPerBar: 4 });

test("next bar and loop end", () => {
  assert.equal(barsUntil(36, at(32)), 1); // 次の小節
  assert.equal(barsUntil(48, at(32.02)), 4); // ループの終わり（4 小節後）。位置は小節頭の少し後
  assert.equal(barsUntil(36, at(32)), 1);
});

test("never below one, unknown without position", () => {
  assert.equal(barsUntil(32, at(32.5)), 1);
  assert.equal(barsUntil(40, null), null);
});
