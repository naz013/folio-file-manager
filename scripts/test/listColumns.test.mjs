import assert from "node:assert/strict";
import { test } from "node:test";
import {
  DEFAULT_COL_WIDTHS,
  DEFAULT_LIST_COLUMNS,
  MAX_COL_WIDTH,
  MIN_COL_WIDTH,
  clampColWidth,
  entryKindLabel,
  listGridTemplate,
  readListColumns,
} from "../../src/lib/listColumns.ts";

test("clampColWidth enforces min/max bounds and handles non-finite inputs", () => {
  assert.equal(clampColWidth(10), MIN_COL_WIDTH);
  assert.equal(clampColWidth(999), MAX_COL_WIDTH);
  assert.equal(clampColWidth(145.6), 146);
  assert.equal(clampColWidth(Number.NaN), MIN_COL_WIDTH);
});

test("readListColumns validates and clamps persisted column settings", () => {
  assert.deepEqual(readListColumns(undefined), DEFAULT_LIST_COLUMNS);
  assert.deepEqual(
    readListColumns({
      widths: { kind: 150, modified: 10, size: 800 },
      hidden: ["kind", "bogus", "kind"],
    }),
    {
      widths: { kind: 150, modified: MIN_COL_WIDTH, size: MAX_COL_WIDTH },
      hidden: ["kind"],
    },
  );
  assert.deepEqual(readListColumns({ widths: { kind: "bad" } }).widths, DEFAULT_COL_WIDTHS);
});

test("listGridTemplate builds CSS tracks omitting hidden columns", () => {
  assert.equal(
    listGridTemplate(DEFAULT_LIST_COLUMNS, true),
    "26px minmax(140px, 1fr) 110px 180px 90px",
  );
  assert.equal(
    listGridTemplate(
      { widths: { kind: 120, modified: 200, size: 80 }, hidden: ["modified"] },
      false,
    ),
    "minmax(140px, 1fr) 120px 80px",
  );
});

test("entryKindLabel formats folders, extensions, dotfiles, and plain files", () => {
  assert.equal(entryKindLabel({ name: "src", isDir: true }), "Folder");
  assert.equal(entryKindLabel({ name: "photo.png", isDir: false }), "PNG");
  assert.equal(entryKindLabel({ name: ".gitignore", isDir: false }), "File");
  assert.equal(entryKindLabel({ name: "README", isDir: false }), "File");
});
