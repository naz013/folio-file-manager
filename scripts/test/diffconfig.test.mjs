import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const dir = new URL("../../src-tauri/resources/plugins/diff-config-viewer/", import.meta.url);
const ctx = vm.createContext({});
for (const f of ["diff.js", "config.js"]) {
  vm.runInContext(readFileSync(new URL(f, dir), "utf8"), ctx);
}
const { Diff, Config } = ctx;
const plain = (v) => JSON.parse(JSON.stringify(v));

/** The tree as plain data: maps and lists become objects and arrays, values their text. */
function toJs(n) {
  if (n.t === "val") return n.v;
  if (n.t === "seq") return n.c.map(toJs);
  if (!n.c.length && n.v !== undefined) return n.v;
  return Object.fromEntries(n.c.map((c) => [c.k, toJs(c)]));
}
const read = (kind, text) => {
  const r = Config.parse(kind, text);
  assert.ok(r.root, `parsed: ${JSON.stringify(r.error)}`);
  return r.root;
};

// ---- diff

const GIT = `diff --git a/src/a.txt b/src/a.txt
index 111..222 100644
--- a/src/a.txt
+++ b/src/a.txt
@@ -1,4 +1,4 @@ fn main
 one
-two
+TWO
+extra
 three
@@ -10 +11 @@
-old
+new
\\ No newline at end of file
diff --git a/new.txt b/new.txt
new file mode 100644
--- /dev/null
+++ b/new.txt
@@ -0,0 +1,2 @@
+a
+b
diff --git a/img.png b/img.png
Binary files a/img.png and b/img.png differ
`;

test("a git diff is split into files, hunks and numbered lines", () => {
  const d = Diff.parse(GIT);
  assert.ok(d.unified);
  assert.deepEqual(plain(d.files.map((f) => [f.name, f.status, f.add, f.del, f.hunks.length])), [
    ["src/a.txt", "modified", 3, 2, 2],
    ["new.txt", "added", 2, 0, 1],
    ["img.png", "binary", 0, 0, 0],
  ]);
  const h = d.files[0].hunks[0];
  assert.deepEqual(plain(h.lines.map((l) => [l.t, l.text, l.o, l.n])), [
    ["ctx", "one", 1, 1],
    ["del", "two", 2, 0],
    ["add", "TWO", 0, 2],
    ["add", "extra", 0, 3],
    ["ctx", "three", 3, 4],
  ]);
  assert.equal(d.files[0].hunks[1].lines[2].t, "note");
});

test("a plain diff -u with several files is read too", () => {
  const d = Diff.parse(
    "--- a/x\t2020\n+++ b/x\t2021\n@@ -1 +1 @@\n-a\n+b\n--- a/y\n+++ b/y\n@@ -1 +1 @@\n-c\n+d\n",
  );
  assert.deepEqual(plain(d.files.map((f) => [f.name, f.add, f.del])), [
    ["x", 1, 1],
    ["y", 1, 1],
  ]);
});

test("text that is not a unified diff says so", () => {
  assert.equal(Diff.parse("hello\nworld\n").unified, false);
});

test("a hunk's blank context line (trailing space stripped) stays in the hunk", () => {
  const d = Diff.parse("--- a\n+++ b\n@@ -1,3 +1,3 @@\n a\n\n-b\n+c\n");
  assert.deepEqual(plain(d.files[0].hunks[0].lines.map((l) => l.t)), ["ctx", "ctx", "del", "add"]);
});

test("a removed line that starts with dashes is a removal, not a file header", () => {
  const d = Diff.parse("--- a/x\n+++ b/x\n@@ -1,2 +1,1 @@\n--- not a header\n keep\n");
  assert.equal(d.files.length, 1);
  assert.deepEqual(plain(d.files[0].hunks[0].lines.map((l) => l.t)), ["del", "ctx"]);
});

test("unified rows list each file, hunk and line; starts point at the files", () => {
  const d = Diff.parse(GIT);
  const { rows, starts } = Diff.rows(d, "unified");
  assert.equal(rows[starts[0]].r, "file");
  assert.equal(rows[starts[1]].fi, 1);
  assert.ok(rows.some((r) => r.r === "line" && r.t === "add" && r.text === "TWO"));
});

test("split rows put the deleted and added lines of a change side by side", () => {
  const d = Diff.parse(GIT);
  const { rows } = Diff.rows(d, "split");
  const pairs = rows.filter((r) => r.r === "pair");
  assert.deepEqual(plain(pairs.slice(0, 4).map((p) => [p.l && p.l.text, p.rt && p.rt.text])), [
    ["one", "one"],
    ["two", "TWO"],
    [null, "extra"],
    ["three", "three"],
  ]);
});

// ---- YAML

test("YAML: maps, lists, nesting, comments and scalars", () => {
  const t = read(
    "yaml",
    `# top
name: demo   # trailing
version: 1.2
on: yes
empty:
list:
  - a
  - b: 1
    c: two
  - [x, y]
nested:
  deep:
    key: "quoted: value"
flow: {a: 1, b: [2, 3]}
`,
  );
  assert.deepEqual(plain(toJs(t)), {
    name: "demo",
    version: "1.2",
    on: "yes",
    empty: "",
    list: ["a", { b: "1", c: "two" }, ["x", "y"]],
    nested: { deep: { key: '"quoted: value"' } },
    flow: { a: "1", b: ["2", "3"] },
  });
  assert.equal(t.c.find((c) => c.k === "version").vt, "num");
  assert.equal(t.c.find((c) => c.k === "on").vt, "lit");
  assert.equal(t.c.find((c) => c.k === "empty").vt, "null");
});

test("YAML: a list at the indent of its key, block scalars and documents", () => {
  const t = read("yaml", "k:\n- a\n- b\ntext: |\n  line one\n  line two\nfold: >\n  a\n  b\n");
  assert.deepEqual(plain(toJs(t)), { k: ["a", "b"], text: "line one\nline two", fold: "a b" });
  const docs = read("yaml", "---\na: 1\n---\nb: 2\n");
  assert.deepEqual(plain(toJs(docs)), [{ a: "1" }, { b: "2" }]);
});

test("YAML: mistakes name their line", () => {
  assert.equal(Config.parse("yaml", "a: 1\n  b: 2\n").error.line, 1);
  assert.equal(Config.parse("yaml", "a:\n\tb: 1\n").error.line, 1);
  assert.ok(Config.parse("yaml", "a: [1, 2\nb: 3\n").error);
});

// ---- TOML

test("TOML: tables, arrays of tables, dotted keys, inline values", () => {
  const t = read(
    "toml",
    `title = "x" # c
[owner]
name = 'Tom'
born = 1979-05-27T07:32:00Z
[servers.alpha]
ip = "10.0.0.1"
ports = [ 8000,
  8001 ]
a.b = true
[[products]]
name = "Hammer"
[[products]]
name = "Nail"
size = { w = 1, h = 2 }
text = """
two
lines"""
`,
  );
  assert.deepEqual(plain(toJs(t)), {
    title: '"x"',
    owner: { name: '"Tom"', born: "1979-05-27T07:32:00Z" },
    servers: { alpha: { ip: '"10.0.0.1"', ports: ["8000", "8001"], a: { b: "true" } } },
    products: [
      { name: '"Hammer"' },
      { name: '"Nail"', size: { w: "1", h: "2" }, text: '"two\\nlines"' },
    ],
  });
});

test("TOML: mistakes name their line", () => {
  assert.equal(Config.parse("toml", "a = 1\nb = \nc = 2\n").error.line, 1);
  assert.ok(Config.parse("toml", "a = 1\na = 2\n").error.m.includes("twice"));
  assert.equal(Config.parse("toml", "[t\n").error.line, 0);
});

// ---- XML

test("XML: elements, attributes, text, CDATA, comments and entities", () => {
  const t = read(
    "xml",
    `<?xml version="1.0"?>
<!DOCTYPE note>
<root id="1" name='a&amp;b'>
  <!-- note -->
  <item>one &lt; two</item>
  <empty/>
  <group><item>x</item><item><![CDATA[<raw & >]]></item></group>
</root>`,
  );
  assert.equal(t.k, "root");
  assert.deepEqual(
    plain(t.c.map((c) => [c.k, c.v])),
    [
      ["@id", "1"],
      ["@name", "a&b"],
      ["item", "one < two"],
      ["empty", null],
      ["group", null],
    ].map(([k, v]) => [k, v ?? null]),
  );
  assert.deepEqual(plain(t.c[4].c.map((c) => c.v)), ["x", "<raw & >"]);
});

test("XML: mistakes name their line", () => {
  assert.deepEqual(plain(Config.parse("xml", "<a>\n<b>\n</a>").error), {
    line: 2,
    m: "</a> closes <b>",
  });
  assert.ok(Config.parse("xml", "<a>").error.m.includes("never closed"));
  assert.equal(Config.parse("xml", "<a/><b/>").error.m, "More than one root element");
});

// ---- the tree

test("flatten shows only the children of open nodes; paths and search follow the tree", () => {
  const t = read("yaml", "a:\n  b:\n    - x\n    - y: needle\nc: 1\n");
  assert.equal(Config.flatten(t, new Set(), 100).length, 1);
  assert.equal(Config.flatten(t, new Set([t.id]), 100).length, 3);
  const all = new Set(Config.openable(t, 50, 1000));
  assert.equal(Config.flatten(t, all, 100).length, 7);
  assert.equal(Config.flatten(t, all, 4).length, 4);
  const { hits } = Config.search(t, "needle", 10);
  assert.equal(hits.length, 1);
  assert.equal(Config.pathOf(hits[0]), "a.b[1].y");
  assert.equal(Config.search(t, "B", 10).hits.length, 1);
});
