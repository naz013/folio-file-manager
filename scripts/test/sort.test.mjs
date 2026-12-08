import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULT_SORT, formatSort, parseSort } from "../../src/lib/sort.ts";

test("formatSort encodes non-default sorts and leaves the default empty", () => {
  assert.equal(formatSort({ key: "name", desc: false }), "");
  assert.equal(formatSort({ key: "name", desc: true }), "name:desc");
  assert.equal(formatSort({ key: "modified", desc: true }), "modified:desc");
  assert.equal(formatSort({ key: "modified", desc: false }), "modified:asc");
  assert.equal(formatSort({ key: "size", desc: true }), "size:desc");
  assert.equal(formatSort({ key: "size", desc: false }), "size:asc");
});

test("parseSort round-trips every sort state and falls back on missing or invalid input", () => {
  for (const key of ["name", "modified", "size"]) {
    for (const desc of [false, true]) {
      const state = { key, desc };
      assert.deepEqual(parseSort(formatSort(state)), state);
    }
  }
  assert.deepEqual(parseSort("name:asc"), DEFAULT_SORT);
  assert.deepEqual(parseSort(undefined), DEFAULT_SORT);
  assert.deepEqual(parseSort(""), DEFAULT_SORT);
  assert.deepEqual(parseSort("unknown:desc"), DEFAULT_SORT);
  assert.deepEqual(parseSort("size:sideways"), DEFAULT_SORT);
  assert.deepEqual(parseSort("size"), DEFAULT_SORT);
});
