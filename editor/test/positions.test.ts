// node --test test/positions.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { ChangeSet } from "@codemirror/state";
import { DocVersions, utf16ToUtf8, utf8ToUtf16 } from "../src/engine/positions.ts";

test("utf-8 <-> utf-16 with multibyte and surrogate pairs", () => {
  const t = "aé日🎵z"; // 1 + 2 + 3 + 4 + 1 bytes; utf-16: 1 + 1 + 1 + 2 + 1
  assert.equal(utf16ToUtf8(t, 0), 0);
  assert.equal(utf16ToUtf8(t, 2), 3);
  assert.equal(utf16ToUtf8(t, 3), 6);
  assert.equal(utf16ToUtf8(t, 5), 10);
  assert.equal(utf16ToUtf8(t, 6), 11);
  for (const p of [0, 1, 2, 3, 5, 6]) assert.equal(utf8ToUtf16(t, utf16ToUtf8(t, p)), p);
});

test("maps a range from an old version through later edits", () => {
  const v = new DocVersions();
  const text = "// 日本語\nstate a {}\n";
  const ver = v.remember(text);
  const from8 = utf16ToUtf8(text, text.indexOf("state"));
  // 先頭に 3 文字挿入
  v.record(ChangeSet.of([{ from: 0, insert: "xyz" }], text.length));
  const r = v.rangeToCurrent({ from: from8, to: from8 + 5 }, ver, "utf-8");
  assert.deepEqual(r, { from: text.indexOf("state") + 3, to: text.indexOf("state") + 8 });
});

test("drops a range whose text was deleted", () => {
  const v = new DocVersions();
  const text = "abcdefgh";
  const ver = v.remember(text);
  v.record(ChangeSet.of([{ from: 1, to: 7 }], text.length));
  assert.equal(v.rangeToCurrent({ from: 3, to: 5 }, ver, "utf-8"), null);
});

test("unknown or too old versions are not mapped", () => {
  const v = new DocVersions();
  assert.equal(v.rangeToCurrent({ from: 0, to: 1 }, 99, "utf-8"), null);
});
