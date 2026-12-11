import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import vm from "node:vm";

const dir = new URL("../../src-tauri/resources/plugins/sqlite-viewer/", import.meta.url);
const ctx = vm.createContext({ TextDecoder, DataView, Uint8Array, Promise });
vm.runInContext(readFileSync(new URL("sqlite.js", dir), "utf8"), ctx);
const { Sqlite } = ctx;
const plain = (v) => JSON.parse(JSON.stringify(v));

const { DatabaseSync } = await import("node:sqlite");
const tmp = mkdtempSync(join(tmpdir(), "folio-sqlite-"));
process.on("exit", () => rmSync(tmp, { recursive: true, force: true }));

/** A database file made by `fill(db)`, read back as bytes. */
function make(name, fill, pragmas = "") {
  const file = join(tmp, name);
  const db = new DatabaseSync(file);
  if (pragmas) db.exec(pragmas);
  fill(db);
  db.close();
  return new Uint8Array(readFileSync(file));
}
/** The `read` the page has: pieces of the bytes, never more than 1 MB; counts its calls. */
function reader(bytes) {
  const r = async (offset, length) => {
    r.calls++;
    assert.ok(length <= 1024 * 1024, "reads at most 1 MB");
    return bytes.subarray(offset, Math.min(offset + length, bytes.length));
  };
  r.calls = 0;
  return r;
}
const openBytes = (bytes) => Sqlite.open(reader(bytes), bytes.length);
const table = (db, name) => db.objects.find((o) => o.name === name);
async function allRows(db, name) {
  const o = table(db, name);
  const cur = Sqlite.rowsOf(db, o);
  const rows = await cur.rows(0, 1e9);
  const lay = Sqlite.layout(o);
  return { names: plain(lay.names), rows: plain(rows.map((r) => lay.fit(r))) };
}

const small = make("small.sqlite", (db) => {
  db.exec(`
    CREATE TABLE people (id INTEGER PRIMARY KEY, name TEXT NOT NULL, score REAL, note BLOB, born INTEGER);
    INSERT INTO people VALUES (1, 'Ada', 9.5, x'dead', 1815), (2, 'Grace', NULL, NULL, 1906),
      (3, 'Zoë ✓', 3, x'', 9007199254740993);
    CREATE TABLE "odd name" ("a b" TEXT, [c] INT, 'd' INT DEFAULT (abs(-2)), PRIMARY KEY ("a b", c));
    INSERT INTO "odd name" VALUES ('x', 1, 2);
    CREATE INDEX people_name ON people(name);
    CREATE VIEW v AS SELECT name FROM people;
    CREATE TRIGGER t AFTER INSERT ON people BEGIN SELECT 1; END;
    CREATE TABLE empty (x);
  `);
});

test("reads the header and lists tables, views, indexes and triggers with their SQL", async () => {
  const db = await openBytes(small);
  assert.equal(db.pageSize, 4096);
  assert.equal(db.encoding, "UTF-8");
  assert.equal(db.wal, false);
  assert.deepEqual(plain(db.objects.map((o) => `${o.type}:${o.name}`)), [
    "table:empty",
    "table:odd name",
    "table:people",
    "view:v",
    "index:people_name",
    "index:sqlite_autoindex_odd name_1",
    "trigger:t",
  ]);
  assert.match(table(db, "people").sql, /^CREATE TABLE people/);
  assert.equal(table(db, "v").sql, "CREATE VIEW v AS SELECT name FROM people");
  assert.equal(Sqlite.hasRows(table(db, "people")), true);
  assert.equal(Sqlite.hasRows(table(db, "v")), false);
  assert.equal(Sqlite.hasRows(table(db, "people_name")), false);
});

test("reads rows with every kind of value, the rowid standing in for an INTEGER PRIMARY KEY", async () => {
  const db = await openBytes(small);
  const { names, rows } = await allRows(db, "people");
  assert.deepEqual(names, ["id", "name", "score", "note", "born"]);
  assert.deepEqual(rows[0], [1, "Ada", 9.5, { blob: 2, hex: "de ad" }, 1815]);
  assert.deepEqual(rows[1], [2, "Grace", null, null, 1906]);
  assert.deepEqual(rows[2], [3, "Zoë ✓", 3, { blob: 0, hex: "" }, "9007199254740993"]);
});

test("column names come from the SQL, quoted names and constraints included", () => {
  const cols = Sqlite.parseColumns(
    `CREATE TABLE "odd ""name""" (\n "a b" TEXT, -- comment, with a comma\n [c] INT /* x, y */, 'd' VARCHAR(10, 2) DEFAULT (1, 2),\n g INTEGER GENERATED ALWAYS AS (c * 2),\n PRIMARY KEY ("a b", c), CHECK (c > 0))`,
  );
  assert.deepEqual(
    plain(cols).map((c) => [c.name, c.type, c.ipk, c.virtual]),
    [
      ["a b", "TEXT", false, false],
      ["c", "INT", false, false],
      ["d", "VARCHAR(10, 2)", false, false],
      ["g", "INTEGER", false, true],
    ],
  );
  assert.deepEqual(
    plain(Sqlite.parseColumns("CREATE TABLE t (id INTEGER, PRIMARY KEY (id))")).map((c) => c.ipk),
    [true],
  );
  assert.deepEqual(plain(Sqlite.parseColumns("garbage")), []);
});

test("a table without an INTEGER PRIMARY KEY shows its rowid first", async () => {
  const db = await openBytes(small);
  const { names, rows } = await allRows(db, "odd name");
  assert.deepEqual(names, ["rowid", "a b", "c", "d"]);
  assert.deepEqual(rows, [[1, "x", 1, 2]]);
  assert.deepEqual((await allRows(db, "empty")).rows, []);
});

const big = make("big.db", (db) => {
  db.exec(`
    CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT, body TEXT);
    CREATE TABLE blobs (id INTEGER PRIMARY KEY, data BLOB, after TEXT);
    CREATE TABLE kv (k TEXT PRIMARY KEY, v INTEGER) WITHOUT ROWID;
    CREATE TABLE late (a TEXT, b TEXT PRIMARY KEY, c TEXT, d TEXT) WITHOUT ROWID;
    INSERT INTO late VALUES ('A', 'B', 'C', 'D');
    CREATE TABLE gen (a INTEGER, b INTEGER AS (a * 2) VIRTUAL, c INTEGER);
    INSERT INTO gen VALUES (1, 5);
  `);
  db.exec("BEGIN");
  const add = db.prepare("INSERT INTO items VALUES (?, ?, ?)");
  for (let i = 1; i <= 5000; i++)
    add.run(i, `item ${i}`, i % 97 === 0 ? "x".repeat(20000) : `body ${i}`);
  const kv = db.prepare("INSERT INTO kv VALUES (?, ?)");
  for (let i = 0; i < 3000; i++) kv.run(`key${String((i * 7919) % 3000).padStart(5, "0")}`, i);
  db.prepare("INSERT INTO blobs VALUES (1, ?, 'tail')").run(new Uint8Array(300000).fill(7));
  db.exec("COMMIT");
});

test("walks a tree of many pages in order, and pages through it", async () => {
  const db = await openBytes(big);
  assert.ok(db.pageCount > 100);
  const cur = Sqlite.rowsOf(db, table(db, "items"));
  const a = await cur.rows(0, 3);
  assert.deepEqual(plain(a.map((r) => r.rowid)), [1, 2, 3]);
  const mid = await cur.rows(2500, 100);
  assert.deepEqual(
    plain(mid.map((r) => r.rowid)),
    Array.from({ length: 100 }, (_, i) => 2501 + i),
  );
  const tail = await cur.rows(4990, 100);
  assert.equal(tail.length, 10);
  assert.equal(tail[9].values[1], "item 5000");
  assert.deepEqual(plain(cur.known()), { count: 5000, exact: true });
  assert.deepEqual(plain(await cur.rows(6000, 10)), []);
});

test("rows that spill onto overflow pages are read, text is cut for display", async () => {
  const db = await openBytes(big);
  const cur = Sqlite.rowsOf(db, table(db, "items"));
  const [row] = await cur.rows(96, 1); // id 97
  assert.equal(row.rowid, 97);
  assert.equal(row.values[2].length, 1001);
  assert.ok(row.values[2].startsWith("xxx") && row.values[2].endsWith("x…"));
  const [b] = await Sqlite.rowsOf(db, table(db, "blobs")).rows(0, 1);
  assert.deepEqual(plain(b.values[1]), { blob: 300000, hex: "07 ".repeat(15) + "07" });
  assert.deepEqual(plain(b.values[2]), { skipped: 4 }); // beyond what is loaded of the row
});

test("a WITHOUT ROWID table is read from its index tree, in key order", async () => {
  const db = await openBytes(big);
  const o = table(db, "kv");
  assert.equal(o.withoutRowId, true);
  const { names, rows } = await allRows(db, "kv");
  assert.deepEqual(names, ["k", "v"]);
  assert.equal(rows.length, 3000);
  const keys = rows.map((r) => r[0]);
  assert.deepEqual(keys, [...keys].sort());
});

test("generated columns that are not stored read as empty", async () => {
  const db = await openBytes(big);
  const { names, rows } = await allRows(db, "gen");
  assert.deepEqual(names, ["rowid", "a", "b", "c"]);
  assert.deepEqual(rows, [[1, 1, null, 5]]);
});

test("counting is bounded and stops where it was told to, then goes on", async () => {
  const db = await openBytes(big);
  const cur = Sqlite.rowsOf(db, table(db, "items"));
  await cur.fill(Infinity, 3);
  const k = cur.known();
  assert.equal(k.exact, false);
  assert.ok(k.count > 0 && k.count < 5000);
  await cur.fill(Infinity);
  assert.deepEqual(plain(cur.known()), { count: 5000, exact: true });
});

test("reads only 1 MB pieces and keeps a few in memory", async () => {
  const r = reader(big);
  const db = await Sqlite.open(r, big.length);
  const cur = Sqlite.rowsOf(db, table(db, "items"));
  await cur.rows(0, 5000);
  assert.ok(r.calls <= Math.ceil(big.length / 1048576) * 3 + 2, `calls: ${r.calls}`);
});

test("search finds rows with the text in any cell, in any case, and can be stopped", async () => {
  const db = await openBytes(big);
  const cur = Sqlite.rowsOf(db, table(db, "items"));
  const r = await Sqlite.search(db, cur, "ITEM 49");
  assert.equal(r.complete, true);
  assert.equal(r.scanned, 5000);
  assert.deepEqual(plain(r.hits.slice(0, 2).map((h) => h.row.rowid)), [49, 490]);
  assert.equal(r.hits[0].index, 48);
  const limited = await Sqlite.search(db, cur, "item", { limit: 400, maxHits: 50 });
  assert.equal(limited.hits.length, 50);
  assert.equal(limited.complete, false);
  let calls = 0;
  const stopped = await Sqlite.search(db, cur, "nothing like this", { stop: () => ++calls > 2 });
  assert.equal(stopped.complete, false);
  assert.ok(stopped.scanned > 0 && stopped.scanned < 5000);
});

for (const [enc, name] of [
  ["UTF-16le", "UTF-16 LE"],
  ["UTF-16be", "UTF-16 BE"],
]) {
  test(`reads text in ${name}`, async () => {
    const bytes = make(
      `${enc}.sqlite3`,
      (db) => {
        db.exec("CREATE TABLE t (s TEXT); INSERT INTO t VALUES ('héllo ✓'), ('日本語');");
      },
      `PRAGMA encoding='${enc}';`,
    );
    const db = await openBytes(bytes);
    assert.equal(db.encoding, name);
    assert.deepEqual((await allRows(db, "t")).rows, [
      [1, "héllo ✓"],
      [2, "日本語"],
    ]);
  });
}

test("says when a database uses a write-ahead log", async () => {
  const bytes = make(
    "wal.sqlite",
    (db) => db.exec("CREATE TABLE t (x)"),
    "PRAGMA journal_mode=WAL;",
  );
  assert.equal((await openBytes(bytes)).wal, true);
});

test("a view or virtual table has no rows to list", async () => {
  const bytes = make("fts.sqlite", (db) => {
    try {
      db.exec("CREATE VIRTUAL TABLE docs USING fts5(a)");
    } catch {
      db.exec("CREATE TABLE docs (a)");
    }
  });
  const db = await openBytes(bytes);
  const docs = table(db, "docs");
  if (docs.virtual) assert.equal(Sqlite.hasRows(docs), false);
});

test("a file that is not SQLite is refused with a clear code", async () => {
  for (const bytes of [
    new Uint8Array(0),
    new Uint8Array(500).fill(65),
    new TextEncoder().encode("SQLite format 3\0" + "x".repeat(200)),
    new Uint8Array(4096),
  ]) {
    await assert.rejects(
      openBytes(bytes),
      (e) => e.code === "not-sqlite" && /not a SQLite database/.test(e.message),
    );
  }
});

test("a damaged database is an error, never a hang or a crash", async () => {
  // Cut short.
  const cut = big.slice(0, 4096 * 5);
  const db0 = await openBytes(cut);
  await assert.rejects(
    Sqlite.rowsOf(db0, table(db0, "items")).rows(0, 5000),
    (e) => e.code === "corrupt",
  );
  // Pages overwritten with noise.
  const noisy = big.slice();
  for (let i = 4096 * 2; i < noisy.length; i++) noisy[i] = (i * 2654435761) >>> 24;
  let failed = 0;
  try {
    const db = await openBytes(noisy);
    for (const o of db.objects.filter(Sqlite.hasRows)) {
      try {
        await Sqlite.rowsOf(db, o).rows(0, 100000);
      } catch (e) {
        assert.equal(e.code, "corrupt");
        failed++;
      }
    }
  } catch (e) {
    assert.equal(e.code, "corrupt");
    failed++;
  }
  assert.ok(failed > 0);
  // A tree that points back at itself.
  const loop = small.slice();
  const dv = new DataView(loop.buffer);
  const rootPage = (o) => o.root;
  const db1 = await openBytes(loop);
  const p = rootPage(table(db1, "people"));
  const off = (p - 1) * 4096;
  loop[off] = 5; // pretend it is an interior table page whose only child is itself
  dv.setUint16(off + 3, 1);
  dv.setUint32(off + 8, p);
  dv.setUint16(off + 12, 100);
  dv.setUint32(off + 100, p);
  const db2 = await openBytes(loop);
  await assert.rejects(
    Sqlite.rowsOf(db2, table(db2, "people")).rows(0, 10),
    (e) => e.code === "corrupt",
  );
});

test("never writes: the page has no way to", () => {
  writeFileSync(join(tmp, "keep"), "x");
  const src = readFileSync(new URL("sqlite.js", dir), "utf8");
  assert.doesNotMatch(src, /\b(write|writeFile|eval|Function|innerHTML)\b/);
});

test("a count and a page read at the same time do not disturb each other", async () => {
  const db = await openBytes(big);
  const cur = Sqlite.rowsOf(db, table(db, "items"));
  const [rows, , more] = await Promise.all([
    cur.rows(100, 50),
    cur.fill(Infinity, 5),
    cur.rows(4000, 20),
  ]);
  assert.deepEqual(
    plain(rows.map((r) => r.rowid)),
    Array.from({ length: 50 }, (_, i) => 101 + i),
  );
  assert.deepEqual(
    plain(more.map((r) => r.rowid)),
    Array.from({ length: 20 }, (_, i) => 4001 + i),
  );
  await cur.fill(Infinity);
  assert.deepEqual(plain(cur.known()), { count: 5000, exact: true });
});

test("a WITHOUT ROWID table whose key is not first still shows each value under its column", async () => {
  const db = await openBytes(big);
  const { names, rows } = await allRows(db, "late");
  assert.deepEqual(names, ["a", "b", "c", "d"]);
  assert.deepEqual(rows, [["A", "B", "C", "D"]]);
});

test("the SQL of a wide table is read whole and every column is found", async () => {
  const cols = Array.from({ length: 120 }, (_, i) => `column_number_${i} TEXT`).join(", ");
  const bytes = make("wide.sqlite", (db) => {
    db.exec(`CREATE TABLE wide (${cols}); INSERT INTO wide (column_number_119) VALUES ('last');`);
  });
  const db = await openBytes(bytes);
  const o = table(db, "wide");
  assert.ok(o.sql.length > 2000 && !o.sql.endsWith("\u2026"));
  assert.equal(o.columns.length, 120);
  const { rows } = await allRows(db, "wide");
  assert.equal(rows[0][120], "last");
});
