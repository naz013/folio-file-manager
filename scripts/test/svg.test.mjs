import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const dir = new URL("../../src-tauri/resources/plugins/svg-viewer/", import.meta.url);
const ctx = vm.createContext({ TextDecoder, btoa });
vm.runInContext(readFileSync(new URL("svg.js", dir), "utf8"), ctx);
const { Svg } = ctx;
const plain = (v) => JSON.parse(JSON.stringify(v));
const bytes = (s) => new TextEncoder().encode(s);

test("the root element's size is read, past a declaration, doctype and comments", () => {
  const text = `<?xml version="1.0"?><!-- <svg width="1"> --><!DOCTYPE svg PUBLIC "x" "y">
    <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 12" width='48' height="2in"><path d="M0 0"/></svg>`;
  assert.deepEqual(plain(Svg.info(text)), {
    viewBox: [0, 0, 24, 12],
    width: "48",
    height: "2in",
    widthPx: 48,
    heightPx: 192,
  });
});

test("prefixed roots, comma viewBoxes, percentages and a missing root", () => {
  const i = Svg.info('<s:svg viewBox="1,2,30,40" width="100%">');
  assert.deepEqual(plain(i.viewBox), [1, 2, 30, 40]);
  assert.equal(i.widthPx, null);
  assert.equal(Svg.info("<html><body/></html>"), null);
  assert.equal(Svg.info('<svg viewBox="0 0 0 10">').viewBox, null);
  assert.equal(Svg.info('<svg viewBox="a b c d">').viewBox, null);
});

test("the size drawn: declared, by ratio, from the viewBox, or the browser's", () => {
  const i = (s) => Svg.info(s);
  assert.deepEqual(plain(Svg.drawnSize(i('<svg width="10" height="20">'), 1, 1)), { w: 10, h: 20 });
  assert.deepEqual(plain(Svg.drawnSize(i('<svg viewBox="0 0 4 2" width="40">'), 1, 1)), {
    w: 40,
    h: 20,
  });
  assert.deepEqual(plain(Svg.drawnSize(i('<svg viewBox="0 0 4 2" height="10">'), 1, 1)), {
    w: 20,
    h: 10,
  });
  assert.deepEqual(plain(Svg.drawnSize(i('<svg viewBox="0 0 24 24">'), 1, 1)), { w: 24, h: 24 });
  assert.deepEqual(plain(Svg.drawnSize(i("<svg>"), 80, 60)), { w: 80, h: 60 });
  assert.deepEqual(plain(Svg.drawnSize(i("<svg>"), 0, 0)), { w: 300, h: 150 });
});

test("lengths in other units become pixels; nonsense is null", () => {
  assert.equal(Svg.px("1in"), 96);
  assert.equal(Svg.px("12pt"), 16);
  assert.equal(Svg.px(" 5 "), 5);
  assert.equal(Svg.px("auto"), null);
  assert.equal(Svg.px("50%"), null);
  assert.equal(Svg.px("-3"), null);
  assert.equal(Svg.px(null), null);
});

test("the picture is a data address of the file's own bytes, however large", () => {
  const svg = '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>';
  const url = Svg.dataUrl(bytes(svg));
  assert.match(url, /^data:image\/svg\+xml;base64,[A-Za-z0-9+/=]+$/);
  assert.equal(Buffer.from(url.split(",")[1], "base64").toString(), svg);
  const big = new Uint8Array(200000).fill(65);
  assert.equal(Buffer.from(Svg.base64(big), "base64").length, 200000);
});

test("text decodes as UTF-8 or UTF-16 and loses its byte order mark", () => {
  assert.equal(Svg.decode(bytes("﻿<svg>é</svg>")), "<svg>é</svg>");
  const le = Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from("<svg/>", "utf16le")]);
  assert.equal(Svg.decode(new Uint8Array(le)), "<svg/>");
});

test("fit centres and zooming keeps the point under the pointer still", () => {
  const f = Svg.fit(200, 100, 50, 50, 0);
  assert.equal(f.k, 2);
  assert.deepEqual(plain({ x: f.x, y: f.y }), { x: 50, y: 0 });
  assert.equal(Svg.fit(100, 100, 1, 1, 0).k, 32, "tiny pictures are enlarged only so far");
  assert.deepEqual(plain(Svg.fit(0, 0, 5, 5)), { k: 1, x: 0, y: 0 });
  const t = { k: 1, x: 10, y: 20 };
  const z = Svg.zoomAt(t, 2, 60, 70);
  assert.equal(60 - (60 - z.x) / z.k, 60 - (60 - t.x) / t.k, "picture point under x unchanged");
  assert.equal(70 - (70 - z.y) / z.k, 70 - (70 - t.y) / t.k);
  assert.equal(Svg.zoomAt({ k: 60, x: 0, y: 0 }, 10, 0, 0).k, Svg.MAX_SCALE);
  assert.equal(Svg.zoomAt({ k: 0.03, x: 0, y: 0 }, 0.1, 0, 0).k, Svg.MIN_SCALE);
});

test("the readout names the viewBox and the size drawn", () => {
  const i = Svg.info('<svg viewBox="0 0 24 24" width="48" height="48">');
  assert.equal(
    Svg.describe(i, { w: 48, h: 48 }),
    "viewBox 0 0 24 24 · width 48 · height 48 · drawn at 48 × 48 px",
  );
  assert.equal(Svg.describe(Svg.info("<svg>"), null), "No size declared");
});
