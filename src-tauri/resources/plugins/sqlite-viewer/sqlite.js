"use strict";
// What the SQLite viewer needs to know that doesn't touch the page: reading the file format of a
// SQLite database (header, B-tree pages, records, overflow pages) from pieces of the file, and
// turning it into plain data (objects, columns, rows). It never runs SQL and never writes: every
// byte comes from `read(offset, length)`, in chunks of at most 1 MB, and a file's contents are
// untrusted, so every read is bounds-checked, every walk is bounded and a damaged file ends in an
// error, not a loop. It never builds HTML: the page shows every string with textContent.
(function (root) {
  /** Most one `read` call may ask for (the plugin API's limit on `readBytes`). */
  const CHUNK = 1024 * 1024;
  /** Chunks kept in memory at once. */
  const CACHE_CHUNKS = 8;
  /** Most bytes of one record that are loaded (the rest is not needed to show a row). */
  const MAX_PAYLOAD = 64 * 1024;
  /** Longest text kept for one cell, in characters. */
  const MAX_TEXT = 1000;
  /** Most bytes of a blob shown as hex. */
  const BLOB_PREVIEW = 16;
  /** Most entries read from the schema. */
  const MAX_OBJECTS = 20000;
  /** Deepest B-tree followed. */
  const MAX_DEPTH = 40;

  const MAGIC = "SQLite format 3\0";
  const EXTENSIONS = ["sqlite", "sqlite3", "db"];

  class SqliteError extends Error {
    constructor(code, message) {
      super(message);
      this.code = code;
    }
  }
  const corrupt = (what) => new SqliteError("corrupt", `The database is damaged (${what}).`);

  // ---- Numbers and records ----

  /** A varint at `pos`: [value, length]. Values past 2^53 come back as BigInt. */
  function varint(b, pos) {
    let v = 0n;
    for (let i = 0; i < 9; i++) {
      if (pos + i >= b.length) throw corrupt("a number runs off the page");
      const c = b[pos + i];
      if (i === 8) {
        v = (v << 8n) | BigInt(c);
        return [fit(v), 9];
      }
      v = (v << 7n) | BigInt(c & 0x7f);
      if (!(c & 0x80)) return [fit(v), i + 1];
    }
    throw corrupt("a number is too long");
  }
  function fit(v) {
    return v >= -9007199254740991n && v <= 9007199254740991n ? Number(v) : v;
  }
  const u16 = (b, p) => (b[p] << 8) | b[p + 1];
  const u32 = (b, p) => ((b[p] << 24) | (b[p + 1] << 16) | (b[p + 2] << 8) | b[p + 3]) >>> 0;

  function serialSize(t) {
    if (t === 0 || t === 8 || t === 9) return 0;
    if (t >= 1 && t <= 4) return t;
    if (t === 5) return 6;
    if (t === 6 || t === 7) return 8;
    if (t >= 12) return (t - (t % 2 ? 13 : 12)) / 2;
    throw corrupt("an unknown value type");
  }

  const hexOf = (bytes) => Array.from(bytes, (x) => x.toString(16).padStart(2, "0")).join(" ");

  function decoderFor(encoding) {
    return new TextDecoder(encoding === 2 ? "utf-16le" : encoding === 3 ? "utf-16be" : "utf-8");
  }

  /**
   * The values of a record: a number, a string, null, `{ blob, hex }` (a blob: its size and its
   * first bytes), or `{ skipped }` (a value beyond what was loaded: its size). `bytes` may be only
   * the start of the record.
   */
  function decodeRecord(bytes, enc, maxText = MAX_TEXT) {
    const [headerLen, n] = varint(bytes, 0);
    if (typeof headerLen !== "number" || headerLen < n || headerLen > bytes.length) {
      throw corrupt("a row's header");
    }
    const types = [];
    for (let p = n; p < headerLen;) {
      const [t, l] = varint(bytes, p);
      p += l;
      if (typeof t !== "number") throw corrupt("a value type");
      types.push(t);
    }
    const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const dec = decoderFor(enc);
    const values = [];
    let pos = headerLen;
    for (const t of types) {
      const size = serialSize(t);
      const start = pos;
      pos += size;
      if (t === 0) values.push(null);
      else if (t === 8) values.push(0);
      else if (t === 9) values.push(1);
      else if (size > 0 && start + (t >= 12 ? Math.min(size, 1) : size) > bytes.length) {
        values.push({ skipped: size });
      } else if (t >= 1 && t <= 6) {
        let v = 0n;
        for (let i = 0; i < size; i++) v = (v << 8n) | BigInt(bytes[start + i]);
        const bits = BigInt(size * 8);
        if (v >> (bits - 1n)) v -= 1n << bits;
        const r = fit(v);
        values.push(typeof r === "bigint" ? r.toString() : r);
      } else if (t === 7) {
        values.push(dv.getFloat64(start, false));
      } else if (t % 2 === 0) {
        const have = Math.max(0, Math.min(size, bytes.length - start));
        values.push({
          blob: size,
          hex: hexOf(bytes.subarray(start, start + Math.min(have, BLOB_PREVIEW))),
        });
      } else {
        const have = Math.max(0, Math.min(size, bytes.length - start));
        const cut = Math.min(have, maxText * 4);
        let s = dec.decode(bytes.subarray(start, start + cut));
        if (cut < size || s.length > maxText) {
          s = s.slice(0, maxText).replace(/�$/, "") + "…";
        }
        values.push(s);
      }
    }
    return values;
  }

  // ---- Pages ----

  function pager(read, size, pageSize) {
    const pageCount = Math.floor(size / pageSize);
    const perChunk = Math.max(1, Math.floor(CHUNK / pageSize));
    const chunkBytes = perChunk * pageSize;
    const cache = new Map(); // chunk number -> promise of bytes; oldest first
    async function chunk(ci) {
      let p = cache.get(ci);
      if (p) {
        cache.delete(ci);
      } else {
        p = Promise.resolve(read(ci * chunkBytes, chunkBytes));
        p.catch(() => cache.delete(ci));
      }
      cache.set(ci, p);
      while (cache.size > CACHE_CHUNKS) cache.delete(cache.keys().next().value);
      return p;
    }
    /** Page `n` (1-based) as bytes. */
    async function page(n) {
      if (!Number.isInteger(n) || n < 1 || n > pageCount)
        throw corrupt(`page ${n} is outside the file`);
      const data = await chunk(Math.floor((n - 1) / perChunk));
      const off = ((n - 1) % perChunk) * pageSize;
      if (data.length < off + pageSize) throw corrupt("the file ends inside a page");
      return data.subarray(off, off + pageSize);
    }
    return { page, pageCount };
  }

  // ---- B-trees ----

  const TABLE_INTERIOR = 5;
  const TABLE_LEAF = 13;
  const INDEX_INTERIOR = 2;
  const INDEX_LEAF = 10;

  function pageInfo(pageNo, b) {
    const hdr = pageNo === 1 ? 100 : 0;
    const type = b[hdr];
    const interior = type === TABLE_INTERIOR || type === INDEX_INTERIOR;
    if (!interior && type !== TABLE_LEAF && type !== INDEX_LEAF) {
      throw corrupt(`page ${pageNo} is not a table or index page`);
    }
    const n = u16(b, hdr + 3);
    const ptrs = hdr + (interior ? 12 : 8);
    if (ptrs + n * 2 > b.length) throw corrupt(`page ${pageNo} lists too many rows`);
    return { type, interior, n, ptrs, right: interior ? u32(b, hdr + 8) : 0 };
  }

  /** Walks one table or index B-tree in order, remembering the stretches of rows it has found. */
  class Cursor {
    constructor(db, rootPage, index) {
      this.db = db;
      this.index = index;
      this.rootPage = rootPage;
      this.stack = null;
      this.segments = []; // { page, from, count, first }
      this.total = 0;
      this.done = false;
      this.visited = 0;
      this.queue = Promise.resolve();
      this.maxText = MAX_TEXT;
    }

    /** Runs `job` after the ones before it: the walk keeps its place, so only one may move it. */
    exclusive(job) {
      const run = this.queue.then(job);
      this.queue = run.then(
        () => undefined,
        () => undefined,
      );
      return run;
    }

    async push(pageNo) {
      if (this.stack.length >= MAX_DEPTH) throw corrupt("the tree is too deep");
      if (++this.visited > this.db.pageCount + 1) throw corrupt("the tree loops");
      const bytes = await this.db.pager.page(pageNo);
      const info = pageInfo(pageNo, bytes);
      const wantIndex = this.index;
      if ((info.type === INDEX_INTERIOR || info.type === INDEX_LEAF) !== wantIndex) {
        throw corrupt(`page ${pageNo} is of the wrong kind`);
      }
      this.stack.push({ pageNo, bytes, ...info, i: 0, phase: 0, rightDone: false });
    }

    add(page, from, count) {
      if (count <= 0) return false;
      this.segments.push({ page, from, count, first: this.total });
      this.total += count;
      return true;
    }

    /** Finds the next stretch of rows. False when there are no more. */
    async step() {
      if (this.done) return false;
      if (!this.stack) {
        this.stack = [];
        if (this.rootPage < 1) {
          this.done = true;
          return false;
        }
        await this.push(this.rootPage);
      }
      while (this.stack.length) {
        const f = this.stack[this.stack.length - 1];
        if (!f.interior) {
          this.stack.pop();
          if (this.add(f.pageNo, 0, f.n)) return true;
          continue;
        }
        if (f.i < f.n) {
          if (f.phase === 0) {
            f.phase = 1;
            const at = u16(f.bytes, f.ptrs + f.i * 2);
            if (at + 4 > f.bytes.length) throw corrupt("a cell is outside its page");
            await this.push(u32(f.bytes, at));
            continue;
          }
          f.phase = 0;
          const i = f.i++;
          if (this.index && this.add(f.pageNo, i, 1)) return true;
          continue;
        }
        if (!f.rightDone) {
          f.rightDone = true;
          await this.push(f.right);
          continue;
        }
        this.stack.pop();
      }
      this.done = true;
      return false;
    }

    /** Finds rows until `rows` are known, the tree ends, or `steps` stretches were read. */
    fill(rows, steps = Infinity) {
      return this.exclusive(() => this.fillNow(rows, steps));
    }

    async fillNow(rows, steps) {
      for (let s = 0; this.total < rows && s < steps; s++) {
        if (!(await this.step())) break;
      }
    }

    /** { count, exact }: how many rows are known so far, and whether that is all of them. */
    known() {
      return { count: this.total, exact: this.done };
    }

    /** Up to `count` rows from row `start` (0-based), as { rowid, record } lists of values. */
    rows(start, count) {
      return this.exclusive(() => this.rowsNow(start, count));
    }

    async rowsNow(start, count) {
      await this.fillNow(start + count, Infinity);
      const out = [];
      let want = start;
      const end = Math.min(start + count, this.total);
      for (const seg of this.segments) {
        if (seg.first + seg.count <= want) continue;
        if (seg.first >= end) break;
        const bytes = await this.db.pager.page(seg.page);
        const info = pageInfo(seg.page, bytes);
        for (let k = want - seg.first; k < seg.count && want < end; k++, want++) {
          out.push(await this.db.cell(seg.page, bytes, info, seg.from + k, this.maxText));
        }
      }
      return out;
    }
  }

  // ---- The database ----

  /**
   * Opens a database. `read(offset, length)` gives the bytes (it may give fewer at the end of the
   * file); `size` is the file's size. Throws a SqliteError with code `not-sqlite` for any other
   * file, `corrupt` for a damaged one.
   */
  async function open(read, size) {
    const head = size >= 100 ? await read(0, 100) : new Uint8Array(0);
    if (head.length < 100 || String.fromCharCode(...head.subarray(0, 16)) !== MAGIC) {
      throw new SqliteError("not-sqlite", "This file is not a SQLite database.");
    }
    let pageSize = u16(head, 16);
    if (pageSize === 1) pageSize = 65536;
    if (pageSize < 512 || pageSize > 65536 || (pageSize & (pageSize - 1)) !== 0) {
      throw new SqliteError("not-sqlite", "This file is not a SQLite database.");
    }
    const reserved = head[20];
    const encoding = u32(head, 56);
    if (encoding < 1 || encoding > 3) throw corrupt("an unknown text encoding");
    const usable = pageSize - reserved;
    if (usable < 480) throw corrupt("the page layout");
    const pager_ = pager(read, size, pageSize);
    if (pager_.pageCount < 1) throw corrupt("the file ends inside its first page");

    const db = {
      size,
      pageSize,
      pageCount: pager_.pageCount,
      encoding: ["", "UTF-8", "UTF-16 LE", "UTF-16 BE"][encoding],
      wal: head[18] === 2 || head[19] === 2,
      version: u32(head, 96),
      pager: pager_,
      objects: [],
      async cell(pageNo, bytes, info, i, maxText) {
        let pos = u16(bytes, info.ptrs + i * 2);
        if (pos >= bytes.length) throw corrupt("a cell is outside its page");
        const isTable = info.type === TABLE_LEAF;
        if (info.type === INDEX_INTERIOR) pos += 4;
        const [total, l1] = varint(bytes, pos);
        pos += l1;
        let rowid = null;
        if (isTable) {
          const [r, l2] = varint(bytes, pos);
          pos += l2;
          rowid = typeof r === "bigint" ? r.toString() : r;
        }
        if (typeof total !== "number") throw corrupt("a row is too large");
        const maxLocal = isTable ? usable - 35 : Math.floor(((usable - 12) * 64) / 255) - 23;
        const minLocal = Math.floor(((usable - 12) * 32) / 255) - 23;
        let local = total;
        if (total > maxLocal) {
          const k = minLocal + ((total - minLocal) % (usable - 4));
          local = k <= maxLocal ? k : minLocal;
        }
        if (pos + local > bytes.length || (total > local && pos + local + 4 > bytes.length)) {
          throw corrupt("a row runs off its page");
        }
        const want = Math.min(total, MAX_PAYLOAD);
        let payload;
        if (total === local) {
          payload = bytes.subarray(pos, pos + local);
        } else {
          payload = new Uint8Array(want);
          let got = Math.min(local, want);
          payload.set(bytes.subarray(pos, pos + got));
          let next = u32(bytes, pos + local);
          for (let hops = 0; got < want && next; hops++) {
            if (hops > pager_.pageCount) throw corrupt("an overflow chain loops");
            const ov = await pager_.page(next);
            const take = Math.min(usable - 4, want - got);
            payload.set(ov.subarray(4, 4 + take), got);
            got += take;
            next = u32(ov, 0);
          }
          if (got < want) throw corrupt("an overflow chain ends early");
        }
        return { rowid, values: decodeRecord(payload, encoding, maxText) };
      },
      cursor(rootPage, index) {
        return new Cursor(db, rootPage, index);
      },
    };
    await readSchema(db);
    return db;
  }

  // ---- The schema ----

  async function readSchema(db) {
    const cur = db.cursor(1, false);
    cur.maxText = MAX_PAYLOAD; // the SQL of a wide table is long and is read whole
    const rows = await cur.rows(0, MAX_OBJECTS);
    const out = [];
    for (const { values: v } of rows) {
      const [type, name, table, rootPage, sql] = v;
      if (typeof type !== "string" || typeof name !== "string") continue;
      if (!["table", "view", "index", "trigger"].includes(type)) continue;
      const o = {
        type,
        name,
        table: typeof table === "string" ? table : name,
        root: typeof rootPage === "number" ? rootPage : 0,
        sql: typeof sql === "string" ? sql : "",
        internal: name.startsWith("sqlite_"),
        virtual: false,
        withoutRowId: false,
        columns: [],
        rowidAt: -1,
        cursor: null,
      };
      if (type === "table") {
        o.virtual = /^\s*create\s+virtual\s+table\b/i.test(o.sql);
        o.withoutRowId = /\bwithout\s+rowid\s*;?\s*$/i.test(stripComments(o.sql));
        o.columns = parseColumns(o.sql);
      }
      out.push(o);
    }
    const rank = { table: 0, view: 1, index: 2, trigger: 3 };
    out.sort((a, b) => rank[a.type] - rank[b.type] || a.name.localeCompare(b.name));
    db.objects = out;
    db.truncatedSchema = rows.length >= MAX_OBJECTS;
  }

  /** Whether the rows of an object can be listed: a table with its own pages. */
  function hasRows(o) {
    return o.type === "table" && !o.virtual && o.root > 0;
  }

  /** A cursor over the rows of a table (the same one every time, so what it found is kept). */
  function rowsOf(db, o) {
    if (!o.cursor) o.cursor = db.cursor(o.root, o.withoutRowId);
    return o.cursor;
  }

  /**
   * The names to show over the rows of table `o`, and the values of one record laid out for them:
   * `layout(o)` gives { names, fit(row) } where fit turns { rowid, values } into one value per name.
   */
  function layout(o) {
    const cols = o.columns;
    // The order the values are stored in. A WITHOUT ROWID table keeps its primary key first.
    let order = cols.map((c, i) => i).filter((i) => !cols[i].virtual);
    if (o.withoutRowId) {
      const pk = order.filter((i) => cols[i].pk > 0).sort((x, y) => cols[x].pk - cols[y].pk);
      order = pk.concat(order.filter((i) => !(cols[i].pk > 0)));
    }
    const showRowid = !o.withoutRowId && !cols.some((c) => c.ipk && !c.virtual);
    const names = cols.map((c) => c.name);
    if (showRowid) names.unshift("rowid");
    return {
      names: names.length ? names : null,
      fit(row) {
        // A table whose SQL could not be read: show what the record holds.
        const out = cols.length ? cols.map(() => null) : row.values.slice();
        order.forEach((ci, k) => {
          let v = k < row.values.length ? row.values[k] : null;
          if (cols[ci].ipk && !o.withoutRowId && v === null) v = row.rowid;
          out[ci] = v;
        });
        if (showRowid) out.unshift(row.rowid);
        return out;
      },
    };
  }

  function stripComments(sql) {
    return sql.replace(/\/\*[\s\S]*?\*\//g, " ").replace(/--[^\n]*/g, " ");
  }

  /** The columns of a CREATE TABLE statement: [{ name, type, ipk, virtual }]; [] if unreadable. */
  function parseColumns(sql) {
    const defs = [];
    let depth = 0;
    let cur = "";
    let started = false;
    for (let i = 0; i < sql.length; i++) {
      const c = sql[i];
      if (c === "-" && sql[i + 1] === "-") {
        while (i < sql.length && sql[i] !== "\n") i++;
        continue;
      }
      if (c === "/" && sql[i + 1] === "*") {
        const end = sql.indexOf("*/", i + 2);
        i = end < 0 ? sql.length : end + 1;
        continue;
      }
      if (c === '"' || c === "'" || c === "`" || c === "[") {
        const close = c === "[" ? "]" : c;
        let j = i + 1;
        for (; j < sql.length; j++) {
          if (sql[j] === close) {
            if (close !== "]" && sql[j + 1] === close) j++;
            else break;
          }
        }
        if (started) cur += sql.slice(i, j + 1);
        i = j;
        continue;
      }
      if (c === "(") {
        depth++;
        if (depth === 1 && !started) {
          started = true;
          continue;
        }
      } else if (c === ")") {
        depth--;
        if (depth === 0 && started) {
          defs.push(cur);
          cur = "";
          break;
        }
      } else if (c === "," && depth === 1) {
        defs.push(cur);
        cur = "";
        continue;
      }
      if (started) cur += c;
    }
    if (depth !== 0 && started === false) return [];

    const cols = [];
    const tablePk = [];
    for (const raw of defs) {
      const d = raw.trim();
      if (!d) continue;
      const pk =
        /^(?:constraint\s+(?:"[^"]*"|`[^`]*`|\[[^\]]*\]|\S+)\s+)?primary\s+key\s*\(([^)]*)\)/i.exec(
          d,
        );
      if (pk) {
        const names = pk[1].split(",");
        names.forEach((n) => tablePk.push(unquote(n.trim().split(/\s+/)[0])));
        continue;
      }
      if (/^(constraint|primary|unique|check|foreign)\b/i.test(d)) continue;
      const m =
        /^("(?:[^"]|"")*"|`(?:[^`]|``)*`|\[[^\]]*\]|'(?:[^']|'')*'|[^\s]+)\s*([\s\S]*)$/.exec(d);
      if (!m) continue;
      const rest = m[2];
      const typeText = rest
        .split(
          /\b(?:primary|not|null|unique|check|default|collate|references|generated|as|constraint)\b/i,
        )[0]
        .trim();
      cols.push({
        name: unquote(m[1]),
        type: typeText,
        ipk:
          /\bprimary\s+key\b/i.test(rest) && /^integer$/i.test(typeText) && !/\bdesc\b/i.test(rest),
        virtual: /\bas\s*\(/i.test(rest) && !/\bstored\b/i.test(rest),
        pk: /\bprimary\s+key\b/i.test(rest) ? 1 : 0,
      });
    }
    tablePk.forEach((n, rank) => {
      const c = cols.find((x) => x.name === n);
      if (!c) return;
      c.pk = rank + 1;
      if (tablePk.length === 1 && /^integer$/i.test(c.type)) c.ipk = true;
    });
    return cols;
  }

  function unquote(s) {
    const c = s[0];
    if (c === '"' || c === "`" || c === "'")
      return s
        .slice(1, -1)
        .split(c + c)
        .join(c);
    if (c === "[") return s.slice(1, -1);
    return s;
  }

  /** A cell as plain text, for searching and copying. */
  function cellText(v) {
    if (v === null) return "";
    if (typeof v === "object") return v.blob !== undefined ? v.hex : "";
    return String(v);
  }

  /**
   * Finds the rows of `rows` (a cursor) with text containing `query` in any cell (any case),
   * looking at up to `limit` rows, from the first. Calls `progress(scanned)` now and then;
   * `stop()` says to give up. Returns { hits: [{ index, row }], scanned, complete }.
   */
  async function search(
    db,
    cursor,
    query,
    { limit = 200000, maxHits = 5000, progress, stop } = {},
  ) {
    const q = query.toLowerCase();
    const hits = [];
    const batch = 200;
    let scanned = 0;
    let complete = false;
    while (scanned < limit && hits.length < maxHits) {
      if (stop && stop()) break;
      const rows = await cursor.rows(scanned, Math.min(batch, limit - scanned));
      if (!rows.length) {
        complete = true;
        break;
      }
      rows.forEach((row, k) => {
        const hit =
          (row.rowid !== null && String(row.rowid).includes(q)) ||
          row.values.some((v) => cellText(v).toLowerCase().includes(q));
        if (hit && hits.length < maxHits) hits.push({ index: scanned + k, row });
      });
      scanned += rows.length;
      if (progress) progress(scanned);
    }
    return { hits, scanned, complete };
  }

  root.Sqlite = {
    EXTENSIONS,
    SqliteError,
    open,
    hasRows,
    rowsOf,
    layout,
    parseColumns,
    decodeRecord,
    cellText,
    search,
    varint,
  };
})(typeof globalThis !== "undefined" ? globalThis : this);
