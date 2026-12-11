/** What "Copy path", "Copy name" and "Copy parent path" put on the clipboard. */

export type CopyKind = "path" | "name" | "parent";

/** `path` as this system writes it. Windows takes `/`, but its own tools show and expect `\`. */
const native = (path: string, windows: boolean) => (windows ? path.replaceAll("/", "\\") : path);

/** Where the last name starts. Elsewhere than on Windows, `\` is an ordinary letter of a name. */
const cut = (path: string, windows: boolean) => path.lastIndexOf(windows ? "\\" : "/");

function nameOf(path: string, windows: boolean): string {
  return path.slice(cut(path, windows) + 1);
}

/** The folder holding `path`. A drive or `/` keeps its separator; a network share keeps `\\`. */
function parentFolder(path: string, windows: boolean): string {
  const head = path.slice(0, cut(path, windows));
  if (!windows) return head || "/";
  return /^[a-z]:$/i.test(head) ? `${head}\\` : head;
}

/** The text for these items, one line each. A parent shared by several items is written once. */
export function clipboardText(paths: string[], kind: CopyKind, windows: boolean): string {
  const lines = paths.map((p) => {
    const path = native(p, windows);
    if (kind === "name") return nameOf(path, windows);
    return kind === "parent" ? parentFolder(path, windows) : path;
  });
  return (kind === "parent" ? [...new Set(lines)] : lines).join("\n");
}

/** What the toast says once `text` is on the clipboard. */
export function copiedMessage(text: string, kind: CopyKind): string {
  const count = text.split("\n").length;
  const what = { path: "path", name: "name", parent: "parent path" }[kind];
  return count === 1 ? `Copied ${what}` : `Copied ${count} ${what}s`;
}
