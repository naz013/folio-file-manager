import assert from "node:assert/strict";
import { test } from "node:test";
import {
  GROUP_GAP_Y,
  GROUP_HEADER_H,
  dateCutoffs,
  groupItemTop,
  groupLabelFor,
  layoutGroups,
  orderEntriesByGroup,
  partitionGroups,
} from "../../src/lib/grouping.ts";

test("groupLabelFor classifies kind, size, and modified dates", () => {
  const now = new Date(2026, 6, 15, 14, 0, 0).getTime();
  const cutoffs = dateCutoffs(now);
  const mk = (name, opts = {}) => ({
    name,
    isDir: opts.isDir ?? false,
    size: opts.size ?? 100,
    modified: opts.modified ?? now,
  });

  assert.equal(groupLabelFor(mk("src", { isDir: true }), "kind", cutoffs), "Folders");
  assert.equal(groupLabelFor(mk("photo.png"), "kind", cutoffs), "Images");
  assert.equal(groupLabelFor(mk("main.rs"), "kind", cutoffs), "Code");
  assert.equal(groupLabelFor(mk("notes.pdf"), "kind", cutoffs), "Documents");
  assert.equal(groupLabelFor(mk("mystery.xyz"), "kind", cutoffs), "Other");

  assert.equal(groupLabelFor(mk("empty.txt", { size: 0 }), "size", cutoffs), "Empty (0 B)");
  assert.equal(groupLabelFor(mk("small.txt", { size: 500 }), "size", cutoffs), "Small (< 1 MB)");
  assert.equal(
    groupLabelFor(mk("mid.bin", { size: 5 * 1024 * 1024 }), "size", cutoffs),
    "Medium (1–10 MB)",
  );
  assert.equal(
    groupLabelFor(mk("big.iso", { size: 250 * 1024 * 1024 }), "size", cutoffs),
    "Huge (> 100 MB)",
  );

  assert.equal(groupLabelFor(mk("a.txt", { modified: now - 1000 }), "modified", cutoffs), "Today");
  assert.equal(
    groupLabelFor(
      mk("b.txt", { modified: new Date(2026, 6, 14, 12, 0).getTime() }),
      "modified",
      cutoffs,
    ),
    "Yesterday",
  );
  assert.equal(
    groupLabelFor(mk("c.txt", { modified: new Date(2025, 1, 1).getTime() }), "modified", cutoffs),
    "Older",
  );
});

test("partitionGroups + layoutGroups lays out collapsible sections and computes O(1) item tops", () => {
  const entries = [
    { name: "docs", isDir: true, size: 0, modified: 100 },
    { name: "a.png", isDir: false, size: 10, modified: 100 },
    { name: "b.png", isDir: false, size: 20, modified: 100 },
    { name: "c.rs", isDir: false, size: 30, modified: 100 },
  ];

  const part = partitionGroups(entries, "kind");
  const open = layoutGroups(part, new Set(), 2, 100, 10);
  assert.deepEqual(
    open.sections.map((s) => s.label),
    ["Folders", "Images", "Code"],
  );
  assert.equal(open.sections[0].headerY, 10);
  assert.equal(open.sections[0].itemsY, 10 + GROUP_HEADER_H);
  assert.equal(open.sections[1].headerY, 10 + GROUP_HEADER_H + 100 + GROUP_GAP_Y);
  assert.equal(groupItemTop(open, 1, 2, 100), open.sections[1].itemsY);
  assert.equal(groupItemTop(open, 1, 0, 100), open.sections[1].itemsY);

  const collapsed = layoutGroups(part, new Set(["Images"]), 2, 100, 10);
  assert.equal(collapsed.sections[1].collapsed, true);
  assert.equal(collapsed.sections[1].height, GROUP_HEADER_H + GROUP_GAP_Y);
  assert.equal(groupItemTop(collapsed, 1, 2, 100), collapsed.sections[1].headerY);
  assert.ok(collapsed.totalHeight < open.totalHeight);
});

test("orderEntriesByGroup keeps items contiguous by group while preserving sort order", () => {
  const entries = [
    { name: "z.rs", isDir: false, size: 10, modified: 100 },
    { name: "a.png", isDir: false, size: 10, modified: 100 },
    { name: "docs", isDir: true, size: 0, modified: 100 },
    { name: "b.png", isDir: false, size: 10, modified: 100 },
  ];
  assert.deepEqual(
    orderEntriesByGroup(entries, "kind").map((e) => e.name),
    ["docs", "a.png", "b.png", "z.rs"],
  );
});
