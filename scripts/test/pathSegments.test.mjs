import assert from "node:assert/strict";
import { test } from "node:test";
import { parentOf, pathSegments } from "../../src/lib/paths.ts";

test("parentOf preserves UNC root and verbatim prefixes", () => {
  assert.equal(parentOf("\\\\server\\share\\docs\\report.pdf"), "\\\\server\\share\\docs");
  assert.equal(parentOf("\\\\server\\share\\report.pdf"), "\\\\server\\share");
  assert.equal(parentOf("\\\\server\\share"), null);
  assert.equal(parentOf("\\\\?\\C:\\dir\\file.txt"), "\\\\?\\C:\\dir");
  assert.equal(parentOf("\\\\?\\C:\\file.txt"), "\\\\?\\C:\\");
  assert.equal(
    parentOf("\\\\?\\UNC\\server\\share\\docs\\a.txt"),
    "\\\\?\\UNC\\server\\share\\docs",
  );
});

test("pathSegments handles Windows drives, POSIX roots, and UNC shares", () => {
  assert.deepEqual(pathSegments("C:\\Users\\me"), [
    { name: "C:", path: "C:\\" },
    { name: "Users", path: "C:\\Users" },
    { name: "me", path: "C:\\Users\\me" },
  ]);
  assert.deepEqual(pathSegments("/home/me"), [
    { name: "home", path: "/home" },
    { name: "me", path: "/home/me" },
  ]);
  assert.deepEqual(pathSegments("\\\\nas\\media\\photos"), [
    { name: "\\\\nas\\media", path: "\\\\nas\\media" },
    { name: "photos", path: "\\\\nas\\media\\photos" },
  ]);
});
