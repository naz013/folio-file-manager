import assert from "node:assert/strict";
import test from "node:test";
import { matchVimKey } from "../../src/lib/vim.ts";

test("matchVimKey maps j/k/h/l, gg/G, and /", () => {
  assert.deepEqual(matchVimKey("j", false, false), { kind: "down", extend: false });
  assert.deepEqual(matchVimKey("J", true, false), { kind: "down", extend: true });
  assert.deepEqual(matchVimKey("k", false, false), { kind: "up", extend: false });
  assert.deepEqual(matchVimKey("h", false, false), { kind: "left" });
  assert.deepEqual(matchVimKey("l", false, false), { kind: "right" });
  assert.deepEqual(matchVimKey("g", false, false), { kind: "wait-g" });
  assert.deepEqual(matchVimKey("g", false, true), { kind: "top", extend: false });
  assert.deepEqual(matchVimKey("G", true, false), { kind: "bottom", extend: false });
  assert.deepEqual(matchVimKey("/", false, false), { kind: "filter" });
  assert.equal(matchVimKey("a", false, false), null);
});
