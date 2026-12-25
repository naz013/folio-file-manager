import assert from "node:assert/strict";
import test from "node:test";
import { flattenTree } from "../../src/lib/treeList.ts";

const dir = (path) => ({ path, isDir: true });
const file = (path) => ({ path, isDir: false });

test("flattenTree passes roots through unchanged when nothing is expanded", () => {
  const roots = [dir("/a"), file("/b.txt")];
  const res = flattenTree(roots, new Set(), {}, (xs) => [...xs]);
  assert.deepEqual(
    res.entries.map((e) => e.path),
    ["/a", "/b.txt"],
  );
  assert.equal(Object.keys(res.depths).length, 0);
  assert.equal(Object.keys(res.parents).length, 0);
});

test("flattenTree inserts nested children with depths and parent links", () => {
  const roots = [dir("/a"), file("/z.txt")];
  const children = {
    "/a": [dir("/a/sub"), file("/a/one.txt")],
    "/a/sub": [file("/a/sub/deep.txt")],
  };
  const expanded = new Set(["/a", "/a/sub"]);
  const res = flattenTree(roots, expanded, children, (xs) => [...xs]);
  assert.deepEqual(
    res.entries.map((e) => e.path),
    ["/a", "/a/sub", "/a/sub/deep.txt", "/a/one.txt", "/z.txt"],
  );
  assert.equal(res.depths["/a"], undefined);
  assert.equal(res.depths["/a/sub"], 1);
  assert.equal(res.depths["/a/sub/deep.txt"], 2);
  assert.equal(res.parents["/a/sub"], "/a");
  assert.equal(res.parents["/a/sub/deep.txt"], "/a/sub");
});

test("flattenTree guards against cyclic folder references", () => {
  const roots = [dir("/loop")];
  const children = { "/loop": [dir("/loop")] };
  const res = flattenTree(roots, new Set(["/loop"]), children, (xs) => [...xs]);
  assert.deepEqual(
    res.entries.map((e) => e.path),
    ["/loop", "/loop"],
  );
});
