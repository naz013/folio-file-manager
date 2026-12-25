import assert from "node:assert/strict";
import { test } from "node:test";
import { driveForPath, selectionFileBytes } from "../../src/lib/statusBar.ts";

test("selectionFileBytes sums selected file sizes and ignores folders", () => {
  const entries = [
    { path: "C:\\a", isDir: true, size: 0 },
    { path: "C:\\b.txt", isDir: false, size: 1200 },
    { path: "C:\\c.bin", isDir: false, size: 3800 },
  ];
  assert.deepEqual(selectionFileBytes(entries, new Set()), { files: 0, bytes: 0 });
  assert.deepEqual(selectionFileBytes(entries, new Set(["C:\\a"])), { files: 0, bytes: 0 });
  assert.deepEqual(selectionFileBytes(entries, new Set(["C:\\b.txt"]), 1), {
    files: 1,
    bytes: 1200,
  });
  assert.deepEqual(selectionFileBytes(entries, new Set(["C:\\a"]), 0), { files: 0, bytes: 0 });
  assert.deepEqual(selectionFileBytes(entries, new Set(["C:\\a", "C:\\b.txt", "C:\\c.bin"])), {
    files: 2,
    bytes: 5000,
  });
});

test("driveForPath matches longest mount point on Windows and POSIX", () => {
  const winDrives = [
    { path: "C:\\", free: 100, total: 500 },
    { path: "D:\\", free: 200, total: 1000 },
  ];
  assert.equal(driveForPath("c:\\Users\\me\\Docs", winDrives)?.path, "C:\\");
  assert.equal(driveForPath("D:\\Projects", winDrives)?.path, "D:\\");
  assert.equal(driveForPath("E:\\Other", winDrives), null);

  const unixDrives = [
    { path: "/", free: 50, total: 100 },
    { path: "/mnt/data", free: 800, total: 1000 },
  ];
  assert.equal(driveForPath("/mnt/data/photos", unixDrives)?.path, "/mnt/data");
  assert.equal(driveForPath("/home/me", unixDrives)?.path, "/");
});
