import assert from "node:assert/strict";
import { test } from "node:test";
import { clipboardText, copiedMessage } from "../../src/lib/copyPath.ts";
import { matchShortcutOn } from "../../src/lib/shortcuts.ts";

test("several items are copied one path per line, written as the system writes them", () => {
  assert.equal(
    clipboardText(["C:\\a\\one.txt", "C:/a\\two words.txt"], "path", true),
    "C:\\a\\one.txt\nC:\\a\\two words.txt",
  );
  // A backslash is a letter of a name on a Mac or Linux, and is left alone.
  assert.equal(clipboardText(["/home/me/odd\\name"], "path", false), "/home/me/odd\\name");
});

test("names are copied without their folders", () => {
  assert.equal(clipboardText(["C:\\a\\one.txt", "C:\\a\\b"], "name", true), "one.txt\nb");
  assert.equal(clipboardText(["/home/me/odd\\name"], "name", false), "odd\\name");
});

test("a parent path keeps drive, root and network share, and is written once", () => {
  assert.equal(clipboardText(["C:\\a\\one.txt", "C:\\a\\two.txt"], "parent", true), "C:\\a");
  assert.equal(clipboardText(["C:\\one.txt"], "parent", true), "C:\\");
  assert.equal(clipboardText(["\\\\nas\\share\\one.txt"], "parent", true), "\\\\nas\\share");
  assert.equal(clipboardText(["/one"], "parent", false), "/");
  assert.equal(clipboardText(["/a/one", "/b/two"], "parent", false), "/a\n/b");
});

test("the toast says how much was copied", () => {
  assert.equal(copiedMessage("C:\\a", "path"), "Copied path");
  assert.equal(copiedMessage("a\nb\nc", "name"), "Copied 3 names");
  assert.equal(copiedMessage("/a", "parent"), "Copied parent path");
});

test("Ctrl+Shift+C copies the path, and Ctrl+C still copies the files", () => {
  const press = (shiftKey) => ({
    key: shiftKey ? "C" : "c",
    ctrlKey: true,
    metaKey: false,
    shiftKey,
    altKey: false,
  });
  assert.equal(matchShortcutOn(false, press(true), "files")?.id, "copyPath");
  assert.equal(matchShortcutOn(false, press(false), "files")?.id, "copy");
});
