"use strict";
// What the font viewer needs to know that doesn't touch the page: finding a font's tables in a
// .ttf, .otf, .woff or .woff2 file, reading its names, glyph count and which characters it has,
// and the blocks of characters the overview is made of. Drawing is left to the browser (a FontFace
// made from the file's bytes); this only reads, and every read is bounds-checked because a file's
// contents are untrusted.
(function (root) {
  /** Largest font the page reads, in bytes. A bigger one is not drawn. */
  const MAX_BYTES = 16 * 1024 * 1024;
  /** The sizes of the waterfall, in pixels. */
  const SIZES = [12, 14, 16, 18, 20, 24, 30, 36, 48, 60, 72];

  // The 63 tags a WOFF2 table directory can name by number.
  const WOFF2_TAGS = (
    "cmap head hhea hmtx maxp name OS/2 post cvt  fpgm glyf loca prep CFF  VORG EBDT EBLC gasp " +
    "hdmx kern LTSH PCLT VDMX vhea vmtx BASE GDEF GPOS GSUB EBSC JSTF MATH CBDT CBLC COLR CPAL " +
    "SVG  sbix acnt avar bdat bloc bsln cvar fdsc feat fmtx fvar gvar hsty just lcar mort morx " +
    "opbd prop trak Zapf Silf Glat Gloc Feat Sill"
  ).match(/.{4}(?: |$)/g);

  // Blocks of characters shown in the overview, in the order they are offered.
  const BLOCKS = [
    { id: "basic", name: "Basic Latin", from: 0x20, to: 0x7e },
    { id: "latin1", name: "Latin-1 Supplement", from: 0xa0, to: 0xff },
    { id: "latin-a", name: "Latin Extended-A", from: 0x100, to: 0x17f },
    { id: "latin-b", name: "Latin Extended-B", from: 0x180, to: 0x24f },
    { id: "greek", name: "Greek and Coptic", from: 0x370, to: 0x3ff },
    { id: "cyrillic", name: "Cyrillic", from: 0x400, to: 0x4ff },
    { id: "punct", name: "General Punctuation", from: 0x2000, to: 0x206f },
    { id: "currency", name: "Currency Symbols", from: 0x20a0, to: 0x20cf },
    { id: "letterlike", name: "Letterlike Symbols", from: 0x2100, to: 0x214f },
    { id: "arrows", name: "Arrows", from: 0x2190, to: 0x21ff },
    { id: "math", name: "Mathematical Operators", from: 0x2200, to: 0x22ff },
    { id: "box", name: "Box Drawing and Blocks", from: 0x2500, to: 0x259f },
    { id: "shapes", name: "Geometric Shapes", from: 0x25a0, to: 0x25ff },
    { id: "kana", name: "Hiragana and Katakana", from: 0x3040, to: 0x30ff },
    { id: "cjk", name: "CJK Ideographs", from: 0x4e00, to: 0x9fff },
    { id: "hangul", name: "Hangul Syllables", from: 0xac00, to: 0xd7a3 },
  ];

  /** What kind of font file these bytes start as, or null. */
  function sniff(bytes) {
    if (!bytes || bytes.length < 12) return null;
    const tag = String.fromCharCode(bytes[0], bytes[1], bytes[2], bytes[3]);
    if (tag === "OTTO") return "otf";
    if (tag === "wOFF") return "woff";
    if (tag === "wOF2") return "woff2";
    if (tag === "ttcf") return "ttc";
    if (tag === "true" || (bytes[0] === 0 && bytes[1] === 1 && bytes[2] === 0 && bytes[3] === 0)) {
      return "ttf";
    }
    return null;
  }

  /** The chunks of a file, joined. */
  function concat(chunks) {
    let n = 0;
    for (const c of chunks) n += c.length;
    const out = new Uint8Array(n);
    let at = 0;
    for (const c of chunks) {
      out.set(c, at);
      at += c.length;
    }
    return out;
  }

  const view = (bytes) => new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tagAt = (v, at) =>
    String.fromCharCode(v.getUint8(at), v.getUint8(at + 1), v.getUint8(at + 2), v.getUint8(at + 3));

  /** The table directory of an sfnt (.ttf, .otf): `{ tag: { offset, length } }`. */
  function sfntTables(bytes) {
    const v = view(bytes);
    const count = v.getUint16(4);
    const tables = {};
    for (let i = 0; i < count; i++) {
      const at = 12 + i * 16;
      const offset = v.getUint32(at + 8);
      const length = v.getUint32(at + 12);
      if (offset + length > bytes.length) throw new Error("A table runs past the end of the file");
      tables[tagAt(v, at)] = { data: bytes.subarray(offset, offset + length) };
    }
    return tables;
  }

  /** The table directory of a WOFF; each table is inflated when asked for. */
  function woffTables(bytes, inflate) {
    const v = view(bytes);
    const count = v.getUint16(12);
    const tables = {};
    for (let i = 0; i < count; i++) {
      const at = 44 + i * 20;
      const offset = v.getUint32(at + 4);
      const comp = v.getUint32(at + 8);
      const orig = v.getUint32(at + 12);
      if (offset + comp > bytes.length) throw new Error("A table runs past the end of the file");
      const raw = bytes.subarray(offset, offset + comp);
      tables[tagAt(v, at)] = {
        load: async () => {
          if (comp >= orig) return raw;
          if (!inflate) throw new Error("This browser can't unpack a WOFF table");
          const out = await inflate(raw);
          if (out.length !== orig) throw new Error("A table did not unpack to its stated size");
          return out;
        },
      };
    }
    return tables;
  }

  /** A WOFF2 variable-length number: 7 bits a byte, the high bit says more follow. */
  function base128(bytes, at) {
    let n = 0;
    for (let i = 0; i < 5; i++) {
      if (at.i >= bytes.length) throw new Error("The table directory is cut short");
      const b = bytes[at.i++];
      if (i === 0 && b === 0x80) throw new Error("Bad number in the table directory");
      if (n > 0x1ffffff) throw new Error("Bad number in the table directory");
      n = n * 128 + (b & 0x7f);
      if ((b & 0x80) === 0) return n;
    }
    throw new Error("Bad number in the table directory");
  }

  /** The table directory of a WOFF2; its tables share one Brotli block, unpacked on first use. */
  function woff2Tables(bytes, brotli) {
    const v = view(bytes);
    const count = v.getUint16(12);
    const packedLength = v.getUint32(20);
    const at = { i: 48 };
    const entries = [];
    for (let i = 0; i < count; i++) {
      if (at.i >= bytes.length) throw new Error("The table directory is cut short");
      const flags = bytes[at.i++];
      let tag;
      if ((flags & 0x3f) === 0x3f) {
        if (at.i + 4 > bytes.length) throw new Error("The table directory is cut short");
        tag = tagAt(v, at.i);
        at.i += 4;
      } else {
        tag = WOFF2_TAGS[flags & 0x3f].slice(0, 4);
      }
      const version = flags >> 6;
      const orig = base128(bytes, at);
      const transformed = tag === "glyf" || tag === "loca" ? version === 0 : version !== 0;
      const stored = transformed ? base128(bytes, at) : orig;
      entries.push({ tag, stored, transformed });
    }
    if (at.i + packedLength > bytes.length) throw new Error("The compressed data is cut short");
    const packed = bytes.subarray(at.i, at.i + packedLength);
    let whole = null;
    const unpack = () => {
      whole ??= (async () => {
        if (!brotli) throw new Error("This browser has no Brotli, so it can't unpack a WOFF2 file");
        return brotli(packed);
      })();
      return whole;
    };
    const tables = {};
    let start = 0;
    for (const e of entries) {
      const from = start;
      start += e.stored;
      tables[e.tag] = {
        transformed: e.transformed,
        load: async () => {
          const all = await unpack();
          if (from + e.stored > all.length) throw new Error("A table runs past the unpacked data");
          return all.subarray(from, from + e.stored);
        },
      };
    }
    return tables;
  }

  /** Text of a `name` string: UTF-16 big-endian for Windows and Unicode, Latin-1 for Mac. */
  function nameText(data, platform) {
    let s = "";
    if (platform === 1) {
      for (const b of data) s += String.fromCharCode(b);
    } else {
      for (let i = 0; i + 1 < data.length; i += 2)
        s += String.fromCharCode((data[i] << 8) | data[i + 1]);
    }
    return s.replace(/[\u0000-\u001f\u007f]/g, " ").trim();
  }

  /** The names in a `name` table, by id: `{ 1: "Family", 2: "Regular", … }`. */
  function names(data) {
    const v = view(data);
    const count = v.getUint16(2);
    const base = v.getUint16(4);
    const best = {};
    for (let i = 0; i < count; i++) {
      const at = 6 + i * 12;
      if (at + 12 > data.length) break;
      const platform = v.getUint16(at);
      const language = v.getUint16(at + 4);
      const id = v.getUint16(at + 6);
      const length = v.getUint16(at + 8);
      const from = base + v.getUint16(at + 10);
      if (from + length > data.length) continue;
      // Windows in English first, then any Windows, Unicode, and Mac last.
      const rank = platform === 3 ? (language === 0x409 ? 0 : 1) : platform === 0 ? 2 : 3;
      if (best[id] && best[id].rank <= rank) continue;
      const text = nameText(data.subarray(from, from + length), platform);
      if (text) best[id] = { rank, text };
    }
    const out = {};
    for (const id of Object.keys(best)) out[id] = best[id].text;
    return out;
  }

  /** A lookup from a code point to a glyph number (0 for none) for a `cmap` subtable. */
  function subtable(data, at) {
    const v = view(data);
    const format = v.getUint16(at);
    if (format === 4) {
      const segs = v.getUint16(at + 6) / 2;
      const ends = at + 14;
      const starts = ends + segs * 2 + 2;
      const deltas = starts + segs * 2;
      const ranges = deltas + segs * 2;
      return (cp) => {
        if (cp > 0xffff) return 0;
        let lo = 0;
        let hi = segs - 1;
        while (lo < hi) {
          const mid = (lo + hi) >> 1;
          if (v.getUint16(ends + mid * 2) < cp) lo = mid + 1;
          else hi = mid;
        }
        if (lo >= segs || v.getUint16(starts + lo * 2) > cp) return 0;
        const delta = v.getUint16(deltas + lo * 2);
        const range = v.getUint16(ranges + lo * 2);
        if (range === 0) return (cp + delta) & 0xffff;
        const gAt = ranges + lo * 2 + range + (cp - v.getUint16(starts + lo * 2)) * 2;
        const g = v.getUint16(gAt);
        return g === 0 ? 0 : (g + delta) & 0xffff;
      };
    }
    if (format === 12) {
      const groups = v.getUint32(at + 12);
      const first = at + 16;
      return (cp) => {
        let lo = 0;
        let hi = groups - 1;
        while (lo <= hi) {
          const mid = (lo + hi) >> 1;
          const g = first + mid * 12;
          if (cp < v.getUint32(g)) hi = mid - 1;
          else if (cp > v.getUint32(g + 4)) lo = mid + 1;
          else return v.getUint32(g + 8) + (cp - v.getUint32(g));
        }
        return 0;
      };
    }
    return null;
  }

  /** `has(codePoint)` for a `cmap` table, or null when no Unicode subtable could be read. */
  function coverage(data) {
    const v = view(data);
    const count = v.getUint16(2);
    const lookups = [];
    for (let i = 0; i < count; i++) {
      const at = 4 + i * 8;
      const platform = v.getUint16(at);
      const encoding = v.getUint16(at + 2);
      const unicode = platform === 0 || (platform === 3 && (encoding === 1 || encoding === 10));
      if (!unicode) continue;
      const offset = v.getUint32(at + 4);
      if (offset >= data.length) continue;
      try {
        const f = subtable(data, offset);
        if (f) lookups.push(f);
      } catch {
        // A subtable that can't be read is skipped; the others may still do.
      }
    }
    if (!lookups.length) return null;
    return (cp) => {
      for (const f of lookups) {
        try {
          if (f(cp) > 0) return true;
        } catch {
          // Past the end of the table: no glyph there.
        }
      }
      return false;
    };
  }

  /**
   * Reads a font's names, glyph count and character coverage.
   * `tools` may give `inflate(bytes)` for WOFF and `brotli(bytes)` for WOFF2 (each returns a
   * promise of the unpacked bytes). Resolves to
   * `{ kind, info: { family, style, fullName, postscript, version, glyphs, outlines, tables },
   * has, notes }`; a part that can't be read is left null with a note.
   */
  async function read(bytes, tools = {}) {
    const kind = sniff(bytes);
    if (!kind) throw new Error("This is not a font file");
    if (kind === "ttc") throw new Error("Font collections (.ttc) are not supported");
    let tables;
    try {
      if (kind === "woff") tables = woffTables(bytes, tools.inflate);
      else if (kind === "woff2") tables = woff2Tables(bytes, tools.brotli);
      else tables = sfntTables(bytes);
    } catch (e) {
      if (e instanceof RangeError) throw new Error("The font's table directory is cut short");
      throw e;
    }
    const notes = [];
    const get = async (tag) => {
      const t = tables[tag];
      if (!t) return null;
      if (t.transformed) return null;
      try {
        return t.data ?? (await t.load());
      } catch (e) {
        notes.push(`${tag}: ${e.message}`);
        return null;
      }
    };
    const info = {
      family: null,
      style: null,
      fullName: null,
      postscript: null,
      version: null,
      glyphs: null,
      outlines: tables["CFF "] || tables["CFF2"] ? "CFF" : tables.glyf ? "TrueType" : null,
      tables: Object.keys(tables).length,
    };
    const nameData = await get("name");
    if (nameData) {
      try {
        const n = names(nameData);
        info.family = n[16] ?? n[1] ?? null;
        info.style = n[17] ?? n[2] ?? null;
        info.fullName = n[4] ?? null;
        info.version = n[5] ?? null;
        info.postscript = n[6] ?? null;
      } catch {
        notes.push("The font's names could not be read");
      }
    }
    const maxp = await get("maxp");
    if (maxp && maxp.length >= 6) info.glyphs = view(maxp).getUint16(4);
    let has = null;
    const cmap = await get("cmap");
    if (cmap && cmap.length >= 4) {
      try {
        has = coverage(cmap);
      } catch {
        notes.push("The font's character map could not be read");
      }
    }
    return { kind, info, has, notes };
  }

  /** The code points of a block the font has, at most `limit`, and how many it has in all. */
  function inBlock(has, block, limit = 1024) {
    const chars = [];
    let total = 0;
    for (let cp = block.from; cp <= block.to; cp++) {
      if (!has(cp)) continue;
      total++;
      if (chars.length < limit) chars.push(cp);
    }
    return { chars, total, size: block.to - block.from + 1 };
  }

  /** Keeps a sample from growing without end and from holding control characters. */
  function cleanSample(text, max = 400) {
    return String(text ?? "")
      .replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, "")
      .slice(0, max);
  }

  const api = {
    MAX_BYTES,
    SIZES,
    BLOCKS,
    sniff,
    concat,
    read,
    inBlock,
    cleanSample,
    names,
    coverage,
  };
  root.Font = api;
})(typeof globalThis !== "undefined" ? globalThis : this);
