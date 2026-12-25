import assert from "node:assert/strict";
import { test } from "node:test";
import { frecencyBoost, fuzzyScore, scorePaletteMatch } from "../../src/lib/palette.ts";

test("frecencyBoost is monotonic, bounded, and safe on non-positive inputs", () => {
  assert.equal(frecencyBoost(0), 0);
  assert.equal(frecencyBoost(-5), 0);
  assert.equal(frecencyBoost(Number.NaN), 0);
  assert.ok(frecencyBoost(10) > frecencyBoost(2));
  assert.ok(frecencyBoost(10_000) <= 4.0);
});

test("scorePaletteMatch matches folder names and full paths with label preference", () => {
  const labelHit = scorePaletteMatch("fol", "folio", "C:\\Code\\folio");
  const pathHit = scorePaletteMatch("fol", "docs", "C:\\folio\\docs");
  assert.ok(labelHit !== null);
  assert.ok(pathHit !== null);
  assert.ok(labelHit > pathHit);
  assert.ok(scorePaletteMatch("cfol", "folio", "C:\\Code\\folio") !== null);
  assert.equal(scorePaletteMatch("zzz", "folio", "C:\\Code\\folio"), null);
  assert.ok(fuzzyScore("fol", "folio") !== null);
});
