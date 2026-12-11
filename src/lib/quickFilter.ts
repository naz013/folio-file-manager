import type { Entry } from "$lib/api/fs";

export type FileKind = "images" | "documents" | "videos" | "archives";
export type DateRange = "today" | "week";

/** The transient chips on a folder: kinds combine with "or", the date and size narrow further. */
export interface QuickFilter {
  kinds: FileKind[];
  date: DateRange | null;
  large: boolean;
}

export const NO_QUICK_FILTER: QuickFilter = { kinds: [], date: null, large: false };

export const KIND_CHIPS: { id: FileKind; label: string }[] = [
  { id: "images", label: "Images" },
  { id: "documents", label: "Documents" },
  { id: "videos", label: "Videos" },
  { id: "archives", label: "Archives" },
];

export const DATE_CHIPS: { id: DateRange; label: string }[] = [
  { id: "today", label: "Modified today" },
  { id: "week", label: "Modified this week" },
];

/** "Large" starts above this many bytes. */
export const LARGE_BYTES = 100 * 1024 * 1024;

const EXTENSIONS: Record<FileKind, Set<string>> = {
  images: new Set([
    "jpg",
    "jpeg",
    "png",
    "gif",
    "webp",
    "bmp",
    "svg",
    "heic",
    "heif",
    "tif",
    "tiff",
    "ico",
    "avif",
  ]),
  documents: new Set([
    "pdf",
    "doc",
    "docx",
    "xls",
    "xlsx",
    "ppt",
    "pptx",
    "odt",
    "ods",
    "odp",
    "txt",
    "rtf",
    "md",
    "csv",
  ]),
  videos: new Set(["mp4", "mkv", "mov", "avi", "webm", "wmv", "m4v", "flv"]),
  archives: new Set(["zip", "tar", "gz", "tgz", "xz", "txz", "7z", "rar", "bz2"]),
};

/** The kind a file name belongs to, or null for folders-as-names and anything unlisted. */
export function kindOf(name: string): FileKind | null {
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return null;
  const ext = name.slice(dot + 1).toLowerCase();
  for (const kind of Object.keys(EXTENSIONS) as FileKind[]) {
    if (EXTENSIONS[kind].has(ext)) return kind;
  }
  return null;
}

export const isQuickActive = (f: QuickFilter) => f.kinds.length > 0 || f.date !== null || f.large;

/** Start of the day (or of the week, Monday first) that a "modified" chip counts from. */
export function rangeStart(range: DateRange, now: number): number {
  const d = new Date(now);
  d.setHours(0, 0, 0, 0);
  if (range === "week") d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
  return d.getTime();
}

/** Builds the test for one render; the date is read once so a 10,000-item list costs one call. */
export function quickMatcher(f: QuickFilter, now = Date.now()): (e: Entry) => boolean {
  if (!isQuickActive(f)) return () => true;
  const kinds = new Set(f.kinds);
  const since = f.date ? rangeStart(f.date, now) : null;
  return (e) => {
    if (kinds.size) {
      if (e.isDir) return false;
      const kind = kindOf(e.name);
      if (!kind || !kinds.has(kind)) return false;
    }
    if (since !== null && (e.modified === null || e.modified < since)) return false;
    if (f.large && (e.isDir || e.size <= LARGE_BYTES)) return false;
    return true;
  };
}

export function toggleKind(f: QuickFilter, kind: FileKind): QuickFilter {
  const kinds = f.kinds.includes(kind) ? f.kinds.filter((k) => k !== kind) : [...f.kinds, kind];
  return { ...f, kinds };
}
