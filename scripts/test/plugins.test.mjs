import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";
import {
  actionsFor,
  cleanGrants,
  createBridge,
  HARDEN,
  isGranted,
  isReady,
  load,
  pageCsp,
  pageDoc,
  parseManifest,
  previewFor,
} from "../../src/lib/plugins.ts";

const good = {
  id: "demo",
  name: "Demo",
  version: "1.0.0",
  description: "Does things",
  permissions: ["selection", "read", "notify"],
  actions: [
    { id: "count", title: "Count words", extensions: ["TXT", ".md"], multiple: true },
    { id: "tidy", title: "Tidy", kinds: ["folder"] },
  ],
  previews: [{ id: "csv", title: "Table", extensions: ["csv"] }],
};

const parse = (obj, id = "demo") => parseManifest(id, JSON.stringify(obj));

test("a good manifest is read, with defaults and normalised extensions", () => {
  const r = parse(good);
  assert.ok(r.ok);
  assert.equal(r.manifest.entry, "index.html");
  assert.deepEqual(r.manifest.actions[0].extensions, ["txt", "md"]);
  assert.deepEqual(r.manifest.actions[0].kinds, ["file"]);
  assert.equal(r.manifest.actions[1].multiple, false);
  assert.deepEqual(r.manifest.previews[0].extensions, ["csv"]);
});

test("a manifest with something wrong says what, and unknown fields are ignored", () => {
  const bad = (change, text) => {
    const r = parse({ ...good, ...change });
    assert.ok(!r.ok, text);
    assert.match(r.error, new RegExp(text), r.error);
  };
  assert.ok(parse({ ...good, future: { thing: 1 } }).ok);
  assert.ok(!parseManifest("demo", "{nope").ok);
  assert.ok(!parseManifest("demo", "[]").ok);
  bad({ id: "other" }, "folder");
  bad({ name: "" }, "name");
  bad({ name: "x".repeat(61) }, "name");
  bad({ version: undefined }, "version");
  bad({ api: 2 }, "newer Folio");
  bad({ api: "1" }, "api");
  bad({ entry: "../x.html" }, "entry");
  bad({ entry: "/x.html" }, "entry");
  bad({ entry: "a\\b.html" }, "entry");
  bad({ entry: "main.js" }, "entry");
  bad({ permissions: ["write"] }, "Unknown permission");
  bad({ permissions: "read" }, "permissions");
  bad({ permissions: ["read", "notify"] }, "selection");
  bad({ actions: [{ id: "A b", title: "x" }], permissions: ["selection"] }, "id");
  bad(
    {
      actions: [
        { id: "a", title: "x" },
        { id: "a", title: "y" },
      ],
      permissions: ["selection"],
    },
    "Two actions",
  );
  bad({ actions: [{ id: "a", title: "x", kinds: ["disk"] }], permissions: ["selection"] }, "kinds");
  bad(
    { actions: [{ id: "a", title: "x", extensions: ["a b"] }], permissions: ["selection"] },
    "extensions",
  );
  bad({ previews: [{ id: "p", title: "x", extensions: [] }] }, "extensions");
  bad({ previews: [{ id: "p", title: "x\ny", extensions: ["a"] }] }, "title");
});

test("a preview may not claim files that hold secrets, nor more than a few kinds", () => {
  const withExts = (extensions) => ({
    ...good,
    previews: [{ id: "p", title: "x", extensions }],
  });
  for (const ext of ["kdbx", ".PEM", "env", "ppk", "pfx"]) {
    const r = parse(withExts(["txt", ext]));
    assert.ok(!r.ok && /secrets/.test(r.error), ext);
  }
  // Spread over previews or not, the kinds claimed in all are counted.
  const many = Array.from({ length: 21 }, (_, i) => `a${i}`);
  assert.ok(!parse(withExts(many)).ok);
  const split = {
    ...good,
    previews: [
      { id: "p", title: "x", extensions: many.slice(0, 11) },
      { id: "q", title: "y", extensions: many.slice(11) },
    ],
  };
  assert.ok(!parse(split).ok);
  assert.ok(parse(withExts(many.slice(0, 20))).ok);
  // Actions are run on purpose, on files that were picked: they may name any kind.
  const act = {
    ...good,
    actions: [{ id: "a", title: "x", extensions: ["kdbx"] }],
  };
  assert.ok(parse(act).ok);
});

test("the page's first script removes the ways to Folio's commands and to WebRTC", () => {
  const ctx = vm.createContext({});
  ctx.window = ctx;
  vm.runInContext(
    `window.__TAURI_INTERNALS__ = { invoke() {} };
     window.__TAURI__ = {};
     window.ipc = { postMessage() {} };
     window.chrome = { webview: { postMessage() {} } };
     window.RTCPeerConnection = function () {};
     window.webkitRTCPeerConnection = function () {};
     window.keep = 1;`,
    ctx,
  );
  vm.runInContext(HARDEN, ctx);
  const seen = vm.runInContext(
    `({ t: typeof window.__TAURI_INTERNALS__, t2: typeof window.__TAURI__,
        ipc: typeof window.ipc, wv: typeof window.chrome.webview,
        rtc: typeof window.RTCPeerConnection, rtc2: typeof window.webkitRTCPeerConnection,
        keep: window.keep })`,
    ctx,
  );
  assert.deepEqual(
    { ...seen },
    {
      t: "undefined",
      t2: "undefined",
      ipc: "undefined",
      wv: "undefined",
      rtc: "undefined",
      rtc2: "undefined",
      keep: 1,
    },
  );
  // A plugin can't put them back.
  vm.runInContext("window.RTCPeerConnection = function () {}", ctx);
  assert.equal(vm.runInContext("typeof window.RTCPeerConnection", ctx), "undefined");
});

test("a plugin is on only for the version and permissions that were agreed to", () => {
  const { manifest } = parse(good);
  const grant = { version: "1.0.0", permissions: ["selection", "read", "notify"], digest: "aa" };
  assert.ok(isGranted(manifest, grant, "aa"));
  assert.ok(!isGranted(manifest, undefined, "aa"));
  assert.ok(!isGranted(manifest, { ...grant, version: "1.0.1" }, "aa"));
  assert.ok(!isGranted(manifest, { ...grant, permissions: ["selection", "read"] }, "aa"));
  // The same version with other files is not what was agreed to; unreadable files are never on.
  assert.ok(!isGranted(manifest, grant, "bb"));
  assert.ok(!isGranted(manifest, grant, null));
  assert.ok(!isGranted(manifest, { ...grant, digest: "" }, ""), "an approval from before hashes");
  // A plugin that asks for less than was granted stays on.
  const small = parse({ ...good, permissions: ["selection"] }).manifest;
  assert.ok(isGranted(small, grant, "aa"));
});

test("saved grants are cleaned of anything that isn't one", () => {
  assert.deepEqual(cleanGrants(null), {});
  assert.deepEqual(
    cleanGrants({
      a: { version: "1", permissions: ["read", "root"], digest: "d" },
      b: { version: 2, permissions: [] },
      c: "x",
    }),
    { a: { version: "1", permissions: ["read"], digest: "d" } },
  );
});

test("the list shows enabled, changed, broken and manifest-less plugins", () => {
  const grants = {
    demo: { version: "1.0.0", permissions: ["selection", "read", "notify"], digest: "d1" },
  };
  const text = JSON.stringify(good);
  const [on, changed, broken, none, swapped] = load(
    [
      { id: "demo", manifest: text, error: null, digest: "d1" },
      {
        id: "old",
        manifest: text.replace('"demo"', '"old"').replace("1.0.0", "2.0.0"),
        error: null,
        digest: "d1",
      },
      { id: "bad", manifest: "{}", error: null, digest: "d1" },
      { id: "empty", manifest: null, error: "No plugin.json", digest: null },
      { id: "swapped", manifest: text.replace('"demo"', '"swapped"'), error: null, digest: "d2" },
    ],
    {
      ...grants,
      old: { version: "1.0.0", permissions: [], digest: "d1" },
      swapped: { version: "1.0.0", permissions: ["selection", "read", "notify"], digest: "d1" },
    },
  );
  assert.ok(on.enabled && !on.changed);
  assert.ok(!changed.enabled && changed.changed);
  assert.ok(!swapped.enabled && swapped.changed, "same version, other files: off until approved");
  assert.ok(broken.error && !broken.enabled);
  assert.equal(none.error, "No plugin.json");
});

function plugins() {
  const grants = {
    demo: { version: "1.0.0", permissions: ["selection", "read", "notify"], digest: "d1" },
  };
  return load([{ id: "demo", manifest: JSON.stringify(good), error: null, digest: "d1" }], grants);
}

const file = (name) => ({ path: `C:\\x\\${name}`, name, isDir: false });

test("an action is offered for matching files, folders and counts only", () => {
  const p = plugins();
  const ids = (items) => actionsFor(p, items).map((h) => h.action.id);
  assert.deepEqual(ids([file("a.txt")]), ["count"]);
  assert.deepEqual(ids([file("a.MD"), file("b.txt")]), ["count"]);
  assert.deepEqual(ids([file("a.png")]), []);
  assert.deepEqual(ids([file("a.txt"), file("b.png")]), []);
  assert.deepEqual(ids([{ path: "C:\\x", name: "x", isDir: true }]), ["tidy"]);
  // "tidy" is one folder at a time.
  assert.deepEqual(
    ids([
      { path: "C:\\x", name: "x", isDir: true },
      { path: "C:\\y", name: "y", isDir: true },
    ]),
    [],
  );
  assert.deepEqual(ids([]), []);
  assert.deepEqual(ids([file(".txt")]), [], "a name that is only an extension has none");
});

test("a plugin that is off offers nothing", () => {
  const off = load([{ id: "demo", manifest: JSON.stringify(good), error: null, digest: "d1" }], {});
  assert.deepEqual(actionsFor(off, [file("a.txt")]), []);
  assert.equal(previewFor(off, file("a.csv")), null);
});

test("a preview is found by extension, for files only", () => {
  const p = plugins();
  assert.equal(previewFor(p, file("data.CSV"))?.preview.id, "csv");
  assert.equal(previewFor(p, file("data.txt")), null);
  assert.equal(previewFor(p, { path: "C:\\d.csv", name: "d.csv", isDir: true }), null);
});

function bridge(perms, extra = {}) {
  const shown = [];
  const read = [];
  const ranges = [];
  const byteReads = [];
  const imageReads = [];
  let clock = 0;
  const manifest = parse({ ...good, permissions: perms, actions: [] }).manifest;
  const b = createBridge(manifest, {
    notify: (m) => shown.push(m),
    readText: async (p) => {
      read.push(p);
      return { text: `text of ${p}`, truncated: false };
    },
    readRange: async (p, offset, length) => {
      ranges.push([p, offset, length]);
      return { text: "piece", start: offset, end: offset + 5, size: 100 };
    },
    readBytes: async (p, offset, length) => {
      byteReads.push([p, offset, length]);
      return { data: new Uint8Array([1, 2, 3]), start: offset, end: offset + 3, size: 100 };
    },
    readImage: async (p, relative) => {
      imageReads.push([p, relative]);
      return { mime: "image/png", data: new Uint8Array([0x89, 0x50, 0x4e, 0x47]) };
    },
    now: () => clock,
    ...extra,
  });
  return { b, shown, read, ranges, byteReads, imageReads, tick: (ms) => (clock += ms) };
}
const call = (method, params, id = 1) => ({ folio: 1, id, method, params });

test("a call is answered with its own id; what is not a call is ignored", async () => {
  const { b } = bridge(["selection"]);
  b.allow(["C:\\a"]);
  assert.deepEqual(await b.handle(call("selection", undefined, 7)), {
    folio: 1,
    id: 7,
    result: ["C:\\a"],
  });
  for (const junk of [
    null,
    5,
    "x",
    {},
    { id: 1, method: "selection" },
    { folio: 1, id: "1", method: "x" },
  ]) {
    assert.equal(await b.handle(junk), null);
  }
  assert.ok(isReady({ folio: 1, event: "ready" }));
  assert.ok(!isReady({ event: "ready" }));
});

test("a method needs its permission, and an unknown one is an error", async () => {
  const { b, shown, read } = bridge([]);
  b.allow(["C:\\a"]);
  for (const [method, params] of [
    ["selection"],
    ["notify", { message: "hi" }],
    ["read", { path: "C:\\a" }],
  ]) {
    const r = await b.handle(call(method, params));
    assert.match(r.error, /not given/, method);
  }
  assert.match((await b.handle(call("write", { path: "C:\\a" }))).error, /Unknown method/);
  assert.deepEqual([shown, read], [[], []]);
});

test("a plugin reads the files it was handed and no others", async () => {
  const { b, read } = bridge(["read"]);
  b.allow(["C:\\a.txt"]);
  const ok = await b.handle(call("read", { path: "C:\\a.txt" }));
  assert.deepEqual(ok.result, { text: "text of C:\\a.txt", truncated: false });
  for (const path of ["C:\\b.txt", "C:\\a.txt\\..\\b.txt", "c:\\a.txt", 5, undefined]) {
    const r = await b.handle(call("read", { path }));
    assert.match(r.error, /not given|was not/, String(path));
  }
  assert.deepEqual(read, ["C:\\a.txt"]);
  // Runs that overlap don't undo each other, but old ones are forgotten in the end.
  b.allow(["C:\\b.txt"]);
  assert.equal((await b.handle(call("read", { path: "C:\\a.txt" }))).error, undefined);
  for (let i = 0; i < 5; i++) b.allow([`C:\\later${i}`]);
  assert.ok((await b.handle(call("read", { path: "C:\\a.txt" }))).error);
});

test("a plugin id like an object property is not taken for a saved grant", () => {
  const found = [
    {
      id: "constructor",
      manifest: JSON.stringify({ ...good, id: "constructor" }),
      error: null,
      digest: "d",
    },
  ];
  const [p] = load(found, {});
  assert.ok(!p.enabled && !p.changed);
  assert.deepEqual(
    cleanGrants(JSON.parse('{"__proto__": {"version": "1", "permissions": []}}')),
    {},
  );
});

test("a failed read is an error answer, not a crash", async () => {
  const { b } = bridge(["read"], {
    readText: async () => {
      throw "Only in the cloud";
    },
  });
  b.allow(["C:\\a"]);
  assert.equal((await b.handle(call("read", { path: "C:\\a" }))).error, "Only in the cloud");
});

test("messages carry the plugin's name, are cut short, and come at a limited rate", async () => {
  const { b, shown, tick } = bridge(["notify"]);
  await b.handle(call("notify", { message: "x".repeat(500) }));
  assert.equal(shown[0].length, "Demo (plugin): ".length + 200);
  assert.match((await b.handle(call("notify", { message: 5 }))).error, /text/);
  for (let i = 0; i < 4; i++)
    assert.equal((await b.handle(call("notify", { message: "m" }))).error, undefined);
  assert.match((await b.handle(call("notify", { message: "m" }))).error, /Too many/);
  tick(6000);
  assert.equal((await b.handle(call("notify", { message: "m" }))).error, undefined);
});

test("a name or text can't hide characters or pass for Folio or Windows", async () => {
  for (const name of [
    "Folio",
    "Windows Security",
    "W\u200Bindows",
    "ＦＯＬＩＯ updates",
    "fol-io",
  ]) {
    assert.ok(!parse({ ...good, name }).ok, name);
  }
  assert.ok(parse({ ...good, name: "Text tools" }).ok);
  assert.ok(!parse({ ...good, description: "a\u202Eb" }).ok, "bidi override");
  const { b, shown } = bridge(["notify"]);
  await b.handle(call("notify", { message: "line one\n\u202Eline\ttwo\u0007" }));
  assert.equal(shown[0], "Demo (plugin): line one line two");
  assert.match((await b.handle(call("notify", { message: "\n \u200B" }))).error, /text/);
});

test("files are readable for a minute after a run, not for ever", async () => {
  const { b, tick } = bridge(["read"]);
  const read = () => b.handle(call("read", { path: "C:\\a" }));
  b.allow(["C:\\a"]);
  tick(59_000);
  assert.equal((await read()).error, undefined);
  tick(2_000);
  assert.match((await read()).error, /not given/);
  b.allow(["C:\\a"]);
  assert.equal((await read()).error, undefined);
});

test("reads are limited in number at once and over time", async () => {
  let release;
  const gate = new Promise((r) => (release = r));
  const { b, tick } = bridge(["read"], {
    readText: () => gate.then(() => ({ text: "", truncated: false })),
  });
  const read = (id) => b.handle(call("read", { path: "C:\\a" }, id));
  b.allow(["C:\\a"]);
  const pending = [read(1), read(2)];
  assert.match((await read(3)).error, /Too many reads/);
  release();
  await Promise.all(pending);
  for (let i = 0; i < 18; i++) assert.equal((await read(10 + i)).error, undefined);
  assert.match((await read(99)).error, /Too many reads/);
  tick(11_000);
  assert.equal((await read(100)).error, undefined);
});

test("a page that floods the bridge is refused, then reported once", async () => {
  let reports = 0;
  const { b, tick } = bridge(["notify"], { abuse: () => reports++ });
  let refused = 0;
  for (let i = 0; i < 600; i++) {
    const r = await b.handle(i % 2 ? call("nope", {}, i) : "junk");
    if (r?.error?.startsWith("Too many requests")) refused++;
  }
  assert.ok(refused > 0 && reports === 1, `${refused} refused, ${reports} reports`);
  tick(2000);
  const next = await b.handle(call("nope", {}));
  assert.match(next.error, /Unknown method/, "a new second starts afresh");
});

test("the example plugin's manifest is valid and does what its page claims", () => {
  const dir = new URL("../../examples/plugins/text-tools/", import.meta.url);
  const r = parseManifest("text-tools", readFileSync(new URL("plugin.json", dir), "utf8"));
  assert.ok(r.ok, r.error);
  assert.deepEqual(r.manifest.permissions, ["selection", "read", "notify"]);
  assert.equal(r.manifest.actions[0].id, "count");
  assert.equal(r.manifest.previews[0].id, "csv");
  // The page answers the events and methods the manifest and the API define.
  const page = readFileSync(new URL(r.manifest.entry, dir), "utf8");
  assert.match(page, /m\.action === "count"/);
  assert.match(page, /m\.preview === "csv"/);
  assert.match(page, /event: "ready"/);
});

test("the IPC probe plugin is a valid preview that asks for nothing", () => {
  const dir = new URL("../../examples/plugins/ipc-probe/", import.meta.url);
  const r = parseManifest("ipc-probe", readFileSync(new URL("plugin.json", dir), "utf8"));
  assert.ok(r.ok, r.error);
  assert.deepEqual(r.manifest.permissions, []);
  assert.deepEqual(r.manifest.previews[0].extensions, ["probe"]);
  const html = readFileSync(new URL("index.html", dir), "utf8");
  for (const hint of ["dns-prefetch", "preconnect", "prefetch", "preload"]) {
    assert.ok(html.includes(hint), `ipc-probe tests ${hint}`);
  }
});

test("a page is given as a document with our base and policy ahead of its own markup", () => {
  const origin = "http://plugin.localhost";
  const html = "<!doctype html><html><head><title>x</title></head><body>hi</body></html>";
  const doc = pageDoc(html, `${origin}/demo/sub/`, origin);
  assert.ok(
    doc.startsWith('<!doctype html><html><head><base href="http://plugin.localhost/demo/sub/">'),
  );
  assert.ok(doc.indexOf("<base") < doc.indexOf("Content-Security-Policy"));
  assert.ok(doc.indexOf("Content-Security-Policy") < doc.indexOf("x-dns-prefetch-control"));
  assert.ok(doc.indexOf("x-dns-prefetch-control") < doc.indexOf(html));
  assert.ok(doc.endsWith(html));
  // A quote in the address can't close the attribute.
  const hostile = pageDoc("", 'http://x/"><script>1</script>', origin);
  assert.equal(hostile.split("<script>").length - 1, 1, "only our own script");
  assert.ok(doc.indexOf("<script>") < doc.indexOf(html), "hardening runs first");
  const csp = pageCsp(origin);
  for (const part of [
    "default-src 'none'",
    "connect-src 'none'",
    "frame-src 'none'",
    "base-uri 'none'",
    "form-action 'none'",
    `script-src ${origin} 'unsafe-inline'`,
    `img-src ${origin} data:`,
  ]) {
    assert.ok(csp.includes(part), part);
  }
  assert.ok(!csp.includes("*"));
});

test("the app page never lets a frame go to a plugin address, and frames are not links", () => {
  // A page at plugin.localhost counts as Folio's own to Tauri and could run its commands, so the
  // plugin frame must be a document (srcdoc) and the app page must refuse a frame going there.
  const app = readFileSync(new URL("../../src/app.html", import.meta.url), "utf8");
  const policy = app.match(/http-equiv="Content-Security-Policy"\s+content="([^"]*)"/)?.[1];
  assert.equal(policy, "frame-src about:");
  const frame = readFileSync(
    new URL("../../src/lib/components/PluginFrame.svelte", import.meta.url),
    "utf8",
  );
  assert.match(frame, /srcdoc=\{doc\}/);
  assert.ok(!/<iframe[^>]*\ssrc=/.test(frame), "an iframe with a src link");
});

test("the frame pins the plugin to what was approved before it loads anything", () => {
  const frame = readFileSync(
    new URL("../../src/lib/components/PluginFrame.svelte", import.meta.url),
    "utf8",
  );
  const pin = frame.indexOf("pluginsPin(plugin.id, plugin.digest)");
  const load = frame.indexOf("fetch(url");
  assert.ok(pin > 0 && load > pin, "pinned first, then fetched");
});

test("every plugin shipped with the app is valid, answers its own events and asks for little", () => {
  const root = new URL("../../src-tauri/resources/plugins/", import.meta.url);
  const ids = readdirSync(root, { withFileTypes: true })
    .filter((d) => d.isDirectory())
    .map((d) => d.name);
  assert.ok(ids.includes("text-viewer"));
  for (const id of ids) {
    const dir = new URL(`${id}/`, root);
    const r = parseManifest(id, readFileSync(new URL("plugin.json", dir), "utf8"));
    assert.ok(r.ok, `${id}: ${r.error}`);
    // Nothing built in may change anything or run on a click it wasn't given.
    assert.deepEqual(
      r.manifest.permissions.filter((p) => p !== "read" && p !== "selection" && p !== "notify"),
      [],
      id,
    );
    const page = readFileSync(new URL(r.manifest.entry, dir), "utf8");
    assert.match(page, /event: "ready"/, id);
    for (const p of r.manifest.previews) {
      assert.ok(page.includes(`m.preview === "${p.id}"`), `${id} answers preview ${p.id}`);
    }
    // The same for every script beside the page.
    for (const f of readdirSync(dir).filter((n) => n.endsWith(".js"))) {
      const js = readFileSync(new URL(f, dir), "utf8");
      assert.ok(
        !/\.innerHTML\s*=|\.outerHTML\s*=|insertAdjacentHTML|document\.write|\beval\(|new Function\(/.test(
          js,
        ),
        `${id}/${f} builds markup or runs text`,
      );
    }
    // File contents are shown as text, never as markup.
    assert.ok(
      !/\.innerHTML\s*=|insertAdjacentHTML|document\.write/.test(page),
      `${id} uses markup`,
    );
    assert.ok(!/https?:\/\//.test(page), `${id} names an address`);
  }
});

test("readRange needs read, a handed file, sane numbers, and is capped", async () => {
  const none = bridge([]);
  none.b.allow(["C:\\a"]);
  assert.match(
    (await none.b.handle(call("readRange", { path: "C:\\a", offset: 0, length: 10 }))).error,
    /not given/,
  );
  const { b, ranges } = bridge(["read"]);
  const range = (params) => b.handle(call("readRange", params));
  assert.match((await range({ path: "C:\\a", offset: 0, length: 10 })).error, /not given/);
  b.allow(["C:\\a"]);
  const ok = await range({ path: "C:\\a", offset: 40, length: 10 });
  assert.deepEqual(ok.result, { text: "piece", start: 40, end: 45, size: 100 });
  for (const bad of [
    { offset: -1, length: 10 },
    { offset: 1.5, length: 10 },
    { offset: "0", length: 10 },
    { offset: 0, length: 0 },
    { offset: 0, length: -5 },
    { offset: 0 },
    { offset: Number.MAX_VALUE, length: 10 },
  ]) {
    assert.match(
      (await range({ path: "C:\\a", ...bad })).error,
      /whole number/,
      JSON.stringify(bad),
    );
  }
  assert.match((await range({ path: "C:\\other", offset: 0, length: 10 })).error, /not given/);
  // However much is asked for, the host is asked for no more than the cap.
  await range({ path: "C:\\a", offset: 0, length: 2 ** 40 });
  assert.deepEqual(ranges.at(-1), ["C:\\a", 0, 4 * 1024 * 1024]);
});

test("a preview's files stay readable while it is kept alive, and not otherwise", async () => {
  const { b, tick } = bridge(["read"]);
  const read = () => b.handle(call("readRange", { path: "C:\\a", offset: 0, length: 10 }));
  b.allow(["C:\\a"]);
  for (let i = 0; i < 5; i++) {
    tick(30_000);
    b.keepAlive(["C:\\a"]);
    assert.equal((await read()).error, undefined, `after ${(i + 1) * 30} s`);
  }
  // Other files are not touched by it, and without it the minute runs out.
  b.allow(["C:\\b"]);
  tick(30_000);
  b.keepAlive(["C:\\a"]);
  tick(45_000);
  assert.equal((await read()).error, undefined);
  tick(61_000);
  assert.match((await read()).error, /not given/);
});

test("readBytes needs read, a handed file, sane numbers, is capped lower than text, and shares the limits", async () => {
  const none = bridge([]);
  none.b.allow(["C:\\a"]);
  assert.match(
    (await none.b.handle(call("readBytes", { path: "C:\\a", offset: 0, length: 10 }))).error,
    /not given/,
  );
  const { b, byteReads } = bridge(["read"]);
  const bytes = (params) => b.handle(call("readBytes", params));
  assert.match((await bytes({ path: "C:\\a", offset: 0, length: 10 })).error, /not given/);
  b.allow(["C:\\a"]);
  const ok = await bytes({ path: "C:\\a", offset: 40, length: 3 });
  assert.deepEqual(ok.result.data, new Uint8Array([1, 2, 3]));
  assert.deepEqual([ok.result.start, ok.result.end, ok.result.size], [40, 43, 100]);
  for (const bad of [
    { offset: -1, length: 4 },
    { offset: 0.5, length: 4 },
    { offset: 0, length: 0 },
    { offset: "0", length: 4 },
    { offset: 0 },
  ]) {
    assert.match(
      (await bytes({ path: "C:\\a", ...bad })).error,
      /whole number/,
      JSON.stringify(bad),
    );
  }
  assert.match((await bytes({ path: "C:\\other", offset: 0, length: 4 })).error, /not given/);
  // However much is asked for, the host is asked for no more than a megabyte.
  await bytes({ path: "C:\\a", offset: 0, length: 2 ** 40 });
  assert.deepEqual(byteReads.at(-1), ["C:\\a", 0, 1024 * 1024]);
  // It counts against the same limit as the other reads.
  const lim = bridge(["read"]);
  lim.b.allow(["C:\\a"]);
  for (let i = 0; i < 20; i++) {
    assert.equal(
      (
        await lim.b.handle(
          call(i % 2 ? "readBytes" : "readRange", { path: "C:\\a", offset: 0, length: 4 }, i + 1),
        )
      ).error,
      undefined,
    );
  }
  assert.match(
    (await lim.b.handle(call("readBytes", { path: "C:\\a", offset: 0, length: 4 }, 99))).error,
    /Too many reads/,
  );
});

test("readImage needs read, an allowed file, a safe relative raster path, and shares read limits", async () => {
  const none = bridge([]);
  none.b.allow(["C:\\docs\\readme.md"]);
  assert.match(
    (await none.b.handle(call("readImage", { path: "C:\\docs\\readme.md", relative: "a.png" })))
      .error,
    /not given/,
  );

  const { b, imageReads } = bridge(["read"]);
  const img = (params) => b.handle(call("readImage", params));
  assert.match((await img({ path: "C:\\docs\\readme.md", relative: "a.png" })).error, /not given/);

  b.allow(["C:\\docs\\readme.md"]);
  const ok = await img({ path: "C:\\docs\\readme.md", relative: "img/diagram.png" });
  assert.equal(ok.error, undefined);
  assert.equal(ok.result.mime, "image/png");
  assert.deepEqual(imageReads, [["C:\\docs\\readme.md", "img/diagram.png"]]);

  for (const bad of [
    "../secret.png",
    "..\\secret.png",
    "img/../../secret.png",
    "/abs.png",
    "\\abs.png",
    "C:\\abs.png",
    "https://example.com/a.png",
    "notes.txt",
    "vector.svg",
    "",
  ]) {
    assert.match(
      (await img({ path: "C:\\docs\\readme.md", relative: bad })).error,
      /inside the file's folder/,
      bad,
    );
  }
});
