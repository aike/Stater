// node --test test/beat-math.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { canonical, nextStep, parseBeat } from "../src/widgets/beat-math.ts";

test("parses steps, offsets and groups", () => {
  const b = parseBeat("x.~X | x...")!;
  assert.equal(canonical(b.steps), "x..Xx...");
  assert.deepEqual(b.offsets, [0, 1, 2, 3, 7, 8, 9, 10]);
  assert.deepEqual([...b.groupEnds], [3]);
});

test("rejects other characters and empty", () => {
  assert.equal(parseBeat("x.o."), null);
  assert.equal(parseBeat("  "), null);
});

test("click and shift-click cycle", () => {
  assert.equal(nextStep(".", false), "x");
  assert.equal(nextStep("X", false), ".");
  assert.equal(nextStep(".", true), "X");
  assert.equal(nextStep("X", true), "x");
});
