/** Configuration and helpers for resizable, toggleable List view columns. */

export type OptionalColumn = "kind" | "modified" | "size";

export const OPTIONAL_COLUMNS: readonly OptionalColumn[] = ["kind", "modified", "size"];

export interface ListColumns {
  widths: Record<OptionalColumn, number>;
  hidden: OptionalColumn[];
}

export const MIN_COL_WIDTH = 64;
export const MAX_COL_WIDTH = 420;

export const DEFAULT_COL_WIDTHS: Readonly<Record<OptionalColumn, number>> = {
  kind: 110,
  modified: 180,
  size: 90,
};

export const DEFAULT_LIST_COLUMNS: ListColumns = {
  widths: { ...DEFAULT_COL_WIDTHS },
  hidden: [],
};

export function clampColWidth(w: number): number {
  if (!Number.isFinite(w)) return MIN_COL_WIDTH;
  return Math.max(MIN_COL_WIDTH, Math.min(MAX_COL_WIDTH, Math.round(w)));
}

/** Validates a persisted `listColumns` blob, falling back to safe defaults for bad fields. */
export function readListColumns(raw: unknown): ListColumns {
  const obj = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  const wRaw =
    obj.widths && typeof obj.widths === "object" ? (obj.widths as Record<string, unknown>) : {};
  const widths: Record<OptionalColumn, number> = {
    kind: typeof wRaw.kind === "number" ? clampColWidth(wRaw.kind) : DEFAULT_COL_WIDTHS.kind,
    modified:
      typeof wRaw.modified === "number"
        ? clampColWidth(wRaw.modified)
        : DEFAULT_COL_WIDTHS.modified,
    size: typeof wRaw.size === "number" ? clampColWidth(wRaw.size) : DEFAULT_COL_WIDTHS.size,
  };
  const hidden = Array.isArray(obj.hidden)
    ? obj.hidden.filter(
        (c, i, all): c is OptionalColumn =>
          typeof c === "string" &&
          (OPTIONAL_COLUMNS as readonly string[]).includes(c) &&
          all.indexOf(c) === i,
      )
    : [];
  return { widths, hidden };
}

/** Builds the CSS `grid-template-columns` value for List view header or rows. */
export function listGridTemplate(cols: ListColumns, includeIcon: boolean, iconWidth = 26): string {
  const tracks: string[] = [];
  if (includeIcon) tracks.push(`${iconWidth}px`);
  tracks.push("minmax(140px, 1fr)");
  for (const key of OPTIONAL_COLUMNS) {
    if (!cols.hidden.includes(key)) tracks.push(`${cols.widths[key]}px`);
  }
  return tracks.join(" ");
}

/** Short display label for the Kind column in List view. */
export function entryKindLabel(entry: { name: string; isDir: boolean }): string {
  if (entry.isDir) return "Folder";
  const dot = entry.name.lastIndexOf(".");
  if (dot <= 0 || dot === entry.name.length - 1) return "File";
  const ext = entry.name.slice(dot + 1);
  return ext.length <= 10 ? ext.toUpperCase() : "File";
}
