"use strict";
// A small, linear-time syntax tokenizer for fenced code blocks in the Markdown viewer.
// Returns [{ t, v }] where `t` is "" | "kw" | "str" | "num" | "cm" | "type", and concatenating
// every `v` always reproduces the original text. The page draws tokens with textContent only.
(function (root) {
  const MAX_LEN = 65536;

  const JS_KW = new Set([
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "of",
    "private",
    "protected",
    "public",
    "readonly",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "type",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "with",
    "yield",
  ]);
  const RUST_KW = new Set([
    "as",
    "async",
    "await",
    "break",
    "const",
    "continue",
    "crate",
    "dyn",
    "else",
    "enum",
    "extern",
    "false",
    "fn",
    "for",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "pub",
    "ref",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "trait",
    "true",
    "type",
    "unsafe",
    "use",
    "where",
    "while",
  ]);
  const PY_KW = new Set([
    "and",
    "as",
    "assert",
    "async",
    "await",
    "break",
    "class",
    "continue",
    "def",
    "del",
    "elif",
    "else",
    "except",
    "False",
    "finally",
    "for",
    "from",
    "global",
    "if",
    "import",
    "in",
    "is",
    "lambda",
    "None",
    "nonlocal",
    "not",
    "or",
    "pass",
    "raise",
    "return",
    "True",
    "try",
    "while",
    "with",
    "yield",
  ]);
  const SH_KW = new Set([
    "case",
    "do",
    "done",
    "elif",
    "else",
    "esac",
    "export",
    "fi",
    "for",
    "function",
    "if",
    "in",
    "local",
    "return",
    "then",
    "until",
    "while",
    "param",
    "foreach",
    "switch",
    "try",
    "catch",
    "finally",
    "throw",
    "true",
    "false",
  ]);
  const C_KW = new Set([
    "auto",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "defer",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "false",
    "final",
    "float",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "inline",
    "int",
    "interface",
    "long",
    "map",
    "namespace",
    "new",
    "nil",
    "null",
    "override",
    "package",
    "private",
    "protected",
    "public",
    "range",
    "return",
    "select",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "template",
    "this",
    "throw",
    "true",
    "try",
    "type",
    "typedef",
    "typename",
    "union",
    "unsigned",
    "using",
    "var",
    "virtual",
    "void",
    "volatile",
    "while",
  ]);
  const SQL_KW = new Set([
    "add",
    "all",
    "alter",
    "and",
    "as",
    "asc",
    "between",
    "by",
    "case",
    "create",
    "delete",
    "desc",
    "distinct",
    "drop",
    "else",
    "end",
    "exists",
    "false",
    "from",
    "group",
    "having",
    "in",
    "index",
    "inner",
    "insert",
    "into",
    "is",
    "join",
    "left",
    "like",
    "limit",
    "not",
    "null",
    "offset",
    "on",
    "or",
    "order",
    "outer",
    "primary",
    "right",
    "select",
    "set",
    "table",
    "then",
    "true",
    "union",
    "unique",
    "update",
    "values",
    "view",
    "when",
    "where",
  ]);

  const SPEC = {
    js: { kw: JS_KW, line: "//", block: ["/*", "*/"], quotes: `"'` + "`" },
    rust: { kw: RUST_KW, line: "//", block: ["/*", "*/"], quotes: '"' },
    py: { kw: PY_KW, line: "#", block: null, quotes: `"'` },
    sh: { kw: SH_KW, line: "#", block: null, quotes: `"'` },
    c: { kw: C_KW, line: "//", block: ["/*", "*/"], quotes: `"'` },
    sql: { kw: SQL_KW, line: "--", block: ["/*", "*/"], quotes: `"'`, ci: true },
    json: { kind: "json" },
    xml: { kind: "xml" },
    css: { kind: "css" },
    yaml: { kind: "yaml" },
  };

  const ALIAS = {
    js: "js",
    javascript: "js",
    jsx: "js",
    mjs: "js",
    cjs: "js",
    ts: "js",
    typescript: "js",
    tsx: "js",
    rs: "rust",
    rust: "rust",
    py: "py",
    python: "py",
    sh: "sh",
    bash: "sh",
    zsh: "sh",
    shell: "sh",
    ps1: "sh",
    powershell: "sh",
    c: "c",
    h: "c",
    cpp: "c",
    "c++": "c",
    cc: "c",
    hpp: "c",
    cs: "c",
    csharp: "c",
    java: "c",
    go: "c",
    sql: "sql",
    json: "json",
    jsonc: "json",
    html: "xml",
    xml: "xml",
    svg: "xml",
    svelte: "xml",
    css: "css",
    scss: "css",
    yaml: "yaml",
    yml: "yaml",
    toml: "yaml",
    "front matter": "yaml",
  };

  function emit(out, t, v) {
    if (!v) return;
    const prev = out[out.length - 1];
    if (prev && prev.t === t) prev.v += v;
    else out.push({ t, v });
  }

  function scanString(s, i, q) {
    let j = i + 1;
    while (j < s.length) {
      if (s[j] === "\\" && j + 1 < s.length) j += 2;
      else if (s[j] === q) return j + 1;
      else if (s[j] === "\n" && q !== "`") return j;
      else j++;
    }
    return s.length;
  }

  function scanNumber(s, i) {
    let j = i;
    if (
      s[j] === "0" &&
      (s[j + 1] === "x" || s[j + 1] === "X" || s[j + 1] === "b" || s[j + 1] === "o")
    ) {
      j += 2;
      while (j < s.length && /[0-9a-fA-F_]/.test(s[j])) j++;
      return j;
    }
    while (j < s.length && /[0-9_]/.test(s[j])) j++;
    if (s[j] === "." && /[0-9]/.test(s[j + 1] || "")) {
      j++;
      while (j < s.length && /[0-9_]/.test(s[j])) j++;
    }
    if ((s[j] === "e" || s[j] === "E") && /[0-9+-]/.test(s[j + 1] || "")) {
      j++;
      if (s[j] === "+" || s[j] === "-") j++;
      while (j < s.length && /[0-9_]/.test(s[j])) j++;
    }
    return j;
  }

  function tokenizeCode(s, spec) {
    const out = [];
    let i = 0;
    while (i < s.length) {
      const c = s[i];
      if (spec.line && s.startsWith(spec.line, i)) {
        const nl = s.indexOf("\n", i);
        const end = nl === -1 ? s.length : nl;
        emit(out, "cm", s.slice(i, end));
        i = end;
        continue;
      }
      if (spec.block && s.startsWith(spec.block[0], i)) {
        const close = s.indexOf(spec.block[1], i + spec.block[0].length);
        const end = close === -1 ? s.length : close + spec.block[1].length;
        emit(out, "cm", s.slice(i, end));
        i = end;
        continue;
      }
      if (spec.quotes && spec.quotes.includes(c)) {
        const end = scanString(s, i, c);
        emit(out, "str", s.slice(i, end));
        i = end;
        continue;
      }
      if (/[0-9]/.test(c) && !/[A-Za-z0-9_$]/.test(s[i - 1] || "")) {
        const end = scanNumber(s, i);
        emit(out, "num", s.slice(i, end));
        i = end;
        continue;
      }
      if (/[A-Za-z_$]/.test(c)) {
        let j = i + 1;
        while (j < s.length && /[A-Za-z0-9_$]/.test(s[j])) j++;
        const word = s.slice(i, j);
        const key = spec.ci ? word.toLowerCase() : word;
        if (spec.kw.has(key)) emit(out, "kw", word);
        else if (/^[A-Z][A-Za-z0-9_]*$/.test(word) && word.length > 1) emit(out, "type", word);
        else emit(out, "", word);
        i = j;
        continue;
      }
      emit(out, "", c);
      i++;
    }
    return out;
  }

  function tokenizeJson(s) {
    const out = [];
    let i = 0;
    while (i < s.length) {
      const c = s[i];
      if (c === "/" && s[i + 1] === "/") {
        const nl = s.indexOf("\n", i);
        const end = nl === -1 ? s.length : nl;
        emit(out, "cm", s.slice(i, end));
        i = end;
        continue;
      }
      if (c === '"') {
        const end = scanString(s, i, '"');
        let k = end;
        while (k < s.length && (s[k] === " " || s[k] === "\t")) k++;
        emit(out, s[k] === ":" ? "type" : "str", s.slice(i, end));
        i = end;
        continue;
      }
      if ((c === "-" && /[0-9]/.test(s[i + 1] || "")) || /[0-9]/.test(c)) {
        const start = i;
        if (c === "-") i++;
        const end = scanNumber(s, i);
        emit(out, "num", s.slice(start, end));
        i = end;
        continue;
      }
      if (/[a-z]/.test(c)) {
        let j = i + 1;
        while (j < s.length && /[a-z]/.test(s[j])) j++;
        const word = s.slice(i, j);
        emit(out, word === "true" || word === "false" || word === "null" ? "kw" : "", word);
        i = j;
        continue;
      }
      emit(out, "", c);
      i++;
    }
    return out;
  }

  function tokenizeXml(s) {
    const out = [];
    let i = 0;
    while (i < s.length) {
      if (s.startsWith("<!--", i)) {
        const close = s.indexOf("-->", i + 4);
        const end = close === -1 ? s.length : close + 3;
        emit(out, "cm", s.slice(i, end));
        i = end;
        continue;
      }
      if (s[i] === "<" && /[A-Za-z/!?]/.test(s[i + 1] || "")) {
        emit(out, "", "<");
        i++;
        if (s[i] === "/" || s[i] === "!" || s[i] === "?") {
          emit(out, "", s[i]);
          i++;
        }
        let j = i;
        while (j < s.length && /[A-Za-z0-9:_-]/.test(s[j])) j++;
        if (j > i) {
          emit(out, "kw", s.slice(i, j));
          i = j;
        }
        while (i < s.length && s[i] !== ">") {
          if (s[i] === '"' || s[i] === "'") {
            const end = scanString(s, i, s[i]);
            emit(out, "str", s.slice(i, end));
            i = end;
          } else if (/[A-Za-z_:]/.test(s[i])) {
            let k = i + 1;
            while (k < s.length && /[A-Za-z0-9:_-]/.test(s[k])) k++;
            emit(out, "type", s.slice(i, k));
            i = k;
          } else {
            emit(out, "", s[i]);
            i++;
          }
        }
        if (i < s.length && s[i] === ">") {
          emit(out, "", ">");
          i++;
        }
        continue;
      }
      emit(out, "", s[i]);
      i++;
    }
    return out;
  }

  function tokenizeCss(s) {
    const out = [];
    let i = 0;
    while (i < s.length) {
      const c = s[i];
      if (c === "/" && s[i + 1] === "*") {
        const close = s.indexOf("*/", i + 2);
        const end = close === -1 ? s.length : close + 2;
        emit(out, "cm", s.slice(i, end));
        i = end;
        continue;
      }
      if (c === '"' || c === "'") {
        const end = scanString(s, i, c);
        emit(out, "str", s.slice(i, end));
        i = end;
        continue;
      }
      if (c === "@" && /[A-Za-z-]/.test(s[i + 1] || "")) {
        let j = i + 1;
        while (j < s.length && /[A-Za-z0-9-]/.test(s[j])) j++;
        emit(out, "kw", s.slice(i, j));
        i = j;
        continue;
      }
      if (c === "#" && /[0-9a-fA-F]{3,8}/.test(s.slice(i + 1, i + 9))) {
        let j = i + 1;
        while (j < s.length && /[0-9a-fA-F]/.test(s[j])) j++;
        emit(out, "num", s.slice(i, j));
        i = j;
        continue;
      }
      if (/[0-9]/.test(c) && !/[A-Za-z0-9_-]/.test(s[i - 1] || "")) {
        let end = scanNumber(s, i);
        while (end < s.length && /[a-zA-Z%]/.test(s[end])) end++;
        emit(out, "num", s.slice(i, end));
        i = end;
        continue;
      }
      if (/[A-Za-z_-]/.test(c)) {
        let j = i + 1;
        while (j < s.length && /[A-Za-z0-9_-]/.test(s[j])) j++;
        let k = j;
        while (k < s.length && (s[k] === " " || s[k] === "\t")) k++;
        emit(out, s[k] === ":" ? "type" : "", s.slice(i, j));
        i = j;
        continue;
      }
      emit(out, "", c);
      i++;
    }
    return out;
  }

  function tokenizeYaml(s) {
    const out = [];
    const lines = s.split("\n");
    for (let li = 0; li < lines.length; li++) {
      if (li > 0) emit(out, "", "\n");
      const line = lines[li];
      const cmOnly = /^(\s*)(#.*)$/.exec(line);
      if (cmOnly) {
        emit(out, "", cmOnly[1]);
        emit(out, "cm", cmOnly[2]);
        continue;
      }
      const sec = /^(\s*)(\[[^\]]+\])(\s*)$/.exec(line);
      if (sec) {
        emit(out, "", sec[1]);
        emit(out, "kw", sec[2]);
        emit(out, "", sec[3]);
        continue;
      }
      const kv = /^(\s*(?:-\s+)?)([A-Za-z0-9_.-]+)(\s*[:=]\s*)(.*)$/.exec(line);
      if (!kv) {
        emit(out, "", line);
        continue;
      }
      emit(out, "", kv[1]);
      emit(out, "type", kv[2]);
      emit(out, "", kv[3]);
      const rest = kv[4];
      if (!rest) continue;
      if (rest[0] === '"' || rest[0] === "'") {
        const end = scanString(rest, 0, rest[0]);
        emit(out, "str", rest.slice(0, end));
        emit(out, "", rest.slice(end));
      } else if (/^(?:true|false|null|~)$/i.test(rest.trim())) {
        emit(out, "kw", rest);
      } else if (/^-?[0-9]+(?:\.[0-9]+)?$/.test(rest.trim())) {
        emit(out, "num", rest);
      } else {
        const hash = rest.indexOf(" #");
        if (hash !== -1) {
          emit(out, "", rest.slice(0, hash));
          emit(out, "cm", rest.slice(hash));
        } else {
          emit(out, "", rest);
        }
      }
    }
    return out;
  }

  function tokenize(code, lang) {
    if (!code || !lang || code.length > MAX_LEN) return [{ t: "", v: code || "" }];
    const name = String(lang).trim().toLowerCase();
    if (!Object.hasOwn(ALIAS, name)) return [{ t: "", v: code }];
    const spec = SPEC[ALIAS[name]];
    if (spec.kind === "json") return tokenizeJson(code);
    if (spec.kind === "xml") return tokenizeXml(code);
    if (spec.kind === "css") return tokenizeCss(code);
    if (spec.kind === "yaml") return tokenizeYaml(code);
    return tokenizeCode(code, spec);
  }

  root.Highlight = { tokenize, languages: Object.keys(ALIAS) };
})(typeof globalThis !== "undefined" ? globalThis : window);
