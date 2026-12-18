// node --test test/stater-lang.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { tokenize } from "../src/lang/stater.ts";

const kinds = (src: string) => tokenize(src).map(([s, k]) => `${s}:${k}`);

test("declarations, namespaces and properties", () => {
  assert.deepEqual(kinds("state intro {\n  loop_bars: 4"), [
    "state:definitionKeyword", "intro:typeName", "{:bracket",
    "loop_bars:keyword", "::punctuation", "4:number",
  ]);
  assert.deepEqual(kinds("osc.saw(freq: 110) |> out"), [
    "osc:namespace", ".:punctuation", "saw:variableName.function", "(:bracket",
    "freq:propertyName", "::punctuation", "110:number", "):bracket", "|>:operator", "out:atom",
  ]);
});

test("literals: rate, time, pitch, rest, string", () => {
  assert.deepEqual(kinds('seq(e2, ~, cs4) rate: 1/16 fadeto(drop, 2bars) sample("a.wav")').filter((k) => !/bracket|separator|punctuation/.test(k)), [
    "seq:variableName.function", "e2:atom", "~:atom", "cs4:atom",
    "rate:keyword", "1/16:number",
    "fadeto:controlKeyword", "drop:variableName", "2bars:unit",
    "sample:variableName.function", '"a.wav":string',
  ]);
});

test("comments, including block comments across lines", () => {
  assert.deepEqual(kinds("// hi\n/* a\nb */ on loop_count >= 4"), [
    "// hi:lineComment", "/* a:comment", "b */:comment",
    "on:keyword", "loop_count:variableName.special", ">=:operator", "4:number",
  ]);
});

test("def lane and its use", () => {
  assert.deepEqual(kinds("def lane bassline(cutoff = 160) {").slice(0, 3), ["def:definitionKeyword", "lane:definitionKeyword", "bassline:typeName"]);
  assert.deepEqual(kinds("lane bass = bassline(cutoff: 90)").slice(0, 4), ["lane:definitionKeyword", "bass:typeName", "=:operator", "bassline:variableName.function"]);
});
