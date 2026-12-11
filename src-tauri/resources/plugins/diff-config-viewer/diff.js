"use strict";
// What the viewer needs to know about a diff: the files and hunks of a unified diff, and the rows
// of its unified and side-by-side views. Nothing here touches the page, so it is tested on its own.
(function (root) {
  const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@(.*)$/;

  const clean = (p) => (p || "").replace(/\t.*$/, "").trim();
  const strip = (p) => {
    p = clean(p);
    if (p.startsWith('"') && p.endsWith('"')) p = p.slice(1, -1);
    return p === "/dev/null" ? p : p.replace(/^[ab]\//, "");
  };

  /**
   * Reads a unified diff (`git diff`, `diff -u`, `git format-patch`). Returns
   * `{ files, unified }`: `unified` is false when no hunk was found, so the text is not a diff the
   * viewer can colour. Each file has `name`, `status`, `add`, `del`, `meta` (header lines) and
   * `hunks`, each with `header` and `lines` of `{ t: "ctx"|"add"|"del"|"note", text, o, n }`.
   */
  function parse(text) {
    const src = text.split(/\r?\n/);
    if (src.length && src[src.length - 1] === "") src.pop();
    const files = [];
    let file = null;
    let hunk = null;
    let oldLeft = 0;
    let newLeft = 0;
    let o = 0;
    let n = 0;
    const start = (name) => {
      file = { name, status: "modified", add: 0, del: 0, meta: [], hunks: [], line: 0 };
      files.push(file);
      hunk = null;
      return file;
    };
    for (let i = 0; i < src.length; i++) {
      const s = src[i];
      if (hunk && (oldLeft > 0 || newLeft > 0)) {
        const c = s[0];
        if (c === "+" || c === "-" || c === " " || s === "" || c === "\\") {
          if (c === "\\") {
            hunk.lines.push({ t: "note", text: s, o: 0, n: 0 });
          } else if (c === "+") {
            hunk.lines.push({ t: "add", text: s.slice(1), o: 0, n: n++ });
            newLeft--;
            file.add++;
          } else if (c === "-") {
            hunk.lines.push({ t: "del", text: s.slice(1), o: o++, n: 0 });
            oldLeft--;
            file.del++;
          } else {
            hunk.lines.push({ t: "ctx", text: s.slice(1), o: o++, n: n++ });
            oldLeft--;
            newLeft--;
          }
          continue;
        }
        // A line that is none of these ends the hunk early (a cut-off patch).
        oldLeft = newLeft = 0;
      }
      if (hunk && s[0] === "\\") {
        hunk.lines.push({ t: "note", text: s, o: 0, n: 0 });
        continue;
      }
      let m;
      if (s.startsWith("diff --git ")) {
        const names = /^diff --git (?:"?a\/)?(.*?)"? (?:"?b\/)(.*?)"?$/.exec(s);
        start(names ? names[2] : s.slice(11)).line = i;
        file.git = true;
        file.meta.push(s);
      } else if (s.startsWith("--- ") && (src[i + 1] || "").startsWith("+++ ")) {
        const a = strip(s.slice(4));
        const b = strip(src[i + 1].slice(4));
        // `diff -u` has no `diff --git` line: its file starts here.
        if (file && file.git && !file.hdr && !file.hunks.length) {
          file.name = b === "/dev/null" ? a : b;
        } else start(b === "/dev/null" ? a : b).line = i;
        file.hdr = true;
        if (a === "/dev/null") file.status = "added";
        else if (b === "/dev/null") file.status = "deleted";
        file.meta.push(s, src[i + 1]);
        i++;
      } else if ((m = HUNK.exec(s))) {
        if (!file) start("(patch)").line = i;
        o = +m[1];
        n = +m[3];
        oldLeft = m[2] === undefined ? 1 : +m[2];
        newLeft = m[4] === undefined ? 1 : +m[4];
        hunk = { header: s, lines: [], i };
        file.hunks.push(hunk);
      } else if (file && !file.hunks.length) {
        if (/^rename to /.test(s)) {
          file.name = s.slice(10);
          file.status = "renamed";
        } else if (/^new file mode/.test(s)) file.status = "added";
        else if (/^deleted file mode/.test(s)) file.status = "deleted";
        else if (/^Binary files .* differ$|^GIT binary patch/.test(s)) file.status = "binary";
        file.meta.push(s);
      } else if (file && /^Binary files .* differ$/.test(s)) {
        file.status = "binary";
        file.meta.push(s);
      }
    }
    const diffs = files.filter((f) => f.hunks.length || f.status === "binary" || f.meta.length);
    return { files: diffs, unified: files.some((f) => f.hunks.length) };
  }

  /**
   * The rows of a view: `mode` is "unified" or "split". A row is `{ r: "file", fi }`,
   * `{ r: "meta", text }`, `{ r: "hunk", text }`, `{ r: "line", t, o, n, text }` (unified) or
   * `{ r: "pair", l, rt }` (split: each side a line or null). `starts[fi]` is the row of file `fi`.
   */
  function rows(parsed, mode) {
    const out = [];
    const starts = [];
    parsed.files.forEach((f, fi) => {
      starts.push(out.length);
      out.push({ r: "file", fi });
      for (const m of f.meta) out.push({ r: "meta", text: m });
      if (f.status === "binary" && !f.hunks.length) out.push({ r: "meta", text: "Binary file" });
      for (const h of f.hunks) {
        out.push({ r: "hunk", text: h.header });
        if (mode === "unified") {
          for (const l of h.lines) out.push({ r: "line", t: l.t, o: l.o, n: l.n, text: l.text });
          continue;
        }
        let dels = [];
        let adds = [];
        const flush = () => {
          const k = Math.max(dels.length, adds.length);
          for (let i = 0; i < k; i++)
            out.push({ r: "pair", l: dels[i] || null, rt: adds[i] || null });
          dels = [];
          adds = [];
        };
        for (const l of h.lines) {
          if (l.t === "del") dels.push(l);
          else if (l.t === "add") adds.push(l);
          else {
            flush();
            if (l.t === "note") out.push({ r: "meta", text: l.text });
            else out.push({ r: "pair", l, rt: l });
          }
        }
        flush();
      }
    });
    return { rows: out, starts };
  }

  const api = { parse, rows };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.Diff = api;
})(typeof self !== "undefined" ? self : this);
