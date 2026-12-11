import assert from "node:assert/strict";
import { test } from "node:test";
import {
  LARGE_BYTES,
  NO_QUICK_FILTER,
  isQuickActive,
  kindOf,
  quickMatcher,
  rangeStart,
  toggleKind,
} from "../../src/lib/quickFilter.ts";

const file = (name, extra = {}) => ({
  name,
  path: `C:\\x\\${name}`,
  isDir: false,
  size: 10,
  modified: 0,
  hidden: false,
  ...extra,
});

// Wednesday 2026-12-09, noon.
const NOW = new Date(2026, 11, 9, 12).getTime();

test("kindOf groups by extension, case-insensitively", () => {
  assert.equal(kindOf("a.PNG"), "images");
  assert.equal(kindOf("a.pdf"), "documents");
  assert.equal(kindOf("a.mkv"), "videos");
  assert.equal(kindOf("a.tar.gz"), "archives");
  assert.equal(kindOf("a.exe"), null);
  assert.equal(kindOf(".png"), null);
  assert.equal(kindOf("noext"), null);
});

test("an empty filter matches everything", () => {
  assert.equal(isQuickActive(NO_QUICK_FILTER), false);
  assert.equal(quickMatcher(NO_QUICK_FILTER, NOW)(file("x.bin")), true);
});

test("kinds combine with or, and folders never match a kind", () => {
  const m = quickMatcher({ ...NO_QUICK_FILTER, kinds: ["images", "videos"] }, NOW);
  assert.equal(m(file("a.jpg")), true);
  assert.equal(m(file("a.mp4")), true);
  assert.equal(m(file("a.pdf")), false);
  assert.equal(m(file("pics.jpg", { isDir: true })), false);
});

test("date chips count from midnight today and Monday of this week", () => {
  assert.equal(rangeStart("today", NOW), new Date(2026, 11, 9).getTime());
  assert.equal(rangeStart("week", NOW), new Date(2026, 11, 7).getTime());
  const today = quickMatcher({ ...NO_QUICK_FILTER, date: "today" }, NOW);
  const week = quickMatcher({ ...NO_QUICK_FILTER, date: "week" }, NOW);
  const monday = new Date(2026, 11, 7, 8).getTime();
  assert.equal(today(file("a", { modified: NOW })), true);
  assert.equal(today(file("a", { modified: monday })), false);
  assert.equal(week(file("a", { modified: monday })), true);
  assert.equal(week(file("a", { modified: monday - 86_400_000 })), false);
  assert.equal(week(file("a", { modified: null })), false);
});

test("Sunday belongs to the week that started the Monday before", () => {
  const sunday = new Date(2026, 11, 13, 9).getTime();
  assert.equal(rangeStart("week", sunday), new Date(2026, 11, 7).getTime());
});

test("large means strictly over 100 MB and excludes folders", () => {
  const m = quickMatcher({ ...NO_QUICK_FILTER, large: true }, NOW);
  assert.equal(m(file("a", { size: LARGE_BYTES + 1 })), true);
  assert.equal(m(file("a", { size: LARGE_BYTES })), false);
  assert.equal(m(file("a", { size: LARGE_BYTES + 1, isDir: true })), false);
});

test("groups combine with and", () => {
  const m = quickMatcher({ kinds: ["videos"], date: "today", large: true }, NOW);
  assert.equal(m(file("a.mp4", { size: LARGE_BYTES + 1, modified: NOW })), true);
  assert.equal(m(file("a.mp4", { size: 1, modified: NOW })), false);
});

test("toggleKind adds and removes without mutating", () => {
  const on = toggleKind(NO_QUICK_FILTER, "images");
  assert.deepEqual(on.kinds, ["images"]);
  assert.deepEqual(NO_QUICK_FILTER.kinds, []);
  assert.deepEqual(toggleKind(on, "images").kinds, []);
});
