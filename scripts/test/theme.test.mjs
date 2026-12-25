import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { test } from "node:test";
import { ACCENTS, PALETTES, isAccent, isPalette } from "../../src/lib/theme.ts";

/** Relative luminance of a #rrggbb colour per WCAG 2.1. */
function luminance(hex) {
  const n = parseInt(hex.slice(1), 16);
  const chan = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * chan[0] + 0.7152 * chan[1] + 0.0722 * chan[2];
}

function contrast(a, b) {
  const l1 = luminance(a);
  const l2 = luminance(b);
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

/** Extracts `--name: #rrggbb` declarations from the first CSS block matching `selector`. */
function readVars(css, selector) {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const re = new RegExp(`${escaped}\\s*\\{([^}]+)\\}`);
  const match = css.match(re);
  assert.ok(match, `Missing CSS block for ${selector}`);
  const vars = {};
  for (const [, name, value] of match[1].matchAll(/(--[a-z-]+)\s*:\s*(#[0-9a-fA-F]{6})\s*;/g)) {
    vars[name] = value;
  }
  return vars;
}

test("palette and accent guards accept every declared id and reject unknown values", () => {
  for (const p of PALETTES) assert.equal(isPalette(p.id), true);
  for (const a of ACCENTS) assert.equal(isAccent(a.id), true);
  assert.equal(isPalette("neon"), false);
  assert.equal(isAccent("magenta"), false);
  assert.equal(isPalette(null), false);
});

test("every built-in palette meets WCAG AA (>= 4.5:1) contrast in Light and Dark modes", () => {
  const css = fs.readFileSync(path.resolve("src/lib/styles/tokens.css"), "utf8");
  for (const p of PALETTES) {
    const lightSel = p.id === "default" ? ":root" : `:root[data-palette="${p.id}"]`;
    const darkSel =
      p.id === "default"
        ? ':root[data-theme="dark"]'
        : `:root[data-palette="${p.id}"][data-theme="dark"]`;
    for (const [mode, sel] of [
      ["light", lightSel],
      ["dark", darkSel],
    ]) {
      const v = readVars(css, sel);
      for (const bg of ["--bg-window", "--bg-sidebar", "--bg-subtle", "--bg-hover"]) {
        for (const fg of ["--text-primary", "--text-secondary", "--text-tertiary"]) {
          const ratio = contrast(v[fg], v[bg]);
          assert.ok(
            ratio >= 4.5,
            `${p.id} (${mode}) ${fg} on ${bg} contrast ${ratio.toFixed(2)} < 4.5`,
          );
        }
      }
      for (const acc of ["--accent-default", "--accent-hover", "--accent-pressed"]) {
        const ratio = contrast(v["--text-on-accent"], v[acc]);
        assert.ok(
          ratio >= 4.5,
          `${p.id} (${mode}) --text-on-accent on ${acc} contrast ${ratio.toFixed(2)} < 4.5`,
        );
      }
    }
  }
});

test("every accent preset meets WCAG AA (>= 4.5:1) contrast in Light and Dark modes", () => {
  const css = fs.readFileSync(path.resolve("src/lib/styles/tokens.css"), "utf8");
  for (const a of ACCENTS) {
    if (a.id === "auto") continue;
    for (const [mode, sel] of [
      ["light", `:root[data-accent="${a.id}"]`],
      ["dark", `:root[data-accent="${a.id}"][data-theme="dark"]`],
    ]) {
      const v = readVars(css, sel);
      for (const acc of ["--accent-default", "--accent-hover", "--accent-pressed"]) {
        const ratio = contrast(v["--text-on-accent"], v[acc]);
        assert.ok(
          ratio >= 4.5,
          `accent ${a.id} (${mode}) --text-on-accent on ${acc} contrast ${ratio.toFixed(2)} < 4.5`,
        );
      }
    }
  }
});
