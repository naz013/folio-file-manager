import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";
import zlib from "node:zlib";

const dir = new URL("../../src-tauri/resources/plugins/font-viewer/", import.meta.url);
const ctx = vm.createContext({});
vm.runInContext(readFileSync(new URL("font.js", dir), "utf8"), ctx);
const { Font } = ctx;
const plain = (v) => JSON.parse(JSON.stringify(v));

// ---- A tiny font made of just the tables the viewer reads ----

const u16 = (n) => [(n >> 8) & 255, n & 255];
const u32 = (n) => [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];
const ascii = (s) => [...s].map((c) => c.charCodeAt(0));
const utf16 = (s) => [...s].flatMap((c) => u16(c.charCodeAt(0)));

function nameTable(entries) {
  const strings = [];
  const records = [];
  for (const [platform, language, id, text] of entries) {
    const data = platform === 1 ? ascii(text) : utf16(text);
    records.push([
      ...u16(platform),
      ...u16(platform === 1 ? 0 : 1),
      ...u16(language),
      ...u16(id),
      ...u16(data.length),
      ...u16(strings.length),
    ]);
    strings.push(...data);
  }
  return Uint8Array.from([
    ...u16(0),
    ...u16(records.length),
    ...u16(6 + records.length * 12),
    ...records.flat(),
    ...strings,
  ]);
}

// cmap with a format 4 subtable for A–C (glyphs 1–3, by delta) and a format 12 one for U+1F600.
function cmapTable() {
  const f4 = [
    ...u16(4),
    ...u16(32),
    ...u16(0),
    ...u16(4),
    ...u16(0),
    ...u16(0),
    ...u16(0),
    ...u16(0x43),
    ...u16(0xffff),
    ...u16(0),
    ...u16(0x41),
    ...u16(0xffff),
    ...u16((1 - 0x41) & 0xffff),
    ...u16(1),
    ...u16(0),
    ...u16(0),
  ];
  f4.splice(2, 2, ...u16(f4.length));
  const f12 = [
    ...u16(12),
    ...u16(0),
    ...u32(28),
    ...u32(0),
    ...u32(1),
    ...u32(0x1f600),
    ...u32(0x1f601),
    ...u32(10),
  ];
  const head = [...u16(0), ...u16(2)];
  const o4 = 4 + 16;
  const o12 = o4 + f4.length;
  return Uint8Array.from([
    ...head,
    ...u16(3),
    ...u16(1),
    ...u32(o4),
    ...u16(3),
    ...u16(10),
    ...u32(o12),
    ...f4,
    ...f12,
  ]);
}

const maxp = Uint8Array.from([...u32(0x00005000), ...u16(321)]);
const tablesOf = () => ({
  cmap: cmapTable(),
  maxp,
  name: nameTable([
    [1, 0, 1, "Mac Family"],
    [3, 0x409, 1, "Test Sans"],
    [3, 0x409, 2, "Regular"],
    [3, 0x409, 16, "Test Sans Display"],
    [3, 0x409, 17, "Bold Italic"],
    [3, 0x409, 4, "Test Sans Display Bold Italic"],
    [3, 0x409, 5, "Version 1.2"],
    [3, 0x409, 6, "TestSans-BoldItalic"],
  ]),
  glyf: Uint8Array.from([0, 0, 0, 0]),
});

const pad4 = (a) => [...a, ...new Array((4 - (a.length % 4)) % 4).fill(0)];

function sfnt(tables, flavor = [0, 1, 0, 0]) {
  const tags = Object.keys(tables);
  let at = 12 + tags.length * 16;
  const dir = [];
  const body = [];
  for (const t of tags) {
    dir.push(...ascii(t), ...u32(0), ...u32(at), ...u32(tables[t].length));
    const p = pad4(tables[t]);
    body.push(...p);
    at += p.length;
  }
  return Uint8Array.from([
    ...flavor,
    ...u16(tags.length),
    ...u16(0),
    ...u16(0),
    ...u16(0),
    ...dir,
    ...body,
  ]);
}

function woff(tables) {
  const tags = Object.keys(tables);
  let at = 44 + tags.length * 20;
  const dir = [];
  const body = [];
  for (const t of tags) {
    const z = zlib.deflateSync(Buffer.from(tables[t]));
    const useZ = z.length < tables[t].length;
    const data = useZ ? [...z] : [...tables[t]];
    dir.push(...ascii(t), ...u32(at), ...u32(data.length), ...u32(tables[t].length), ...u32(0));
    const p = pad4(data);
    body.push(...p);
    at += p.length;
  }
  const head = [...ascii("wOFF"), 0, 1, 0, 0, ...u32(at), ...u16(tags.length), ...u16(0)];
  const fill = new Array(44 - head.length).fill(0);
  return Uint8Array.from([...head, ...fill, ...dir, ...body]);
}

const TAG_INDEX = { cmap: 0, maxp: 4, name: 5 };
function woff2(tables, { transformGlyf = true } = {}) {
  const tags = Object.keys(tables);
  const dir = [];
  const packed = [];
  for (const t of tags) {
    const len = tables[t].length;
    const base128 = (n) => (n < 128 ? [n] : [0x80 | (n >> 7), n & 0x7f]);
    if (t === "glyf") {
      // glyf is transformed unless its version says otherwise: version 0 = transformed.
      dir.push(
        10 | (transformGlyf ? 0 : 3 << 6),
        ...base128(len),
        ...(transformGlyf ? base128(len) : []),
      );
    } else {
      dir.push(TAG_INDEX[t], ...base128(len));
    }
    packed.push(...tables[t]);
  }
  const z = zlib.brotliCompressSync(Buffer.from(packed));
  const head = [
    ...ascii("wOF2"),
    0,
    1,
    0,
    0,
    ...u32(0),
    ...u16(tags.length),
    ...u16(0),
    ...u32(0),
    ...u32(z.length),
  ];
  const fill = new Array(48 - head.length).fill(0);
  return Uint8Array.from([...head, ...fill, ...dir, ...z]);
}

const tools = {
  inflate: async (b) => new Uint8Array(zlib.inflateSync(Buffer.from(b))),
  brotli: async (b) => new Uint8Array(zlib.brotliDecompressSync(Buffer.from(b))),
};

const expectInfo = {
  family: "Test Sans Display",
  style: "Bold Italic",
  fullName: "Test Sans Display Bold Italic",
  postscript: "TestSans-BoldItalic",
  version: "Version 1.2",
  glyphs: 321,
  outlines: "TrueType",
};

test("file kinds are told by their first bytes", () => {
  assert.equal(Font.sniff(sfnt(tablesOf())), "ttf");
  assert.equal(Font.sniff(sfnt(tablesOf(), ascii("OTTO"))), "otf");
  assert.equal(Font.sniff(woff(tablesOf())), "woff");
  assert.equal(Font.sniff(woff2(tablesOf())), "woff2");
  assert.equal(Font.sniff(Uint8Array.from([...ascii("ttcf"), ...new Array(20).fill(0)])), "ttc");
  assert.equal(Font.sniff(new TextEncoder().encode("<svg xmlns='x'></svg>")), null);
  assert.equal(Font.sniff(new Uint8Array(3)), null);
});

test("a .ttf's names, glyph count and characters are read; the typographic names win", async () => {
  const f = await Font.read(sfnt(tablesOf()));
  assert.equal(f.kind, "ttf");
  assert.deepEqual(plain({ ...f.info, tables: 0 }), { ...expectInfo, tables: 0 });
  assert.equal(f.info.tables, 4);
  assert.equal(f.has(0x41), true);
  assert.equal(f.has(0x43), true);
  assert.equal(f.has(0x44), false);
  assert.equal(f.has(0x40), false);
  assert.equal(f.has(0x1f600), true);
  assert.equal(f.has(0x1f602), false);
});

test("a CFF font is reported as such", async () => {
  const t = tablesOf();
  delete t.glyf;
  t["CFF "] = Uint8Array.from([1, 0, 4, 1]);
  const f = await Font.read(sfnt(t, ascii("OTTO")));
  assert.equal(f.kind, "otf");
  assert.equal(f.info.outlines, "CFF");
});

test("a .woff is read through its inflated tables", async () => {
  const f = await Font.read(woff(tablesOf()), tools);
  assert.equal(f.kind, "woff");
  assert.equal(f.info.family, expectInfo.family);
  assert.equal(f.info.glyphs, 321);
  assert.equal(f.has(0x42), true);
  assert.deepEqual(plain(f.notes), []);
});

test("a .woff without a way to inflate still opens, with a note", async () => {
  const f = await Font.read(woff(tablesOf()), {});
  assert.equal(f.info.glyphs, 321); // maxp is stored as is: it is smaller than its deflate
  assert.equal(f.has, null);
  assert.ok(f.notes.length > 0);
});

test("a .woff2's untransformed tables are read; its transformed glyf is left alone", async () => {
  const f = await Font.read(woff2(tablesOf()), tools);
  assert.equal(f.kind, "woff2");
  assert.equal(f.info.family, expectInfo.family);
  assert.equal(f.info.style, "Bold Italic");
  assert.equal(f.info.glyphs, 321);
  assert.equal(f.info.outlines, "TrueType");
  assert.equal(f.has(0x1f601), true);
  assert.equal(f.has(0x44), false);
});

test("a .woff2 without Brotli keeps what it can and says why", async () => {
  const f = await Font.read(woff2(tablesOf()), {});
  assert.equal(f.info.family, null);
  assert.equal(f.info.glyphs, null);
  assert.equal(f.has, null);
  assert.ok(f.notes.some((n) => n.includes("Brotli")));
});

test("the WOFF2 tag table has all 63 numbered tags", () => {
  // A directory entry numbered 62 must resolve (Sill) without reading past the table.
  const t = Uint8Array.from([...ascii("wOF2"), ...new Array(44).fill(0), 62, 0]);
  const v = new DataView(t.buffer);
  v.setUint16(12, 1);
  v.setUint32(20, 0);
  return Font.read(t, tools).then((f) => assert.equal(f.info.tables, 1));
});

test("what is not a font, or is cut short, is an error and not a crash", async () => {
  await assert.rejects(Font.read(new TextEncoder().encode("hello, this is text")), /not a font/);
  const cut = sfnt(tablesOf()).slice(0, 40);
  await assert.rejects(Font.read(cut), /./);
  const ttc = Uint8Array.from([...ascii("ttcf"), ...new Array(20).fill(0)]);
  await assert.rejects(Font.read(ttc), /collections/);
});

test("a hostile name table (out-of-range offsets) gives no names and no throw", async () => {
  const t = tablesOf();
  const bad = Uint8Array.from([
    ...u16(0),
    ...u16(1),
    ...u16(18),
    ...u16(3),
    ...u16(1),
    ...u16(0x409),
    ...u16(1),
    ...u16(500),
    ...u16(9000),
  ]);
  t.name = bad;
  const f = await Font.read(sfnt(t));
  assert.equal(f.info.family, null);
});

test("a hostile cmap (offset past the end) leaves coverage unknown", async () => {
  const t = tablesOf();
  t.cmap = Uint8Array.from([...u16(0), ...u16(1), ...u16(3), ...u16(1), ...u32(9999)]);
  const f = await Font.read(sfnt(t));
  assert.equal(f.has, null);
});

test("a block lists the characters the font has, capped, with the full count", async () => {
  const f = await Font.read(sfnt(tablesOf()));
  const basic = Font.BLOCKS.find((b) => b.id === "basic");
  const r = Font.inBlock(f.has, basic);
  assert.deepEqual(plain(r.chars), [0x41, 0x42, 0x43]);
  assert.equal(r.total, 3);
  assert.equal(r.size, 95);
  const capped = Font.inBlock(() => true, basic, 10);
  assert.equal(capped.chars.length, 10);
  assert.equal(capped.total, 95);
});

test("blocks don't overlap, are in order and the sizes are ascending", () => {
  let last = 0;
  for (const b of Font.BLOCKS) {
    assert.ok(b.from > last, b.id);
    assert.ok(b.to >= b.from, b.id);
    last = b.to;
  }
  const sizes = plain(Font.SIZES);
  assert.deepEqual(
    sizes,
    [...sizes].sort((a, b) => a - b),
  );
  assert.equal(sizes[0], 12);
  assert.equal(sizes.at(-1), 72);
});

test("sample text loses control characters and is capped", () => {
  assert.equal(Font.cleanSample("a\u0000b\u0007c\td\ne"), "abc\td\ne");
  assert.equal(Font.cleanSample("x".repeat(1000)).length, 400);
  assert.equal(Font.cleanSample(null), "");
});

test("chunks are joined in order", () => {
  const j = Font.concat([Uint8Array.of(1, 2), Uint8Array.of(), Uint8Array.of(3)]);
  assert.deepEqual([...j], [1, 2, 3]);
});

test("the page reads only with readBytes, and never fetches or writes", () => {
  const page = readFileSync(new URL("index.html", dir), "utf8");
  const manifest = JSON.parse(readFileSync(new URL("plugin.json", dir), "utf8"));
  assert.deepEqual(manifest.permissions, ["read"]);
  assert.deepEqual(manifest.previews[0].extensions, ["ttf", "otf", "woff", "woff2"]);
  assert.match(page, /"readBytes"/);
  assert.doesNotMatch(
    page,
    /fetch\(|XMLHttpRequest|innerHTML|insertAdjacentHTML|document\.write|eval\(/,
  );
  assert.doesNotMatch(page, /url\(|@font-face|src=["']https?:/);
});
