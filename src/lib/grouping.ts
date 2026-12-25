/** Pure grouping and virtualized section-layout helpers for FileView (Grid & List). */

export type GroupBy = "none" | "kind" | "modified" | "size";

export const GROUP_OPTIONS: readonly [GroupBy, string][] = [
  ["none", "None"],
  ["kind", "Kind"],
  ["modified", "Date modified"],
  ["size", "Size"],
];

export interface GroupableEntry {
  name: string;
  isDir: boolean;
  size: number;
  modified: number | null;
}

const KIND_EXTS: readonly [string, readonly string[]][] = [
  [
    "Images",
    ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "ico", "avif", "heic", "tif", "tiff"],
  ],
  ["Video", ["mp4", "mkv", "mov", "avi", "webm", "m4v", "wmv"]],
  ["Audio", ["mp3", "wav", "flac", "ogg", "m4a", "aac", "opus"]],
  [
    "Documents",
    ["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rtf", "odt", "ods", "csv"],
  ],
  ["Archives", ["zip", "7z", "rar", "tar", "gz", "bz2", "xz", "iso"]],
  [
    "Code",
    [
      "rs",
      "ts",
      "tsx",
      "js",
      "jsx",
      "mjs",
      "cjs",
      "svelte",
      "html",
      "css",
      "json",
      "toml",
      "yaml",
      "yml",
      "py",
      "go",
      "c",
      "h",
      "cpp",
      "java",
      "sh",
      "ps1",
      "sql",
      "xml",
    ],
  ],
];

/** Single O(1) extension → kind map built once at module load. */
const EXT_TO_KIND = new Map<string, string>();
for (const [label, exts] of KIND_EXTS) {
  for (const ext of exts) EXT_TO_KIND.set(ext, label);
}

const KIND_ORDER = [
  "Folders",
  "Images",
  "Video",
  "Audio",
  "Documents",
  "Archives",
  "Code",
  "Other",
];
const DATE_ORDER = ["Today", "Yesterday", "This week", "This month", "Earlier this year", "Older"];
const SIZE_ORDER = [
  "Folders",
  "Huge (> 100 MB)",
  "Large (10–100 MB)",
  "Medium (1–10 MB)",
  "Small (< 1 MB)",
  "Empty (0 B)",
];

const MB = 1024 * 1024;
const DAY_MS = 86_400_000;

export interface DateCutoffs {
  today: number;
  yesterday: number;
  week: number;
  month: number;
  year: number;
}

/** Precomputes local calendar cutoffs once per grouping pass (avoids per-entry Date allocations). */
export function dateCutoffs(nowMs = Date.now()): DateCutoffs {
  const now = new Date(nowMs);
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  return {
    today,
    yesterday: today - DAY_MS,
    week: today - 7 * DAY_MS,
    month: new Date(now.getFullYear(), now.getMonth(), 1).getTime(),
    year: new Date(now.getFullYear(), 0, 1).getTime(),
  };
}

/** Returns the group label for `entry` under `by` using precomputed `cutoffs` when grouping by date. */
export function groupLabelFor(
  entry: GroupableEntry,
  by: Exclude<GroupBy, "none">,
  cutoffs?: DateCutoffs,
): string {
  if (by === "kind") {
    if (entry.isDir) return "Folders";
    const dot = entry.name.lastIndexOf(".");
    const ext = dot > 0 ? entry.name.slice(dot + 1).toLowerCase() : "";
    return EXT_TO_KIND.get(ext) ?? "Other";
  }
  if (by === "size") {
    if (entry.isDir) return "Folders";
    if (entry.size === 0) return "Empty (0 B)";
    if (entry.size >= 100 * MB) return "Huge (> 100 MB)";
    if (entry.size >= 10 * MB) return "Large (10–100 MB)";
    if (entry.size >= MB) return "Medium (1–10 MB)";
    return "Small (< 1 MB)";
  }
  if (entry.modified === null) return "Older";
  const c = cutoffs ?? dateCutoffs();
  if (entry.modified >= c.today) return "Today";
  if (entry.modified >= c.yesterday) return "Yesterday";
  if (entry.modified >= c.week) return "This week";
  if (entry.modified >= c.month) return "This month";
  if (entry.modified >= c.year) return "Earlier this year";
  return "Older";
}

export const GROUP_HEADER_H = 30;
export const GROUP_GAP_Y = 8;

export interface GroupBucket {
  label: string;
  /** Indices into `entries` belonging to this section (in their existing sort order). */
  indices: number[];
}

export interface GroupPartition {
  buckets: GroupBucket[];
  /** Section index (0..buckets.length-1) for each entry index. */
  sectionOf: Uint8Array;
  /** Offset within its section for each entry index. */
  offsetInSection: Uint32Array;
}

export interface GroupSection extends GroupBucket {
  collapsed: boolean;
  headerY: number;
  itemsY: number;
  height: number;
}

export interface GroupLayout {
  sections: GroupSection[];
  totalHeight: number;
  partition: GroupPartition;
}

/**
 * Reorders `entries` so items are contiguous in visual group order while preserving
 * the existing sort order inside each group (used so Shift+Click and arrow keys follow visual order).
 */
export function orderEntriesByGroup<T extends GroupableEntry>(
  entries: readonly T[],
  by: GroupBy,
  nowMs = Date.now(),
): T[] {
  if (by === "none") return entries as T[];
  const cutoffs = by === "modified" ? dateCutoffs(nowMs) : undefined;
  const buckets = new Map<string, T[]>();
  for (const e of entries) {
    const label = groupLabelFor(e, by, cutoffs);
    let list = buckets.get(label);
    if (!list) {
      list = [];
      buckets.set(label, list);
    }
    list.push(e);
  }
  const order = by === "kind" ? KIND_ORDER : by === "modified" ? DATE_ORDER : SIZE_ORDER;
  const out: T[] = [];
  for (const label of order) {
    const list = buckets.get(label);
    if (list) {
      for (const item of list) out.push(item);
    }
  }
  return out;
}

/**
 * Stage 1 (O(N), runs only when `entries` or `by` changes): partitions `entries` into ordered
 * buckets and records per-index section/offset lookup tables.
 */
export function partitionGroups(
  entries: readonly GroupableEntry[],
  by: Exclude<GroupBy, "none">,
  nowMs = Date.now(),
): GroupPartition {
  const cutoffs = by === "modified" ? dateCutoffs(nowMs) : undefined;
  const map = new Map<string, number[]>();
  for (let i = 0; i < entries.length; i++) {
    const label = groupLabelFor(entries[i], by, cutoffs);
    let list = map.get(label);
    if (!list) {
      list = [];
      map.set(label, list);
    }
    list.push(i);
  }
  const order = by === "kind" ? KIND_ORDER : by === "modified" ? DATE_ORDER : SIZE_ORDER;
  const buckets: GroupBucket[] = [];
  const sectionOf = new Uint8Array(entries.length);
  const offsetInSection = new Uint32Array(entries.length);
  for (const label of order) {
    const indices = map.get(label);
    if (!indices || indices.length === 0) continue;
    const secIdx = buckets.length;
    for (let k = 0; k < indices.length; k++) {
      sectionOf[indices[k]] = secIdx;
      offsetInSection[indices[k]] = k;
    }
    buckets.push({ label, indices });
  }
  return { buckets, sectionOf, offsetInSection };
}

/**
 * Stage 2 (O(<= 8), safe on every zoom/resize/collapse frame): computes vertical positions
 * from an existing `GroupPartition`.
 */
export function layoutGroups(
  partition: GroupPartition,
  collapsed: ReadonlySet<string>,
  cols: number,
  rowH: number,
  padY: number,
): GroupLayout {
  const safeCols = Math.max(1, cols);
  const sections: GroupSection[] = [];
  let y = padY;
  for (const b of partition.buckets) {
    const isCollapsed = collapsed.has(b.label);
    const headerY = y;
    const itemsY = headerY + GROUP_HEADER_H;
    const rows = isCollapsed ? 0 : Math.ceil(b.indices.length / safeCols);
    const height = GROUP_HEADER_H + rows * rowH + GROUP_GAP_Y;
    sections.push({
      label: b.label,
      indices: b.indices,
      collapsed: isCollapsed,
      headerY,
      itemsY,
      height,
    });
    y += height;
  }
  return { sections, totalHeight: y + padY, partition };
}

/** Computes the Y coordinate of `entryIndex` in O(1) without allocating a per-item array. */
export function groupItemTop(
  layout: GroupLayout,
  entryIndex: number,
  cols: number,
  rowH: number,
): number {
  const sec = layout.sections[layout.partition.sectionOf[entryIndex]];
  if (!sec || sec.collapsed) return sec?.headerY ?? 0;
  const safeCols = Math.max(1, cols);
  return sec.itemsY + Math.floor(layout.partition.offsetInSection[entryIndex] / safeCols) * rowH;
}
