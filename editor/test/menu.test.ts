// node --test test/menu.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";

// localStorage の代わり
const store = new Map<string, string>();
(globalThis as any).localStorage = {
  getItem: (k: string) => store.get(k) ?? null,
  setItem: (k: string, v: string) => store.set(k, v),
};

const { addRecent, clearRecent, recentFiles, recentLabel, removeRecent } = await import("../src/menu.ts");

test("recent files: newest first, no duplicates, at most 10", () => {
  clearRecent();
  addRecent("/a/one.stater");
  addRecent("/a/two.stater");
  addRecent("/a/one.stater");
  assert.deepEqual(recentFiles(), ["/a/one.stater", "/a/two.stater"]);
  for (let i = 0; i < 12; i++) addRecent(`/x/${i}.stater`);
  assert.equal(recentFiles().length, 10);
  assert.equal(recentFiles()[0], "/x/11.stater");
  removeRecent("/x/11.stater");
  assert.equal(recentFiles()[0], "/x/10.stater");
  assert.deepEqual(clearRecent(), []);
});

test("recent label: file name, then the folder", () => {
  assert.equal(recentLabel("/Users/someone/music/live.stater"), "live.stater — ~/music");
  assert.equal(recentLabel("C:\\songs\\a.stater"), "a.stater — C:/songs");
  assert.equal(recentLabel("x.stater"), "x.stater");
});
