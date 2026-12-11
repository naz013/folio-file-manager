"use strict";
// Reads YAML, TOML and XML into one tree the viewer can fold, search and walk, and says where the
// first mistake is. These are readers for looking at a file, not full implementations: YAML is
// the block and flow styles of everyday files (no merge keys or complex keys, anchors are kept as
// text), TOML is the common syntax, XML is elements, attributes and text.
// Nothing here touches the page, so it is tested on its own.
//
// A node is `{ id, k, idx, t, v, vt, c, p, line }`: `k` is the key (or tag, or `@name`), `idx`
// is true when `k` is a position in a list, `t` is "map", "seq", "el" or "val", `v` the text of a
// value, `vt` its kind ("str", "num", "lit", "null"), `c` the children and `p` the parent.
(function (root) {
  const MAX_DEPTH = 200;

  class Fail extends Error {
    constructor(line, m, col) {
      super(m);
      this.line = line;
      this.col = col;
      this.m = m;
    }
  }

  let ids = 0;
  const node = (k, t, extra) =>
    Object.assign({ id: ++ids, k, idx: false, t, c: [], p: null, line: 0 }, extra);
  const val = (k, v, vt, line) => node(k, "val", { v, vt, c: [], line });
  function adopt(parent, child, k) {
    child.p = parent;
    if (k !== undefined) child.k = k;
    parent.c.push(child);
    return child;
  }
  const items = (seq) =>
    seq.c.forEach((ch, i) => {
      ch.k = String(i);
      ch.idx = true;
    });

  function scalarKind(s) {
    if (s === "" || /^(~|null|Null|NULL)$/.test(s)) return "null";
    if (/^(true|false|True|False|TRUE|FALSE|yes|no|on|off)$/.test(s)) return "lit";
    if (
      /^[-+]?(\d[\d_]*)(\.\d*)?([eE][-+]?\d+)?$|^0x[0-9a-fA-F_]+$|^0o[0-7_]+$|^0b[01_]+$|^[-+]?\.(inf|nan)$/i.test(
        s,
      )
    )
      return "num";
    return "str";
  }

  // ---------------------------------------------------------------- YAML

  function yaml(text) {
    const raw = text.replace(/^\uFEFF/, "").split(/\r?\n/);
    // Documents are split by `---` lines.
    const docs = [];
    let cur = { lines: [] };
    raw.forEach((l, i) => {
      if (/^---(\s|$)/.test(l)) {
        if (cur.lines.length || docs.length) {
          docs.push(cur);
          cur = { lines: [] };
        }
        const rest = l.slice(3).trim();
        if (rest && !rest.startsWith("#")) cur.lines.push({ s: rest, no: i });
      } else if (/^\.\.\.\s*$/.test(l)) {
        docs.push(cur);
        cur = { lines: [] };
      } else cur.lines.push({ s: l, no: i });
    });
    docs.push(cur);
    const parsed = docs.filter((d) => d.lines.some((l) => !/^\s*(#.*)?$/.test(l.s))).map(yamlDoc);
    if (parsed.length === 0) return node(null, "map");
    if (parsed.length === 1) return parsed[0];
    const r = node(null, "seq");
    parsed.forEach((d) => adopt(r, d));
    items(r);
    return r;
  }

  /** The text before a comment: a `#` starts one at the start or after a space, outside quotes. */
  function uncomment(s) {
    let q = "";
    for (let i = 0; i < s.length; i++) {
      const c = s[i];
      if (q) {
        if (c === "\\" && q === '"') i++;
        else if (c === q) {
          if (q === "'" && s[i + 1] === "'") i++;
          else q = "";
        }
      } else if ((c === '"' || c === "'") && (i === 0 || /[\s[{,:-]/.test(s[i - 1]))) q = c;
      else if (c === "#" && (i === 0 || /\s/.test(s[i - 1]))) return s.slice(0, i).trimEnd();
    }
    return s.trimEnd();
  }

  /** Splits `key: rest` at the first `:` that ends a key; null if the text is not a pair. */
  function splitKey(s) {
    if (s[0] === '"' || s[0] === "'") {
      const q = s[0];
      let i = 1;
      for (; i < s.length; i++) {
        if (s[i] === "\\" && q === '"') i++;
        else if (s[i] === q) {
          if (q === "'" && s[i + 1] === "'") i++;
          else break;
        }
      }
      if (i >= s.length) return null;
      i++;
      let j = i;
      while (s[j] === " ") j++;
      if (s[j] !== ":" || (j + 1 < s.length && s[j + 1] !== " ")) return null;
      return { key: s.slice(0, i), rest: s.slice(j + 1).trim() };
    }
    if (/^[[{]/.test(s)) return null;
    for (let i = 0; i < s.length; i++) {
      if (s[i] === ":" && (i + 1 === s.length || s[i + 1] === " ")) {
        return { key: s.slice(0, i).trim(), rest: s.slice(i + 1).trim() };
      }
    }
    return null;
  }

  const unquoteKey = (k) =>
    (k[0] === '"' && k.endsWith('"')) || (k[0] === "'" && k.endsWith("'")) ? k.slice(1, -1) : k;

  /** True when a quoted scalar starting at `t[0]` is closed within `t`. */
  function closedQuote(t) {
    const q = t[0];
    for (let k = 1; k < t.length; k++) {
      if (t[k] === "\\" && q === '"') k++;
      else if (t[k] === q) {
        if (q === "'" && t[k + 1] === "'") k++;
        else return true;
      }
    }
    return false;
  }

  /** True when `s` opens a flow collection that is not closed in the same text. */
  function flowOpen(s) {
    let depth = 0;
    let q = "";
    for (let k = 0; k < s.length; k++) {
      const c = s[k];
      if (q) {
        if (c === "\\" && q === '"') k++;
        else if (c === q) q = "";
      } else if (c === '"' || c === "'") q = c;
      else if (c === "[" || c === "{") depth++;
      else if (c === "]" || c === "}") depth--;
    }
    return depth > 0;
  }

  function yamlDoc(doc) {
    const L = doc.lines.map((l) => {
      const m = /^( *)(\t*)/.exec(l.s);
      return { raw: l.s, no: l.no, indent: m[1].length, tabs: m[2].length > 0 };
    });
    let i = 0;
    const blank = (l) => /^\s*(#.*)?$/.test(l.raw);
    /** Moves to the next line that holds something; returns it, or null at the end. */
    const peek = () => {
      while (i < L.length && blank(L[i])) i++;
      return i < L.length ? L[i] : null;
    };
    const body = (l) => uncomment(l.raw.slice(l.indent));
    const fail = (l, m) => {
      throw new Fail(l.no, m, l.indent);
    };
    const isDash = (t) => /^-(\s|$)/.test(t);

    /** Anchors and tags before a value stay as a note; returns the value text without them. */
    function props(s) {
      let note = "";
      for (;;) {
        const m = /^([&!]\S*)\s*/.exec(s);
        if (!m) break;
        note += (note ? " " : "") + m[1];
        s = s.slice(m[0].length);
      }
      return { s, note };
    }

    function flow(s, l, depth) {
      let p = 0;
      const ws = () => {
        while (p < s.length && /\s/.test(s[p])) p++;
      };
      const scalar = (stops) => {
        ws();
        const c = s[p];
        if (c === '"' || c === "'") {
          const a = p++;
          for (; p < s.length; p++) {
            if (s[p] === "\\" && c === '"') p++;
            else if (s[p] === c) {
              if (c === "'" && s[p + 1] === "'") p++;
              else break;
            }
          }
          if (p >= s.length) fail(l, "A quoted string is never closed");
          p++;
          return { text: s.slice(a, p), quoted: true };
        }
        const a = p;
        while (p < s.length && !stops.includes(s[p])) {
          if (s[p] === ":" && (p + 1 >= s.length || /[\s,\]}]/.test(s[p + 1]))) break;
          p++;
        }
        return { text: s.slice(a, p).trim(), quoted: false };
      };
      const one = (d) => {
        if (d > MAX_DEPTH) fail(l, "Nested too deeply");
        ws();
        if (s[p] === "[") {
          p++;
          const seq = node(null, "seq", { line: l.no });
          for (;;) {
            ws();
            if (s[p] === "]") {
              p++;
              break;
            }
            if (p >= s.length) fail(l, "A list is never closed with ]");
            adopt(seq, one(d + 1));
            ws();
            if (s[p] === ",") p++;
            else if (s[p] !== "]") fail(l, "Expected , or ] in a list");
          }
          items(seq);
          return seq;
        }
        if (s[p] === "{") {
          p++;
          const map = node(null, "map", { line: l.no });
          for (;;) {
            ws();
            if (s[p] === "}") {
              p++;
              break;
            }
            if (p >= s.length) fail(l, "A map is never closed with }");
            const k = scalar(",}");
            ws();
            let v;
            if (s[p] === ":") {
              p++;
              ws();
              v = s[p] === "," || s[p] === "}" ? val(null, "", "null", l.no) : one(d + 1);
            } else v = val(null, "", "null", l.no);
            adopt(map, v, unquoteKey(k.text));
            ws();
            if (s[p] === ",") p++;
            else if (s[p] !== "}") fail(l, "Expected , or } in a map");
          }
          return map;
        }
        const sc = scalar(",]}");
        return val(null, sc.text, sc.quoted ? "str" : scalarKind(sc.text), l.no);
      };
      const r = one(depth);
      ws();
      if (p < s.length) fail(l, "Unexpected text after a value");
      return r;
    }

    /**
     * A value that starts on line `l`, after `key:` or `-`, with `rest` the text after it.
     * `parentIndent` is the indent of the line's key or dash; `listOk` allows a list at that indent.
     */
    function inline(l, rest, parentIndent, depth, listOk) {
      const { s: after, note } = props(rest);
      let v;
      if (after === "" || after.startsWith("#")) {
        // The value is on the lines that follow, indented more (or a list at the key's indent).
        i++;
        const n = peek();
        if (
          n &&
          !n.tabs &&
          (n.indent > parentIndent || (listOk && n.indent === parentIndent && isDash(body(n))))
        ) {
          v = block(n.indent, depth + 1);
        } else v = val(null, "", "null", l.no);
      } else if (/^[|>]/.test(after)) {
        const style = after[0];
        i++;
        const lines = [];
        let ind = -1;
        while (i < L.length) {
          const b = L[i];
          if (!/\S/.test(b.raw)) {
            lines.push("");
            i++;
            continue;
          }
          const lead = /^ */.exec(b.raw)[0].length;
          if (lead <= parentIndent) break;
          if (ind < 0) ind = lead;
          if (lead < ind) break;
          lines.push(b.raw.slice(ind));
          i++;
        }
        while (lines.length && lines[lines.length - 1] === "") lines.pop();
        const t = style === "|" ? lines.join("\n") : lines.join(" ").replace(/ {2,}/g, " ");
        v = val(null, t, "str", l.no);
      } else if (/^[[{]/.test(after)) {
        let s = after;
        i++;
        while (flowOpen(s) && i < L.length) {
          s += " " + uncomment(L[i].raw).trim();
          i++;
        }
        v = flow(s, l, depth + 1);
      } else if (after[0] === '"' || after[0] === "'") {
        // A quoted string may continue on the next lines.
        let s = after;
        i++;
        while (!closedQuote(s) && i < L.length) {
          s += " " + L[i].raw.trim();
          i++;
        }
        if (!closedQuote(s)) fail(l, "A quoted string is never closed");
        v = val(null, s, "str", l.no);
      } else if (after[0] === "*") {
        i++;
        v = val(null, after, "lit", l.no);
      } else {
        // A plain scalar; more indented lines continue it.
        let s = after;
        i++;
        for (;;) {
          const n = i < L.length ? L[i] : null;
          if (!n || blank(n) || n.indent <= parentIndent || n.tabs) break;
          if (splitKey(body(n))) fail(n, "Unexpected indentation");
          s += " " + body(n);
          i++;
        }
        v = val(null, s, scalarKind(s), l.no);
      }
      if (note) v.note = note;
      return v;
    }

    function block(indent, depth) {
      if (depth > MAX_DEPTH) fail(L[Math.min(i, L.length - 1)], "Nested too deeply");
      const first = peek();
      if (!first) return val(null, "", "null", 0);
      if (first.tabs) fail(first, "A tab can't indent YAML; use spaces");
      const text = body(first);
      if (isDash(text)) {
        const seq = node(null, "seq", { line: first.no });
        for (;;) {
          const l = peek();
          if (!l || l.indent < indent) break;
          if (l.tabs) fail(l, "A tab can't indent YAML; use spaces");
          if (l.indent > indent) fail(l, "Unexpected indentation");
          const t = body(l);
          if (!isDash(t)) break;
          const rest = t.slice(1).trimStart();
          const lead = t.length - rest.length;
          const inner = props(rest);
          if (rest && !inner.note && (splitKey(rest) || isDash(rest))) {
            // `- key: value` or `- - x`: the item is a block that starts on this line.
            const at = l.indent + lead;
            L[i] = { raw: " ".repeat(at) + rest, no: l.no, indent: at, tabs: false };
            adopt(seq, block(at, depth + 1));
          } else {
            adopt(seq, inline(l, rest, indent, depth, false));
          }
        }
        items(seq);
        return seq;
      }
      if (splitKey(text)) {
        const map = node(null, "map", { line: first.no });
        for (;;) {
          const l = peek();
          if (!l || l.indent < indent) break;
          if (l.tabs) fail(l, "A tab can't indent YAML; use spaces");
          if (l.indent > indent) fail(l, "Unexpected indentation");
          const kv = splitKey(body(l));
          if (!kv) {
            if (isDash(body(l))) break;
            fail(l, "Expected key: value");
          }
          adopt(map, inline(l, kv.rest, indent, depth, true), unquoteKey(kv.key));
        }
        return map;
      }
      // A lone scalar or flow collection.
      return inline(first, text, indent - 1, depth, false);
    }

    const start = peek();
    if (!start) return node(null, "map");
    const r = block(start.indent, 0);
    const extra = peek();
    if (extra) fail(extra, "Unexpected text after the document");
    return r;
  }

  // ---------------------------------------------------------------- TOML

  function toml(text) {
    const s = text.replace(/^\uFEFF/, "");
    let p = 0;
    let line = 0;
    const fail = (m) => {
      throw new Fail(line, m);
    };
    const rootNode = node(null, "map");
    let table = rootNode;
    const blankSpace = () => {
      while (p < s.length && (s[p] === " " || s[p] === "\t")) p++;
    };
    const comment = () => {
      if (s[p] === "#") while (p < s.length && s[p] !== "\n") p++;
    };
    const endOfLine = () => {
      blankSpace();
      comment();
      if (p < s.length && s[p] === "\r") p++;
      if (p < s.length && s[p] !== "\n") fail("Expected the end of the line");
    };
    const wsAll = () => {
      for (;;) {
        blankSpace();
        if (s[p] === "#") comment();
        else if (s[p] === "\r") p++;
        else if (s[p] === "\n") {
          p++;
          line++;
        } else break;
      }
    };

    function basicString(multi) {
      let out = "";
      const q = multi ? '"""' : '"';
      p += q.length;
      if (multi && s[p] === "\r") p++;
      if (multi && s[p] === "\n") {
        p++;
        line++;
      }
      for (;;) {
        if (p >= s.length) fail("A string is never closed");
        if (s.startsWith(q, p)) {
          if (multi) {
            // Up to two more quotes may belong to the string.
            let extra = 0;
            while (s[p + 3 + extra] === '"' && extra < 2) extra++;
            out += '"'.repeat(extra);
            p += 3 + extra;
          } else p++;
          return out;
        }
        const c = s[p];
        if (c === "\\") {
          const n = s[p + 1];
          const esc = { b: "\b", t: "\t", n: "\n", f: "\f", r: "\r", '"': '"', "\\": "\\" };
          if (n in esc) {
            out += esc[n];
            p += 2;
          } else if (n === "u" || n === "U") {
            const len = n === "u" ? 4 : 8;
            const hex = s.slice(p + 2, p + 2 + len);
            if (hex.length !== len || !/^[0-9a-fA-F]+$/.test(hex))
              fail("Bad \\u escape in a string");
            out += String.fromCodePoint(parseInt(hex, 16));
            p += 2 + len;
          } else if (multi && /\s/.test(n || "")) {
            // A backslash at the end of a line trims the white space that follows.
            p++;
            while (p < s.length && /\s/.test(s[p])) {
              if (s[p] === "\n") line++;
              p++;
            }
          } else fail("Bad escape in a string");
        } else if (c === "\n") {
          if (!multi) fail("A line break inside a string");
          out += c;
          p++;
          line++;
        } else {
          out += c;
          p++;
        }
      }
    }
    function literalString(multi) {
      const q = multi ? "'''" : "'";
      p += q.length;
      if (multi && s[p] === "\r") p++;
      if (multi && s[p] === "\n") {
        p++;
        line++;
      }
      const at = p;
      for (;;) {
        if (p >= s.length) fail("A string is never closed");
        if (s.startsWith(q, p)) {
          const out = s.slice(at, p);
          p += q.length;
          return out;
        }
        if (s[p] === "\n") {
          if (!multi) fail("A line break inside a string");
          line++;
        }
        p++;
      }
    }

    function key() {
      const parts = [];
      for (;;) {
        blankSpace();
        const c = s[p];
        if (c === '"') parts.push(basicString(false));
        else if (c === "'") parts.push(literalString(false));
        else {
          const m = /^[A-Za-z0-9_-]+/.exec(s.slice(p, p + 200));
          if (!m) fail("Expected a key");
          parts.push(m[0]);
          p += m[0].length;
        }
        blankSpace();
        if (s[p] === ".") p++;
        else return parts;
      }
    }

    function value(depth) {
      if (depth > MAX_DEPTH) fail("Nested too deeply");
      blankSpace();
      const c = s[p];
      const at = line;
      if (c === '"')
        return val(null, JSON.stringify(basicString(s.startsWith('"""', p))), "str", at);
      if (c === "'")
        return val(null, JSON.stringify(literalString(s.startsWith("'''", p))), "str", at);
      if (c === "[") {
        p++;
        const arr = node(null, "seq", { line: at });
        for (;;) {
          wsAll();
          if (s[p] === "]") {
            p++;
            break;
          }
          if (p >= s.length) fail("An array is never closed with ]");
          adopt(arr, value(depth + 1));
          wsAll();
          if (s[p] === ",") p++;
          else if (s[p] !== "]") fail("Expected , or ] in an array");
        }
        items(arr);
        return arr;
      }
      if (c === "{") {
        p++;
        const tab = node(null, "map", { line: at });
        for (;;) {
          blankSpace();
          if (s[p] === "}") {
            p++;
            break;
          }
          if (p >= s.length || s[p] === "\n") fail("An inline table is never closed with }");
          assign(tab, key(), depth + 1);
          blankSpace();
          if (s[p] === ",") p++;
          else if (s[p] !== "}") fail("Expected , or } in an inline table");
        }
        return tab;
      }
      const m = /^[^\s,\]}#]+/.exec(s.slice(p, p + 200));
      if (!m) fail("Expected a value");
      p += m[0].length;
      const t = m[0];
      if (t === "true" || t === "false") return val(null, t, "lit", at);
      if (/^[-+]?(inf|nan)$/.test(t)) return val(null, t, "num", at);
      if (
        /^[-+]?(0x[0-9a-fA-F_]+|0o[0-7_]+|0b[01_]+|\d[\d_]*(\.\d[\d_]*)?([eE][-+]?\d[\d_]*)?)$/.test(
          t,
        )
      )
        return val(null, t, "num", at);
      // Dates and times may have a space between the date and the time.
      const rest = /^\d{4}-\d\d-\d\d$/.test(t)
        ? /^ \d\d:\d\d(:\d\d(\.\d+)?)?([Zz]|[-+]\d\d:\d\d)?/.exec(s.slice(p))
        : null;
      const full = rest ? t + rest[0] : t;
      if (
        /^\d{4}-\d\d-\d\d([Tt ]\d\d:\d\d(:\d\d(\.\d+)?)?([Zz]|[-+]\d\d:\d\d)?)?$|^\d\d:\d\d(:\d\d(\.\d+)?)?$/.test(
          full,
        )
      ) {
        if (rest) p += rest[0].length;
        return val(null, full, "lit", at);
      }
      return fail(`Not a value: ${t.slice(0, 30)}`);
    }

    /** The map at `path` below `base`, made if missing; the last of an array of tables if it is one. */
    function descend(base, path) {
      let t = base;
      for (const k of path) {
        let ch = t.c.find((x) => x.k === k);
        if (!ch) ch = adopt(t, node(k, "map", { line }));
        if (ch.t === "seq" && ch.tables) ch = ch.c[ch.c.length - 1];
        if (ch.t !== "map") fail(`${k} is not a table`);
        t = ch;
      }
      return t;
    }
    function assign(into, path, depth) {
      const where = descend(into, path.slice(0, -1));
      blankSpace();
      if (s[p] !== "=") fail("Expected = after a key");
      p++;
      const v = value(depth);
      const k = path[path.length - 1];
      if (where.c.some((x) => x.k === k)) fail(`The key ${k} is set twice`);
      adopt(where, v, k);
    }

    while (p < s.length) {
      wsAll();
      if (p >= s.length) break;
      if (s[p] === "[") {
        const array = s[p + 1] === "[";
        p += array ? 2 : 1;
        const path = key();
        blankSpace();
        if (!s.startsWith(array ? "]]" : "]", p)) fail(array ? "Expected ]]" : "Expected ]");
        p += array ? 2 : 1;
        endOfLine();
        if (array) {
          const holder = descend(rootNode, path.slice(0, -1));
          const k = path[path.length - 1];
          let seq = holder.c.find((x) => x.k === k);
          if (!seq) {
            seq = adopt(holder, node(k, "seq", { line }));
            seq.tables = true;
          } else if (!seq.tables) fail(`${k} is not an array of tables`);
          table = adopt(seq, node(null, "map", { line }));
          items(seq);
        } else table = descend(rootNode, path);
      } else {
        assign(table, key(), 0);
        endOfLine();
      }
    }
    return rootNode;
  }

  // ---------------------------------------------------------------- XML

  const ENT = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" };
  const decode = (t) =>
    t.replace(/&(#x[0-9a-fA-F]+|#\d+|\w+);/g, (m, e) => {
      if (e[0] === "#") {
        const cp = e[1] === "x" ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
        return cp > 0 && cp <= 0x10ffff ? String.fromCodePoint(cp) : m;
      }
      return ENT[e] ?? m;
    });

  /** An element with only text becomes a leaf that shows `tag: text`. */
  function collapse(el) {
    if (el.c.length === 1 && el.c[0].k === "#text") {
      el.v = el.c[0].v;
      el.vt = "str";
      el.c = [];
    }
  }

  function xml(text) {
    const s = text.replace(/^\uFEFF/, "");
    let p = 0;
    // The line of a position, counted on demand: a table of line starts would cost memory.
    let lineAt = 0;
    let lineCount = 0;
    const lineOf = (at) => {
      if (at < lineAt) {
        lineAt = 0;
        lineCount = 0;
      }
      for (let i = s.indexOf("\n", lineAt); i !== -1 && i < at; i = s.indexOf("\n", i + 1)) {
        lineCount++;
        lineAt = i + 1;
      }
      return lineCount;
    };
    const fail = (m, at = p) => {
      throw new Fail(lineOf(at), m);
    };
    const NAME = /^[A-Za-z_:][-\w:.]*/;
    let rootEl = null;
    const stack = [];
    let textStart = 0;
    let textBuf = "";
    const flushText = () => {
      const t = textBuf.trim();
      const at = textStart;
      textBuf = "";
      if (t && stack.length) {
        adopt(stack[stack.length - 1], val("#text", decode(t), "str", lineOf(at)));
      }
    };
    while (p < s.length) {
      const lt = s.indexOf("<", p);
      if (lt === -1) {
        if (!textBuf) textStart = p;
        textBuf += s.slice(p);
        p = s.length;
        break;
      }
      if (lt > p) {
        if (!textBuf) textStart = p;
        textBuf += s.slice(p, lt);
      }
      p = lt;
      if (s.startsWith("<!--", p)) {
        const e = s.indexOf("-->", p + 4);
        if (e === -1) fail("A comment is never closed");
        p = e + 3;
      } else if (s.startsWith("<![CDATA[", p)) {
        const e = s.indexOf("]]>", p + 9);
        if (e === -1) fail("A CDATA section is never closed");
        if (!textBuf) textStart = p;
        // CDATA is text as written: decoding must not touch it.
        textBuf += s.slice(p + 9, e).replace(/&/g, "&amp;");
        p = e + 3;
      } else if (s.startsWith("<?", p)) {
        const e = s.indexOf("?>", p + 2);
        if (e === -1) fail("A processing instruction is never closed");
        p = e + 2;
      } else if (s.startsWith("<!", p)) {
        // A DOCTYPE, possibly with an internal subset in [ ].
        let depth = 0;
        let q = p;
        for (; q < s.length; q++) {
          if (s[q] === "[") depth++;
          else if (s[q] === "]") depth--;
          else if (s[q] === ">" && depth <= 0) break;
        }
        if (q >= s.length) fail("A declaration is never closed");
        p = q + 1;
      } else if (s[p + 1] === "/") {
        flushText();
        const e = s.indexOf(">", p);
        if (e === -1) fail("A closing tag is never finished");
        const name = s.slice(p + 2, e).trim();
        const top = stack.pop();
        if (!top) fail(`Closing tag </${name}> with nothing open`);
        if (top.k !== name) fail(`</${name}> closes <${top.k}>`, p);
        collapse(top);
        p = e + 1;
      } else {
        flushText();
        const m = NAME.exec(s.slice(p + 1, p + 300));
        if (!m) fail("Expected a tag name after <");
        const el = node(m[0], "el", { line: lineOf(p) });
        p += 1 + m[0].length;
        for (;;) {
          while (p < s.length && /\s/.test(s[p])) p++;
          if (s[p] === ">" || s.startsWith("/>", p) || p >= s.length) break;
          const a = NAME.exec(s.slice(p, p + 300));
          if (!a) fail("Expected an attribute name");
          p += a[0].length;
          while (/\s/.test(s[p] || "")) p++;
          if (s[p] !== "=") fail(`Attribute ${a[0]} has no value`);
          p++;
          while (/\s/.test(s[p] || "")) p++;
          const q = s[p];
          if (q !== '"' && q !== "'") fail(`Attribute ${a[0]} needs a quoted value`);
          const e = s.indexOf(q, p + 1);
          if (e === -1) fail(`The value of ${a[0]} is never closed`);
          adopt(el, val(`@${a[0]}`, decode(s.slice(p + 1, e)), "str", lineOf(p)));
          p = e + 1;
        }
        if (p >= s.length) fail(`<${el.k}> is never finished`);
        if (stack.length >= MAX_DEPTH) fail("Nested too deeply");
        if (stack.length) adopt(stack[stack.length - 1], el);
        else if (rootEl) fail("More than one root element", p);
        else rootEl = el;
        if (s[p] === "/") {
          p += 2;
          collapse(el);
        } else {
          p++;
          stack.push(el);
        }
      }
    }
    flushText();
    if (stack.length) fail(`<${stack[stack.length - 1].k}> is never closed`, s.length);
    if (!rootEl) fail("No root element");
    return rootEl;
  }

  // ---------------------------------------------------------------- the tree

  /** Parses `text` as `kind` ("yaml", "toml" or "xml"): `{ root }` or `{ error: { line, m } }`. */
  function parse(kind, text) {
    ids = 0;
    try {
      const r = kind === "toml" ? toml(text) : kind === "xml" ? xml(text) : yaml(text);
      return { root: r };
    } catch (e) {
      if (e instanceof Fail) return { error: { line: e.line, col: e.col, m: e.m } };
      if (e instanceof RangeError) return { error: { line: 0, m: "Nested too deeply" } };
      throw e;
    }
  }

  const isFold = (n) => n.c.length > 0;

  /** The open rows of the tree: `{ n, depth }` for each node shown, children of open nodes only. */
  function flatten(rootNode, open, cap) {
    const out = [];
    const walk = (n, depth) => {
      if (out.length >= cap) return;
      out.push({ n, depth });
      if (isFold(n) && open.has(n.id)) for (const ch of n.c) walk(ch, depth + 1);
    };
    walk(rootNode, 0);
    return out;
  }

  /** The path to `n`: `a.b[0].c`. */
  function pathOf(n) {
    const parts = [];
    for (let x = n; x && x.p; x = x.p) parts.push(x);
    parts.reverse();
    let out = "";
    for (const x of parts) {
      if (x.idx) out += `[${x.k}]`;
      else out += (out ? "." : "") + x.k;
    }
    return out || "$";
  }

  /** The ids of containers to open: at most `cap` of them, no deeper than `depth`. */
  function openable(rootNode, depth, cap) {
    const out = [];
    const walk = (n, d) => {
      if (out.length >= cap || d > depth) return;
      if (isFold(n)) {
        out.push(n.id);
        for (const ch of n.c) walk(ch, d + 1);
      }
    };
    walk(rootNode, 0);
    return out;
  }

  /** The label a node is shown with, and searched by. */
  const label = (n) => (n.idx ? `[${n.k}]` : n.k || "");

  /** Nodes whose key or value holds `needle` (any case), in document order, at most `cap`. */
  function search(rootNode, needle, cap) {
    const hits = [];
    if (!needle) return { hits, capped: false };
    const q = needle.toLowerCase();
    let capped = false;
    const stack = [rootNode];
    while (stack.length) {
      const n = stack.pop();
      if (
        label(n).toLowerCase().includes(q) ||
        (n.v !== undefined && String(n.v).toLowerCase().includes(q))
      ) {
        if (hits.length >= cap) {
          capped = true;
          break;
        }
        hits.push(n);
      }
      for (let i = n.c.length - 1; i >= 0; i--) stack.push(n.c[i]);
    }
    return { hits, capped };
  }

  const api = { parse, flatten, pathOf, openable, search, isFold, label };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.Config = api;
})(typeof self !== "undefined" ? self : this);
