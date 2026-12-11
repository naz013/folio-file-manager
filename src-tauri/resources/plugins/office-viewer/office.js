"use strict";
// What the office viewer needs to know that doesn't touch the page: opening the ZIP container of
// a .docx, .xlsx, .pptx, .odt or .ods file, reading its XML and turning it into plain data (blocks
// of text, tables, slides). It never builds HTML: the page puts every string on the screen with
// textContent. A file's contents are untrusted, so every read is bounds-checked, every size is
// capped (a small ZIP can unpack to a huge one) and entities other than the five standard ones and
// numeric references are never expanded.
(function (root) {
  /** Largest file the page reads, in bytes. A bigger one is not opened. */
  const MAX_BYTES = 16 * 1024 * 1024;
  /** Largest single part (an XML file) after unpacking. */
  const MAX_PART = 24 * 1024 * 1024;
  /** Most that unpacking one document may produce, over all its parts. */
  const MAX_TOTAL = 64 * 1024 * 1024;
  /** Most elements one XML part may hold. */
  const MAX_NODES = 1000000;
  const MAX_DEPTH = 256;
  const MAX_ROWS = 20000;
  const MAX_COLS = 256;
  const MAX_CELLS = 500000;
  const MAX_BLOCKS = 20000;
  const MAX_SLIDES = 500;
  const MAX_TEXT = 20000;
  const MAX_TABLE_ROWS = 2000;
  const MAX_ENTRIES = 20000;

  const EXTENSIONS = ["docx", "xlsx", "pptx", "odt", "ods"];

  // ---- ZIP ----

  const utf8 = new TextDecoder("utf-8");

  /** The entries of a ZIP file, by name: { method, flags, csize, usize, offset }. */
  function readZip(bytes) {
    if (bytes.length < 22) throw new Error("This is not a ZIP-based document.");
    const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const min = Math.max(0, bytes.length - 22 - 65535);
    let e = bytes.length - 22;
    for (; e >= min; e--) if (dv.getUint32(e, true) === 0x06054b50) break;
    if (e < min) throw new Error("This is not a ZIP-based document.");
    const count = dv.getUint16(e + 10, true);
    const cdSize = dv.getUint32(e + 12, true);
    const cdOff = dv.getUint32(e + 16, true);
    if (count === 0xffff || cdSize === 0xffffffff || cdOff === 0xffffffff) {
      throw new Error("ZIP64 documents are not supported.");
    }
    if (count > MAX_ENTRIES) throw new Error("The document holds too many parts.");
    const entries = new Map();
    let p = cdOff;
    for (let i = 0; i < count; i++) {
      if (p + 46 > bytes.length || dv.getUint32(p, true) !== 0x02014b50) {
        throw new Error("The document's directory is damaged.");
      }
      const flags = dv.getUint16(p + 8, true);
      const method = dv.getUint16(p + 10, true);
      const csize = dv.getUint32(p + 20, true);
      const usize = dv.getUint32(p + 24, true);
      const n = dv.getUint16(p + 28, true);
      const x = dv.getUint16(p + 30, true);
      const c = dv.getUint16(p + 32, true);
      const offset = dv.getUint32(p + 42, true);
      if (p + 46 + n + x + c > bytes.length)
        throw new Error("The document's directory is damaged.");
      const name = utf8.decode(bytes.subarray(p + 46, p + 46 + n));
      if (!entries.has(name)) entries.set(name, { method, flags, csize, usize, offset });
      p += 46 + n + x + c;
    }
    return entries;
  }

  /** One part's bytes, unpacked, never more than `max` of them. */
  async function readPart(bytes, entry, inflate, max) {
    if (entry.flags & 1) throw new Error("Encrypted documents cannot be previewed.");
    const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const at = entry.offset;
    if (at + 30 > bytes.length || dv.getUint32(at, true) !== 0x04034b50) {
      throw new Error("The document is damaged.");
    }
    const start = at + 30 + dv.getUint16(at + 26, true) + dv.getUint16(at + 28, true);
    const end = start + entry.csize;
    if (end > bytes.length) throw new Error("The document is damaged.");
    const raw = bytes.subarray(start, end);
    if (entry.method === 0) {
      if (raw.length > max) throw new Error("A part of the document is too large to preview.");
      return raw;
    }
    if (entry.method === 8) {
      if (entry.usize > max) throw new Error("A part of the document is too large to preview.");
      if (!inflate) throw new Error("This browser cannot unpack the document.");
      return inflate(raw, max);
    }
    throw new Error("The document uses a compression this viewer does not know.");
  }

  // ---- XML ----

  const ENTITIES = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };
  function decode(s) {
    if (s.indexOf("&") < 0) return s;
    return s.replace(/&(#x[0-9a-fA-F]{1,6}|#\d{1,7}|amp|lt|gt|quot|apos);/g, (m, g) => {
      if (g[0] !== "#") return ENTITIES[g];
      const cp = g[1] === "x" ? parseInt(g.slice(2), 16) : parseInt(g.slice(1), 10);
      if (cp === 0 || cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)) return "�";
      return String.fromCodePoint(cp);
    });
  }

  const local = (name) => {
    const i = name.indexOf(":");
    return i < 0 ? name : name.slice(i + 1);
  };

  /**
   * An element tree: { name (without prefix), attrs (full names), kids }, where a kid is an
   * element or a string. DOCTYPEs, comments and processing instructions are skipped.
   */
  function parseXml(src) {
    const rootEl = { name: "#root", attrs: {}, kids: [] };
    const stack = [rootEl];
    let nodes = 0;
    let i = 0;
    const text = (t) => {
      if (t) stack[stack.length - 1].kids.push(t);
    };
    while (i < src.length) {
      const lt = src.indexOf("<", i);
      if (lt < 0) {
        text(decode(src.slice(i)));
        break;
      }
      if (lt > i) text(decode(src.slice(i, lt)));
      if (src.startsWith("<!--", lt)) {
        const e = src.indexOf("-->", lt + 4);
        if (e < 0) throw new Error("The document's XML is damaged.");
        i = e + 3;
      } else if (src.startsWith("<![CDATA[", lt)) {
        const e = src.indexOf("]]>", lt + 9);
        if (e < 0) throw new Error("The document's XML is damaged.");
        text(src.slice(lt + 9, e));
        i = e + 3;
      } else if (src.startsWith("<?", lt)) {
        const e = src.indexOf("?>", lt + 2);
        if (e < 0) throw new Error("The document's XML is damaged.");
        i = e + 2;
      } else if (src.startsWith("<!", lt)) {
        // A DOCTYPE, possibly with an internal subset in brackets. Entities it declares are
        // never expanded.
        let depth = 0;
        let j = lt + 2;
        for (; j < src.length; j++) {
          const ch = src[j];
          if (ch === "[") depth++;
          else if (ch === "]") depth--;
          else if (ch === ">" && depth <= 0) break;
        }
        if (j >= src.length) throw new Error("The document's XML is damaged.");
        i = j + 1;
      } else if (src[lt + 1] === "/") {
        const e = src.indexOf(">", lt + 2);
        if (e < 0) throw new Error("The document's XML is damaged.");
        if (stack.length > 1) stack.pop();
        i = e + 1;
      } else {
        let j = lt + 1;
        let quote = "";
        for (; j < src.length; j++) {
          const ch = src[j];
          if (quote) {
            if (ch === quote) quote = "";
          } else if (ch === '"' || ch === "'") quote = ch;
          else if (ch === ">") break;
        }
        if (j >= src.length) throw new Error("The document's XML is damaged.");
        let inner = src.slice(lt + 1, j);
        const selfClosing = inner.endsWith("/");
        if (selfClosing) inner = inner.slice(0, -1);
        const nm = /^[^\s/>]+/.exec(inner);
        if (!nm) throw new Error("The document's XML is damaged.");
        if (++nodes > MAX_NODES) throw new Error("The document is too large to preview.");
        const el = { name: local(nm[0]), attrs: {}, kids: [] };
        const re = /([^\s=]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
        re.lastIndex = nm[0].length;
        let a;
        while ((a = re.exec(inner))) el.attrs[a[1]] = decode(a[2] ?? a[3]);
        stack[stack.length - 1].kids.push(el);
        if (!selfClosing) {
          if (stack.length >= MAX_DEPTH) throw new Error("The document is nested too deeply.");
          stack.push(el);
        }
        i = j + 1;
      }
    }
    return rootEl;
  }

  const isEl = (k) => typeof k !== "string";
  /** The child elements of `el`, all of them or those called `name`. */
  const kids = (el, name) =>
    el ? el.kids.filter((k) => isEl(k) && (!name || k.name === name)) : [];
  const child = (el, name) =>
    el ? (el.kids.find((k) => isEl(k) && k.name === name) ?? null) : null;
  const attr = (el, name) => (el && el.attrs[name] !== undefined ? el.attrs[name] : null);
  /** All text under `el`, joined. */
  function plain(el) {
    let s = "";
    for (const k of el.kids) s += isEl(k) ? plain(k) : k;
    return s;
  }
  /** A list level or heading level as a whole number from 0 to `max`. */
  const toLevel = (v, max = 8) => Math.max(0, Math.min(max, Math.trunc(Number(v)) || 0));
  const clip = (s) => (s.length > MAX_TEXT ? `${s.slice(0, MAX_TEXT)}…` : s);

  // ---- Opening ----

  /** Resolves a relationship target against the folder of the part it was found in. */
  function resolve(base, target) {
    if (target.startsWith("/")) return target.slice(1);
    const parts = base.split("/");
    parts.pop();
    for (const seg of target.split("/")) {
      if (seg === "..") parts.pop();
      else if (seg && seg !== ".") parts.push(seg);
    }
    return parts.join("/");
  }

  /**
   * A reader over a document's parts. `xml(name)` unpacks and parses a part (null when it is
   * missing); every part counts against the unpacking budget.
   */
  function container(bytes, inflate) {
    const entries = readZip(bytes);
    let budget = MAX_TOTAL;
    return {
      has: (name) => entries.has(name),
      names: () => [...entries.keys()],
      async xml(name) {
        const entry = entries.get(name);
        if (!entry) return null;
        const data = await readPart(bytes, entry, inflate, Math.min(MAX_PART, budget));
        budget -= data.length;
        return parseXml(utf8.decode(data));
      },
    };
  }

  async function relationships(zip, part) {
    const slash = part.lastIndexOf("/");
    const rels = await zip.xml(`${part.slice(0, slash + 1)}_rels/${part.slice(slash + 1)}.rels`);
    const map = new Map();
    if (rels) {
      for (const r of kids(child(rels, "Relationships"), "Relationship")) {
        const id = attr(r, "Id");
        const target = attr(r, "Target");
        if (id && target && attr(r, "TargetMode") !== "External") {
          map.set(id, resolve(part, target));
        }
      }
    }
    return map;
  }

  // ---- Word (.docx) ----

  /** The plain text of a WordprocessingML paragraph or run container. */
  function wordText(el) {
    let s = "";
    for (const k of el.kids) {
      if (!isEl(k)) continue;
      switch (k.name) {
        case "t":
          s += plain(k);
          break;
        case "tab":
          s += "\t";
          break;
        case "br":
        case "cr":
          s += "\n";
          break;
        case "noBreakHyphen":
          s += "-";
          break;
        case "pPr":
        case "rPr":
        case "del":
        case "instrText":
        case "delText":
        case "Fallback":
          break;
        default:
          s += wordText(k);
      }
    }
    return s;
  }

  async function docxStyles(zip) {
    const names = new Map();
    const styles = await zip.xml("word/styles.xml");
    for (const s of kids(child(styles, "styles"), "style")) {
      const id = attr(s, "w:styleId");
      const nm = attr(child(s, "name"), "w:val");
      if (id && nm) names.set(id, nm.toLowerCase());
    }
    return names;
  }

  /** Which (list, level) pairs are numbered, from numbering.xml. */
  async function docxNumbering(zip) {
    const doc = await zip.xml("word/numbering.xml");
    const root = child(doc, "numbering");
    const abstract = new Map();
    for (const a of kids(root, "abstractNum")) {
      const levels = new Map();
      for (const l of kids(a, "lvl")) {
        levels.set(attr(l, "w:ilvl"), attr(child(l, "numFmt"), "w:val"));
      }
      abstract.set(attr(a, "w:abstractNumId"), levels);
    }
    const nums = new Map();
    for (const n of kids(root, "num")) {
      nums.set(attr(n, "w:numId"), attr(child(n, "abstractNumId"), "w:val"));
    }
    return (numId, level) => {
      const levels = abstract.get(nums.get(numId));
      const fmt = levels?.get(level) ?? levels?.get("0");
      return !!fmt && fmt !== "bullet" && fmt !== "none";
    };
  }

  function headingLevel(styleName, styleId, outline) {
    const name = styleName || (styleId || "").toLowerCase();
    const m = /^heading\s*(\d)$/.exec(name);
    if (m) return Math.min(6, Math.max(1, Number(m[1])));
    if (name === "title") return 1;
    if (outline !== null && Number(outline) >= 0 && Number(outline) < 9) {
      return Math.min(6, Math.trunc(Number(outline)) + 1);
    }
    return 0;
  }

  async function openDocx(zip) {
    const doc = await zip.xml("word/document.xml");
    const body = child(child(doc, "document"), "body");
    if (!body) throw new Error("This is not a Word document.");
    const styleNames = await docxStyles(zip);
    const numbered = await docxNumbering(zip);
    const blocks = [];
    let truncated = false;

    const paragraph = (p) => {
      const props = child(p, "pPr");
      const text = clip(wordText(p));
      if (!text.trim()) return null;
      const styleId = attr(child(props, "pStyle"), "w:val");
      const level = headingLevel(
        styleNames.get(styleId),
        styleId,
        attr(child(props, "outlineLvl"), "w:val"),
      );
      if (level) return { type: "heading", level, text };
      const num = child(props, "numPr");
      const numId = attr(child(num, "numId"), "w:val");
      if (num && numId && numId !== "0") {
        const ilvl = attr(child(num, "ilvl"), "w:val") ?? "0";
        return {
          type: "item",
          ordered: numbered(numId, ilvl),
          level: toLevel(ilvl),
          text,
        };
      }
      return { type: "p", text };
    };

    const cellText = (tc) => {
      const out = [];
      for (const k of kids(tc)) {
        if (k.name === "p") out.push(clip(wordText(k)));
        else if (k.name === "tbl") out.push(...tableRows(k).map((r) => r.join(" ")));
      }
      return out.join("\n").trim();
    };
    const tableRows = (tbl) => {
      const rows = [];
      for (const tr of kids(tbl, "tr")) {
        if (rows.length >= MAX_TABLE_ROWS) {
          truncated = true;
          break;
        }
        rows.push(kids(tr, "tc").map(cellText));
      }
      return rows;
    };

    const walk = (el) => {
      for (const k of kids(el)) {
        if (blocks.length >= MAX_BLOCKS) {
          truncated = true;
          return;
        }
        if (k.name === "p") {
          const b = paragraph(k);
          if (b) blocks.push(b);
        } else if (k.name === "tbl") {
          blocks.push({ type: "table", rows: tableRows(k) });
        } else if (k.name === "sdt") {
          walk(child(k, "sdtContent") ?? k);
        }
      }
    };
    walk(body);
    return { kind: "doc", blocks, truncated };
  }

  // ---- OpenDocument text (.odt) ----

  /** Plain text of an ODF text element: spans, spaces, tabs and line breaks. */
  function odfText(el) {
    let s = "";
    for (const k of el.kids) {
      if (!isEl(k)) {
        s += k.replace(/\s+/g, " ");
        continue;
      }
      switch (k.name) {
        case "s":
          s += " ".repeat(Math.min(100, Number(attr(k, "text:c")) || 1));
          break;
        case "tab":
          s += "\t";
          break;
        case "line-break":
          s += "\n";
          break;
        case "note":
        case "annotation":
        case "bookmark":
        case "bookmark-start":
        case "bookmark-end":
          break;
        default:
          s += odfText(k);
      }
    }
    return s;
  }

  /** Names of list styles that number their items. */
  function odfOrderedStyles(...roots) {
    const names = new Set();
    for (const r of roots) {
      for (const st of kids(r, "list-style")) {
        const first = kids(st)[0];
        if (first && first.name === "list-level-style-number") names.add(attr(st, "style:name"));
      }
    }
    return names;
  }

  async function openOdt(zip, content) {
    const body = child(child(content, "document-content"), "body");
    const text = child(body, "text");
    if (!text) throw new Error("This is not an OpenDocument text file.");
    const ordered = odfOrderedStyles(child(child(content, "document-content"), "automatic-styles"));
    const blocks = [];
    let truncated = false;

    const cellText = (cell) => {
      const out = [];
      for (const k of kids(cell)) {
        if (k.name === "p" || k.name === "h") out.push(clip(odfText(k)));
        else if (k.name === "list") out.push(...listText(k));
        else if (k.name === "table") out.push(...tableRows(k).map((r) => r.join(" ")));
      }
      return out.join("\n").trim();
    };
    const tableRows = (tbl) => {
      const rows = [];
      const add = (el) => {
        for (const r of kids(el)) {
          if (rows.length >= MAX_TABLE_ROWS) {
            truncated = true;
            return;
          }
          if (r.name === "table-row") {
            const cells = [];
            for (const c of kids(r)) {
              if (c.name !== "table-cell" && c.name !== "covered-table-cell") continue;
              const t = c.name === "table-cell" ? cellText(c) : "";
              const times = Math.min(
                MAX_COLS,
                Number(attr(c, "table:number-columns-repeated")) || 1,
              );
              for (let i = 0; i < times && cells.length < MAX_COLS; i++) cells.push(t);
            }
            rows.push(cells);
          } else if (
            r.name === "table-header-rows" ||
            r.name === "table-rows" ||
            r.name === "table-row-group"
          ) {
            add(r);
          }
        }
      };
      add(tbl);
      return rows;
    };
    const listText = (list) => {
      const out = [];
      for (const item of kids(list, "list-item")) {
        for (const k of kids(item)) {
          if (k.name === "p" || k.name === "h") out.push(clip(odfText(k)));
          else if (k.name === "list") out.push(...listText(k));
        }
      }
      return out;
    };

    const lists = (list, depth, style) => {
      const mine = attr(list, "text:style-name") ?? style;
      for (const item of kids(list, "list-item")) {
        for (const k of kids(item)) {
          if (blocks.length >= MAX_BLOCKS) {
            truncated = true;
            return;
          }
          if (k.name === "p" || k.name === "h") {
            const t = clip(odfText(k));
            if (t.trim()) {
              blocks.push({
                type: "item",
                ordered: ordered.has(mine),
                level: toLevel(depth),
                text: t,
              });
            }
          } else if (k.name === "list") lists(k, depth + 1, mine);
        }
      }
    };

    const walk = (el) => {
      for (const k of kids(el)) {
        if (blocks.length >= MAX_BLOCKS) {
          truncated = true;
          return;
        }
        if (k.name === "h") {
          const t = clip(odfText(k));
          if (t.trim()) {
            blocks.push({
              type: "heading",
              level: Math.max(1, toLevel(attr(k, "text:outline-level"), 6)),
              text: t,
            });
          }
        } else if (k.name === "p") {
          const t = clip(odfText(k));
          if (t.trim()) blocks.push({ type: "p", text: t });
        } else if (k.name === "list") {
          lists(k, 0, null);
        } else if (k.name === "table") {
          blocks.push({ type: "table", rows: tableRows(k) });
        } else if (
          k.name === "section" ||
          k.name === "index-body" ||
          k.name === "table-of-content"
        ) {
          walk(k);
        }
      }
    };
    walk(text);
    return { kind: "doc", blocks, truncated };
  }

  // ---- Spreadsheets ----

  /** "AB12" to { col: 27, row: 11 } (zero-based). */
  function cellRef(ref) {
    const m = /^([A-Za-z]+)(\d+)$/.exec(ref || "");
    if (!m) return null;
    let col = 0;
    for (const ch of m[1].toUpperCase()) col = col * 26 + (ch.charCodeAt(0) - 64);
    return { col: col - 1, row: Number(m[2]) - 1 };
  }

  const BUILTIN_DATE_FORMATS = new Set([
    14, 15, 16, 17, 18, 19, 20, 21, 22, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 45, 46, 47, 50, 51,
    52, 53, 54, 55, 56, 57, 58,
  ]);
  function isDateFormat(code) {
    const bare = code
      .replace(/"[^"]*"/g, "")
      .replace(/\[[^\]]*\]/g, "")
      .replace(/\\./g, "")
      .replace(/[_*].?/g, "");
    return /[ymdhs]/i.test(bare) && !/general/i.test(bare);
  }

  /** A spreadsheet date serial as text: a date, a time, or both. */
  function serialToText(serial, date1904) {
    if (!Number.isFinite(serial) || serial < 0 || serial > 2958465) return null;
    const ms = Math.round((serial - (date1904 ? 24107 : 25569)) * 86400000);
    const d = new Date(ms);
    if (Number.isNaN(d.getTime())) return null;
    const iso = d.toISOString();
    const date = iso.slice(0, 10);
    const time = iso.slice(11, 19);
    if (serial < 1 && !date1904) return time;
    return serial % 1 === 0 ? date : `${date} ${time}`;
  }

  const number = (v) => {
    const n = Number(v);
    return v.trim() !== "" && Number.isFinite(n) ? String(parseFloat(n.toPrecision(15))) : v;
  };

  async function openXlsx(zip) {
    const wb = child(await zip.xml("xl/workbook.xml"), "workbook");
    if (!wb) throw new Error("This is not an Excel workbook.");
    const rels = await relationships(zip, "xl/workbook.xml");
    const date1904 = attr(child(wb, "workbookPr"), "date1904") === "1";
    const sheetsEl = kids(child(wb, "sheets"), "sheet").map((s) => ({
      name: attr(s, "name") ?? "Sheet",
      part: rels.get(attr(s, "r:id")) ?? null,
    }));

    const strings = [];
    const sst = await zip.xml("xl/sharedStrings.xml");
    for (const si of kids(child(sst, "sst"), "si")) {
      // Phonetic runs (rPh) are annotations, not the cell's text.
      const walk = (el) =>
        kids(el)
          .map((k) => (k.name === "t" ? plain(k) : k.name === "rPh" ? "" : walk(k)))
          .join("");
      strings.push(walk(si));
    }

    const dateStyles = [];
    const styles = child(await zip.xml("xl/styles.xml"), "styleSheet");
    if (styles) {
      const custom = new Map();
      for (const f of kids(child(styles, "numFmts"), "numFmt")) {
        custom.set(Number(attr(f, "numFmtId")), attr(f, "formatCode") ?? "");
      }
      kids(child(styles, "cellXfs"), "xf").forEach((xf, i) => {
        const id = Number(attr(xf, "numFmtId"));
        dateStyles[i] = custom.has(id)
          ? isDateFormat(custom.get(id))
          : BUILTIN_DATE_FORMATS.has(id);
      });
    }

    const value = (c) => {
      const type = attr(c, "t");
      const v = child(c, "v");
      const raw = v ? plain(v) : "";
      if (type === "s") return strings[Number(raw)] ?? "";
      if (type === "inlineStr") return plain(child(c, "is") ?? { kids: [] });
      if (type === "b") return raw === "1" ? "TRUE" : "FALSE";
      if (type === "str" || type === "e") return raw;
      if (!v) return "";
      if (dateStyles[Number(attr(c, "s"))]) {
        const d = serialToText(Number(raw), date1904);
        if (d) return d;
      }
      return number(raw);
    };

    const cache = new Map();
    return {
      kind: "sheets",
      names: sheetsEl.map((s) => s.name),
      async sheet(index) {
        if (cache.has(index)) return cache.get(index);
        const result = await readSheet(index);
        cache.set(index, result);
        return result;
      },
    };

    async function readSheet(index) {
      const info = sheetsEl[index];
      const doc = info?.part ? await zip.xml(info.part) : null;
      const data = child(child(doc, "worksheet"), "sheetData");
      const rows = [];
      let cells = 0;
      let truncated = false;
      let seq = 0;
      for (const r of kids(data, "row")) {
        const at = attr(r, "r") ? Number(attr(r, "r")) - 1 : seq;
        seq = at + 1;
        if (at >= MAX_ROWS) {
          truncated = true;
          break;
        }
        let col = 0;
        for (const c of kids(r, "c")) {
          const ref = cellRef(attr(c, "r"));
          const x = ref ? ref.col : col;
          col = x + 1;
          if (x >= MAX_COLS) {
            truncated = true;
            continue;
          }
          const text = value(c);
          if (text === "") continue;
          if (++cells > MAX_CELLS) {
            truncated = true;
            break;
          }
          (rows[at] ??= [])[x] = clip(text);
        }
        if (cells > MAX_CELLS) break;
      }
      return finishSheet(rows, truncated);
    }
  }

  /** Fills holes and drops empty trailing rows; every row ends up as wide as the widest. */
  function finishSheet(rows, truncated) {
    let width = 0;
    let height = 0;
    for (let i = 0; i < rows.length; i++) {
      if (rows[i]) {
        width = Math.max(width, rows[i].length);
        height = i + 1;
      }
    }
    const out = [];
    for (let i = 0; i < height; i++) {
      const row = rows[i] ?? [];
      const full = new Array(width);
      for (let j = 0; j < width; j++) full[j] = row[j] ?? "";
      out.push(full);
    }
    return { rows: out, width, truncated };
  }

  async function openOds(zip, content) {
    const body = child(child(content, "document-content"), "body");
    const sheetsEl = kids(child(body, "spreadsheet"), "table");
    if (!child(body, "spreadsheet")) throw new Error("This is not an OpenDocument spreadsheet.");

    const cellValue = (c) => {
      const type = attr(c, "office:value-type");
      if (type === "percentage") {
        const v = Number(attr(c, "office:value"));
        return Number.isFinite(v) ? `${parseFloat((v * 100).toPrecision(12))}%` : "";
      }
      if (type === "float" || type === "currency") {
        const v = attr(c, "office:value");
        return v === null ? "" : number(v);
      }
      if (type === "date") return (attr(c, "office:date-value") ?? "").replace("T", " ");
      if (type === "time") {
        const m = /^PT(?:(\d+)H)?(?:(\d+)M)?(?:(\d+(?:\.\d+)?)S)?$/.exec(
          attr(c, "office:time-value") ?? "",
        );
        const two = (n) => String(Math.trunc(Number(n) || 0)).padStart(2, "0");
        return m ? `${two(m[1])}:${two(m[2])}:${two(m[3])}` : "";
      }
      if (type === "boolean") return attr(c, "office:boolean-value") === "true" ? "TRUE" : "FALSE";
      const paras = kids(c, "p").map((p) => odfText(p));
      return paras.join("\n");
    };

    return {
      kind: "sheets",
      names: sheetsEl.map((s) => attr(s, "table:name") ?? "Sheet"),
      async sheet(index) {
        const rows = [];
        let at = 0;
        let cells = 0;
        let truncated = false;
        const addRows = (el) => {
          for (const r of kids(el)) {
            if (truncated) return;
            if (
              r.name === "table-header-rows" ||
              r.name === "table-rows" ||
              r.name === "table-row-group"
            ) {
              addRows(r);
              continue;
            }
            if (r.name !== "table-row") continue;
            const repeat = Math.max(1, Number(attr(r, "table:number-rows-repeated")) || 1);
            const row = [];
            let col = 0;
            for (const c of kids(r)) {
              if (c.name !== "table-cell" && c.name !== "covered-table-cell") continue;
              const times = Math.max(1, Number(attr(c, "table:number-columns-repeated")) || 1);
              const text = c.name === "table-cell" ? clip(cellValue(c)) : "";
              if (text === "") {
                col += times;
                continue;
              }
              for (let i = 0; i < times && col < MAX_COLS; i++, col++) {
                if (++cells > MAX_CELLS) {
                  truncated = true;
                  return;
                }
                row[col] = text;
              }
              if (col >= MAX_COLS) truncated = true;
            }
            const hasData = row.some((x) => x !== undefined);
            // Empty rows repeated "to the end of the sheet" are not data.
            const n = hasData ? Math.min(repeat, 1000) : 1;
            if (hasData && repeat > 1000) truncated = true;
            for (let i = 0; i < n; i++) {
              if (at + i >= MAX_ROWS) {
                truncated = true;
                return;
              }
              if (hasData) rows[at + i] = row;
            }
            at += hasData ? n : repeat;
            if (at > MAX_ROWS * 4) return;
          }
        };
        const sheet = sheetsEl[index];
        if (sheet) addRows(sheet);
        return finishSheet(rows, truncated);
      },
    };
  }

  // ---- Presentations (.pptx) ----

  /** The paragraphs of a DrawingML text body: { level, text }. */
  function slideParagraphs(txBody) {
    const out = [];
    for (const p of kids(txBody, "p")) {
      let s = "";
      const walk = (el) => {
        for (const k of kids(el)) {
          if (k.name === "t") s += plain(k);
          else if (k.name === "br") s += "\n";
          else if (k.name === "r" || k.name === "fld") walk(k);
        }
      };
      walk(p);
      s = clip(s);
      if (s.trim()) {
        out.push({
          type: "p",
          level: toLevel(attr(child(p, "pPr"), "lvl")),
          text: s,
        });
      }
    }
    return out;
  }

  function slideTable(tbl) {
    const rows = [];
    for (const tr of kids(tbl, "tr")) {
      if (rows.length >= MAX_TABLE_ROWS) break;
      rows.push(
        kids(tr, "tc").map((tc) =>
          slideParagraphs(child(tc, "txBody"))
            .map((p) => p.text)
            .join("\n"),
        ),
      );
    }
    return { type: "table", rows };
  }

  function readSlide(doc) {
    const tree = child(child(child(doc, "sld"), "cSld"), "spTree");
    let title = "";
    const blocks = [];
    const walk = (el) => {
      for (const k of kids(el)) {
        if (k.name === "sp") {
          const ph = attr(child(child(child(k, "nvSpPr"), "nvPr"), "ph"), "type");
          if (ph === "ftr" || ph === "dt" || ph === "sldNum") continue;
          const paras = slideParagraphs(child(k, "txBody"));
          if ((ph === "title" || ph === "ctrTitle") && !title && paras.length) {
            title = paras.map((p) => p.text).join(" ");
          } else {
            blocks.push(...paras);
          }
        } else if (k.name === "grpSp") {
          walk(k);
        } else if (k.name === "graphicFrame") {
          const tbl = child(child(child(k, "graphic"), "graphicData"), "tbl");
          if (tbl) blocks.push(slideTable(tbl));
        }
      }
    };
    walk(tree);
    return { title, blocks };
  }

  async function openPptx(zip) {
    const pres = child(await zip.xml("ppt/presentation.xml"), "presentation");
    if (!pres) throw new Error("This is not a PowerPoint presentation.");
    const rels = await relationships(zip, "ppt/presentation.xml");
    const parts = kids(child(pres, "sldIdLst"), "sldId")
      .map((s) => rels.get(attr(s, "r:id")))
      .filter(Boolean);
    const slides = [];
    let truncated = parts.length > MAX_SLIDES;
    for (const part of parts.slice(0, MAX_SLIDES)) {
      const doc = await zip.xml(part);
      if (doc) slides.push(readSlide(doc));
    }
    return { kind: "slides", slides, truncated };
  }

  // ---- Entry point ----

  /**
   * Opens a document: { kind: "doc", blocks, truncated }, { kind: "slides", slides, truncated }
   * or { kind: "sheets", names, sheet(i) }. `inflate(bytes, max)` unpacks raw deflate data and
   * throws once the result would pass `max` bytes.
   */
  async function open(bytes, ext, inflate) {
    const zip = container(bytes, inflate);
    switch (ext) {
      case "docx":
        return openDocx(zip);
      case "xlsx":
        return openXlsx(zip);
      case "pptx":
        return openPptx(zip);
      case "odt":
      case "ods": {
        const content = await zip.xml("content.xml");
        if (!content) throw new Error("This is not an OpenDocument file.");
        return ext === "odt" ? openOdt(zip, content) : openOds(zip, content);
      }
      default:
        throw new Error("This kind of file is not supported.");
    }
  }

  function concat(chunks) {
    let total = 0;
    for (const c of chunks) total += c.length;
    const out = new Uint8Array(total);
    let at = 0;
    for (const c of chunks) {
      out.set(c, at);
      at += c.length;
    }
    return out;
  }

  /** Sorts `rows` indexes by column: numbers before text, numbers by value, text by locale. */
  function compareCells(a, b) {
    const x = a.trim() === "" ? NaN : Number(a);
    const y = b.trim() === "" ? NaN : Number(b);
    const xn = Number.isFinite(x);
    const yn = Number.isFinite(y);
    if (xn && yn) return x - y;
    if (xn !== yn) return xn ? -1 : 1;
    return a.localeCompare(b, undefined, { numeric: true, sensitivity: "base" });
  }

  root.Office = {
    MAX_BYTES,
    EXTENSIONS,
    open,
    concat,
    compareCells,
    parseXml,
    readZip,
    serialToText,
  };
})(typeof globalThis !== "undefined" ? globalThis : this);
