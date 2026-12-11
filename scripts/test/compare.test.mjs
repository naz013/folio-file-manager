import assert from "node:assert/strict";
import { test } from "node:test";
import { countByStatus, noteText, STATUSES, toCopy } from "../../src/lib/compare.ts";

const row = (path, status, more = {}) => ({
  path,
  status,
  isDir: false,
  leftSize: null,
  rightSize: null,
  leftModified: null,
  rightModified: null,
  newer: null,
  note: null,
  ...more,
});

test("rows are counted by status, with every filter present even at zero", () => {
  assert.deepEqual(countByStatus([]), {
    added: 0,
    removed: 0,
    modified: 0,
    identical: 0,
    skipped: 0,
  });
  const counts = countByStatus([row("a", "added"), row("b", "added"), row("c", "skipped")]);
  assert.deepEqual(counts, { added: 2, removed: 0, modified: 0, identical: 0, skipped: 1 });
  assert.deepEqual(STATUSES.map((s) => s.status).sort(), Object.keys(counts).sort());
});

test("copy missing and newer takes what only that side has and what is newer there", () => {
  const rows = [
    row("only-left", "removed"),
    row("only-right", "added"),
    row("newer-left", "modified", { newer: "left" }),
    row("newer-right", "modified", { newer: "right" }),
    row("same-time", "modified"),
    row("same", "identical", { newer: "left" }),
    row("skip", "skipped"),
  ];
  assert.deepEqual(toCopy(rows, "left"), ["only-left", "newer-left"]);
  assert.deepEqual(toCopy(rows, "right"), ["only-right", "newer-right"]);
});

test("copy leaves out links, cloud items, unreadable items and a file facing a folder", () => {
  const noted = ["link", "kind", "cloud", "unreadable"].flatMap((note) => [
    row(`${note}-only-left`, "removed", { note }),
    row(`${note}-only-right`, "added", { note }),
    row(`${note}-newer-left`, "modified", { note, newer: "left" }),
    row(`${note}-newer-right`, "modified", { note, newer: "right" }),
  ]);
  assert.deepEqual(toCopy(noted, "left"), []);
  assert.deepEqual(toCopy(noted, "right"), []);
});

test("a row's note says why, and otherwise which side is newer", () => {
  const text = (status, more) => noteText(row("a", status, more));
  assert.equal(text("identical", { note: "link", newer: "left" }), "Link, not followed");
  assert.equal(text("modified", { note: "kind", newer: "left" }), "Different kinds of item");
  assert.equal(text("skipped", { note: "unreadable" }), "Couldn't be read");
  assert.equal(text("identical", { note: "cloud" }), "Only in the cloud, content not checked");
  assert.equal(text("modified", { note: "cloud" }), "Only in the cloud, content not checked");
  assert.equal(text("added", { note: "cloud" }), "Only in the cloud");
  assert.equal(text("removed", { note: "cloud" }), "Only in the cloud");
  assert.equal(text("skipped", { note: "cloud" }), "Only in the cloud");
  assert.equal(text("modified", { newer: "right" }), "Newer on the right");
  assert.equal(text("modified"), "");
  assert.equal(text("identical", { newer: "left" }), "");
  assert.equal(text("added"), "");
});
