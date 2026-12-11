import assert from "node:assert/strict";
import { test } from "node:test";
import { matches, pastedHash } from "../../src/lib/checksum.ts";

const sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const sha1 = "a9993e364706816aba3e25717850c26c9cd0d89d";
const md5 = "900150983cd24fb0d6963f7d28e17f72";

test("the length says which kind of hash was pasted", () => {
  assert.deepEqual(pastedHash(sha256), { algorithm: "sha256", hex: sha256 });
  assert.deepEqual(pastedHash(sha1), { algorithm: "sha1", hex: sha1 });
  assert.deepEqual(pastedHash(md5), { algorithm: "md5", hex: md5 });
});

test("capitals, spaces, labels and checksum file lines are read", () => {
  const want = { algorithm: "sha256", hex: sha256 };
  assert.deepEqual(pastedHash(`  ${sha256.toUpperCase()}\n`), want);
  assert.deepEqual(pastedHash(`sha256:${sha256}`), want);
  assert.deepEqual(pastedHash(`${sha256}  setup.exe`), want);
  assert.deepEqual(pastedHash(`${sha256} *setup.exe`), want);
  assert.deepEqual(pastedHash(`SHA256 (setup.exe) = ${sha256}`), want);
});

test("text with no single hash is not guessed at", () => {
  assert.equal(pastedHash(""), null);
  assert.equal(pastedHash("abc123"), null);
  assert.equal(pastedHash(sha256.slice(1)), null);
  assert.equal(pastedHash(`g${sha256.slice(1)}`), null);
  assert.equal(pastedHash(`${md5} ${sha1}`), null);
  assert.deepEqual(pastedHash(`${md5} ${md5.toUpperCase()}`), { algorithm: "md5", hex: md5 });
});

test("a match, a mismatch, and a kind not computed yet", () => {
  const own = { sha256, sha1: null, md5: null };
  assert.equal(matches(pastedHash(sha256), own), true);
  assert.equal(matches(pastedHash("0".repeat(64)), own), false);
  assert.equal(matches(pastedHash(sha1), own), null);
  assert.equal(matches(pastedHash(sha1), { sha256, sha1, md5 }), true);
});
