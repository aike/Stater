// node --test test/annotations.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parseAnnotations, toNorm, fromNorm, formatValue } from "../src/widgets/annotations.ts";

const knobs = (t: string) => parseAnnotations(t).filter((a) => a.kind === "knob") as any[];

test("basic knob", () => {
  const t = `.lpf(800 /*@knob 100 5000 curve=exp name=cutoff*/)`;
  const [k] = knobs(t);
  assert.equal(k.id, "cutoff");
  assert.equal(k.value, 800);
  assert.equal(k.curve, "exp");
  assert.equal(t.slice(k.numFrom, k.numTo), "800");
  assert.equal(t.slice(k.from, k.to), "/*@knob 100 5000 curve=exp name=cutoff*/");
});

test("auto ids, decimals, negatives", () => {
  const t = `a(0.5 /*@knob*/) b(-0.25 /*@knob -1 1*/) c(x-0.5 /*@knob 0 1*/) d(.5/*@knob 0 1*/)`;
  const ks = knobs(t);
  assert.deepEqual(ks.map((k) => k.id), ["k0", "k1", "k2", "k3"]);
  assert.deepEqual(ks.map((k) => k.value), [0.5, -0.25, 0.5, 0.5]);
  assert.equal(ks[0].min, 0);
  assert.equal(ks[0].max, 1);
});

test("invalid annotations", () => {
  const a = parseAnnotations(`foo(/*@knob 0 1*/) bar(x1 /*@knob 0 1*/) baz(3 /*@knob 2 2*/)`);
  assert.deepEqual(a.map((x) => x.kind), ["invalid", "invalid", "invalid"]);
});

test("exp with non-positive range falls back to lin", () => {
  const [k] = knobs(`(0 /*@knob 0 10 curve=exp*/)`);
  assert.equal(k.curve, "lin");
});

test("norm round trip & step", () => {
  const k = { min: 20, max: 20000, curve: "exp" as const, step: null };
  for (const v of [20, 200, 2000, 20000]) assert.ok(Math.abs(fromNorm(k, toNorm(k, v)) - v) < 1e-6);
  const s = { min: 0, max: 10, curve: "lin" as const, step: 0.5 };
  assert.equal(fromNorm(s, 0.33), 3.5);
  assert.equal(formatValue(s, 3.5), "3.5");
  assert.equal(formatValue({ min: 0, max: 1, curve: "lin", step: null }, 0.123456), "0.123");
  assert.equal(formatValue({ min: 100, max: 5000, curve: "lin", step: null }, 812.7), "813");
});

test("knobs in Stater example", () => {
  const code = readFileSync(new URL("../../examples/knobs.stater", import.meta.url), "utf8");
  const ks = knobs(code);
  assert.deepEqual(ks.map((k) => k.id), ["freq", "cutoff", "gain"]);
  assert.deepEqual(ks.map((k) => k.value), [110, 800, 0.25]);
});

test("ignore annotations in line comments and strings", () => {
  const t = `// 例: 0.5 /*@knob 0 1*/\ns("a /*@knob 0 1*/ b")\nx(1 /*@knob 0 2*/) // ok`;
  const a = parseAnnotations(t);
  assert.equal(a.length, 1);
  assert.equal(a[0].kind, "knob");
});
