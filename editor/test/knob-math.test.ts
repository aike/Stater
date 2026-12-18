// node --test test/knob-math.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { formatValue, fromNorm, toNorm } from "../src/widgets/knob-math.ts";

const lin = { min: 0, max: 1, curve: "lin" as const, step: null, precision: 3 };
const exp = { min: 100, max: 5000, curve: "exp" as const, step: null, precision: 0 };

test("linear round trip", () => {
  for (const v of [0, 0.25, 0.5, 1]) assert.ok(Math.abs(fromNorm(lin, toNorm(lin, v)) - v) < 1e-9);
});

test("exp curve puts the geometric middle at the center", () => {
  assert.ok(Math.abs(toNorm(exp, Math.sqrt(100 * 5000)) - 0.5) < 1e-9);
  assert.equal(formatValue(exp, fromNorm(exp, 1)), "5000");
});

test("step snaps from min and clamps", () => {
  const k = { min: 0.1, max: 1, curve: "lin" as const, step: 0.2, precision: 1 };
  assert.equal(formatValue(k, fromNorm(k, 0.5)), "0.5");
  assert.equal(fromNorm(k, 2), 1); // 範囲外は max に丸める
});

test("format trims trailing zeros", () => {
  assert.equal(formatValue({ precision: 3 }, 0.25), "0.25");
  assert.equal(formatValue({ precision: 0 }, 799.6), "800");
  assert.equal(formatValue({ precision: 2 }, -0.001), "0");
});
