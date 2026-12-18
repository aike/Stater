// node --test test/autosave.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { Autosaver, shouldOfferRecovery } from "../src/autosave.ts";

function fakeIO() {
  const log: string[] = [];
  return {
    log,
    io: {
      write: async (p: string | null, t: string) => void log.push(`w ${p}:${t}`),
      remove: async (p: string | null) => void log.push(`rm ${p}`),
    },
  };
}

test("writes only when changed, and clears on save", async () => {
  const { log, io } = fakeIO();
  const a = new Autosaver(io);
  a.setPath("/x.stater");
  await a.flush(); // 変更なし
  a.changed("one");
  await a.flush();
  await a.flush(); // 同じ内容は書かない
  a.changed("two");
  await a.flush();
  await a.clear();
  await a.flush(); // 保存後は書かない
  assert.deepEqual(log, ["w /x.stater:one", "w /x.stater:two", "rm /x.stater"]);
});

test("switching files drops the pending text", async () => {
  const { log, io } = fakeIO();
  const a = new Autosaver(io);
  a.setPath(null);
  a.changed("draft");
  a.setPath("/y.stater");
  await a.flush();
  assert.deepEqual(log, []);
});

test("recovery is offered only for newer, different text", () => {
  assert.equal(shouldOfferRecovery("a", { text: "b", newer: true }), true);
  assert.equal(shouldOfferRecovery("a", { text: "a", newer: true }), false);
  assert.equal(shouldOfferRecovery("a", { text: "b", newer: false }), false);
  assert.equal(shouldOfferRecovery(null, { text: "b", newer: true }), true);
  assert.equal(shouldOfferRecovery("a", null), false);
});
