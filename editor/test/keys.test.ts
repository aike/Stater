// node --test test/keys.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { keyLabel } from "../src/keys.ts";

test("mac: labels stay as written", () => {
  for (const k of ["⌘↵", "⌘⇧↵", "⌃⌘F", "⌘+click", "⌘1"]) assert.equal(keyLabel(k, true), k);
});

test("other platforms: Ctrl, Shift, Enter, and F11 for fullscreen", () => {
  assert.equal(keyLabel("⌘↵", false), "Ctrl+Enter");
  assert.equal(keyLabel("⌘⇧↵", false), "Ctrl+Shift+Enter");
  assert.equal(keyLabel("⌘.", false), "Ctrl+.");
  assert.equal(keyLabel("⌘⇧M", false), "Ctrl+Shift+M");
  assert.equal(keyLabel("⌘1–9 state", false), "Ctrl+1–9 state");
  assert.equal(keyLabel("⌘+click", false), "Ctrl+click");
  assert.equal(keyLabel("⌃⌘F", false), "F11");
  assert.equal(keyLabel("⌘⇧F", false), "Ctrl+Shift+F");
});
