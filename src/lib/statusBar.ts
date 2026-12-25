/** Pure helpers for the status bar (selection file bytes and current drive lookup). */

export interface SizedEntry {
  path: string;
  isDir: boolean;
  size: number;
}

export interface DriveLike {
  path: string;
  free: number;
  total: number;
}

/** Lazy path → entry index per visible array, GC'd automatically when `entries` is replaced. */
const entryIndex = new WeakMap<readonly SizedEntry[], Map<string, SizedEntry>>();

function indexOf(entries: readonly SizedEntry[]): Map<string, SizedEntry> {
  let map = entryIndex.get(entries);
  if (!map) {
    map = new Map();
    for (const e of entries) map.set(e.path, e);
    entryIndex.set(entries, map);
  }
  return map;
}

/**
 * Counts selected non-directory files and sums their byte sizes in O(1) for single-cursor
 * selections and O(|selection|) for multi-selections (avoiding O(|entries|) scans on 50k folders).
 */
export function selectionFileBytes(
  entries: readonly SizedEntry[],
  selection: ReadonlySet<string>,
  cursorIndex = -1,
): { files: number; bytes: number } {
  if (selection.size === 0) return { files: 0, bytes: 0 };
  if (selection.size === 1 && cursorIndex >= 0 && cursorIndex < entries.length) {
    const at = entries[cursorIndex];
    if (selection.has(at.path)) {
      return at.isDir ? { files: 0, bytes: 0 } : { files: 1, bytes: at.size };
    }
  }
  const byPath = indexOf(entries);
  let files = 0;
  let bytes = 0;
  for (const p of selection) {
    const e = byPath.get(p);
    if (e && !e.isDir) {
      files++;
      bytes += e.size;
    }
  }
  return { files, bytes };
}

/** Normalises a path for prefix comparison against drive mount points. */
function normPrefix(p: string, windows: boolean): string {
  const s = windows ? p.replaceAll("/", "\\").toLowerCase() : p;
  return s.endsWith("\\") || s.endsWith("/") ? s : s + (windows ? "\\" : "/");
}

/**
 * Finds the drive containing `folder` by longest mount-point prefix.
 * Returns null if `folder` is empty or matches no drive.
 */
export function driveForPath<D extends DriveLike>(folder: string, drives: readonly D[]): D | null {
  if (!folder || drives.length === 0) return null;
  const windows = folder.includes("\\") || /^[a-z]:/i.test(folder);
  const target = normPrefix(folder, windows);
  let best: D | null = null;
  let bestLen = -1;
  for (const d of drives) {
    const root = normPrefix(d.path, windows);
    if (target.startsWith(root) && root.length > bestLen) {
      best = d;
      bestLen = root.length;
    }
  }
  return best;
}
