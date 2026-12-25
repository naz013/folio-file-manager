import type { Entry } from "$lib/api/fs";

export type SortKey = "name" | "modified" | "size" | "kind";
export interface SortState {
  key: SortKey;
  desc: boolean;
}

export const DEFAULT_SORT: SortState = { key: "name", desc: false };

/** Turns a sort state into the short string saved with a tab (e.g. "modified:desc"), or "" for the default. */
export function formatSort(sort: SortState): string {
  if (sort.key === DEFAULT_SORT.key && sort.desc === DEFAULT_SORT.desc) return "";
  return `${sort.key}:${sort.desc ? "desc" : "asc"}`;
}

/** Reads a saved sort string back into a SortState; anything missing or unknown falls back to the default. */
export function parseSort(value: string | undefined): SortState {
  if (!value) return { ...DEFAULT_SORT };
  const [key, dir] = value.split(":");
  if (key !== "name" && key !== "modified" && key !== "size" && key !== "kind")
    return { ...DEFAULT_SORT };
  if (dir !== "asc" && dir !== "desc") return { ...DEFAULT_SORT };
  return { key, desc: dir === "desc" };
}

export const SORT_HEADERS: [SortKey, string][] = [
  ["name", "Name"],
  ["kind", "Kind"],
  ["modified", "Date modified"],
  ["size", "Size"],
];

/** Lower-cased extension of a filename (without the dot), aligned with `entryKindLabel`. */
function extensionOf(name: string): string {
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  const ext = name.slice(dot + 1);
  return ext.length <= 10 ? ext.toLowerCase() : "";
}

/** How a folder is named in the size cache: lower case, one kind of slash, none at the end. */
export const sizeKey = (path: string) =>
  path.toLowerCase().replace(/\//g, "\\").replace(/\\+$/, "");

const collator = new Intl.Collator(undefined, { sensitivity: "accent" });

/**
 * `entries` in the order the list shows them. Folders stay in front, as in the file listing.
 * Folders have no size of their own, so by size they go by the scan cache; one that hasn't
 * been scanned counts as smaller than any other. `listed` is true for a folder listing, which
 * comes in name order already; search results come in the order they were found.
 */
export function sortEntries(
  entries: Entry[],
  { key, desc }: SortState,
  folderSize: (path: string) => number | undefined,
  listed = true,
): Entry[] {
  if (key === "name" && !listed) {
    const sign = desc ? -1 : 1;
    return [...entries].sort(
      (a, b) =>
        (a.isDir === b.isDir ? 0 : a.isDir ? -1 : 1) || sign * collator.compare(a.name, b.name),
    );
  }
  // Name order, ascending, is how the folder is listed already; descending is its reverse.
  if (key === "name") {
    const folders = entries.filter((e) => e.isDir);
    const files = entries.filter((e) => !e.isDir);
    return desc ? [...folders.reverse(), ...files.reverse()] : entries;
  }
  const value = (e: Entry): number | string => {
    if (key === "modified") return e.modified ?? 0;
    if (key === "kind") return e.isDir ? "" : extensionOf(e.name);
    return e.isDir ? (folderSize(e.path) ?? -1) : e.size;
  };
  const sign = desc ? -1 : 1;
  return entries
    .map((e) => ({ e, v: value(e) }))
    .sort((a, b) => {
      if (a.e.isDir !== b.e.isDir) return a.e.isDir ? -1 : 1;
      const order = a.v < b.v ? -1 : a.v > b.v ? 1 : 0;
      // Normal listings already arrive sorted by name, and Array.prototype.sort is stable,
      // so ties preserve name order without O(N log N) ICU collator calls on low-cardinality keys.
      if (order !== 0) return order * sign;
      return listed ? 0 : collator.compare(a.e.name, b.e.name);
    })
    .map(({ e }) => e);
}
