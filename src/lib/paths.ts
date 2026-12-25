/** Pure path helpers shared by the UI and Node unit tests (no Tauri runtime imports). */

export function separatorOf(path: string): string {
  return path.includes("\\") ? "\\" : "/";
}

export function joinPath(base: string, name: string): string {
  const sep = separatorOf(base);
  return base.endsWith(sep) ? base + name : base + sep + name;
}

export function parentOf(path: string): string | null {
  const segs = pathSegments(path);
  return segs.length > 1 ? segs[segs.length - 2].path : null;
}

export function pathSegments(path: string): { name: string; path: string }[] {
  const sep = separatorOf(path);
  // Verbatim UNC (`\\?\UNC\server\share\...`) or standard UNC (`\\server\share\...`).
  const verbatimUnc = /^\\\\\?\\UNC\\/i.test(path);
  const verbatim = !verbatimUnc && path.startsWith("\\\\?\\");
  const unc = !verbatimUnc && !verbatim && path.startsWith("\\\\");
  if (verbatimUnc || unc) {
    const prefix = verbatimUnc ? path.slice(0, 8) : "\\\\";
    const parts = path.slice(prefix.length).split("\\").filter(Boolean);
    if (parts.length < 2) {
      return parts.length ? [{ name: prefix + parts[0], path: prefix + parts[0] }] : [];
    }
    const root = `${prefix}${parts[0]}\\${parts[1]}`;
    const rest = parts.slice(2);
    return [
      { name: `\\\\${parts[0]}\\${parts[1]}`, path: root },
      ...rest.map((name, i) => ({
        name,
        path: `${root}\\${rest.slice(0, i + 1).join("\\")}`,
      })),
    ];
  }
  const body = verbatim ? path.slice(4) : path;
  const parts = body.split(sep).filter(Boolean);
  const absolute = !verbatim && path.startsWith("/");
  return parts.map((name, i) => {
    let p = parts.slice(0, i + 1).join(sep);
    if (absolute) p = "/" + p;
    else if (verbatim) p = "\\\\?\\" + p + (i === 0 ? sep : "");
    else if (i === 0) p += sep; // "C:" -> "C:\"
    return { name, path: p };
  });
}
