/** Folder comparison: what the core sends (`compare::Row`) and what the window makes of it. */

export type CompareStatus = "added" | "removed" | "modified" | "identical" | "skipped";
export type CompareSide = "left" | "right";

export interface CompareRow {
  /** Path below the compared folders. */
  path: string;
  status: CompareStatus;
  isDir: boolean;
  leftSize: number | null;
  rightSize: number | null;
  leftModified: number | null;
  rightModified: number | null;
  /** The side changed later, when the two times differ. */
  newer: CompareSide | null;
  note: "link" | "kind" | "cloud" | "name" | "unreadable" | null;
}

/** The order the filters are shown in, with their names. */
export const STATUSES: { status: CompareStatus; label: string }[] = [
  { status: "removed", label: "Removed" },
  { status: "added", label: "Added" },
  { status: "modified", label: "Modified" },
  { status: "identical", label: "Identical" },
  { status: "skipped", label: "Skipped" },
];

export function countByStatus(rows: CompareRow[]): Record<CompareStatus, number> {
  const counts = { added: 0, removed: 0, modified: 0, identical: 0, skipped: 0 };
  for (const row of rows) counts[row.status]++;
  return counts;
}

/**
 * The items a "copy missing and newer" from `from` to the other side takes: what only `from`
 * has, and files that differ and were changed later there. Links, things only in the cloud
 * and a file facing a folder are left for the person to sort out.
 */
export function toCopy(rows: CompareRow[], from: CompareSide): string[] {
  const onlyThere: CompareStatus = from === "left" ? "removed" : "added";
  return rows
    .filter(
      (row) =>
        row.note === null &&
        (row.status === onlyThere || (row.status === "modified" && row.newer === from)),
    )
    .map((row) => row.path);
}

/** A few words on a row, under its path. */
export function noteText(row: CompareRow): string {
  if (row.note === "link") return "Link, not followed";
  if (row.note === "kind") return "Different kinds of item";
  if (row.note === "unreadable") return "Couldn't be read";
  if (row.note === "name") return "Name can't be copied from here";
  if (row.note === "cloud") {
    return row.status === "identical" || row.status === "modified"
      ? "Only in the cloud, content not checked"
      : "Only in the cloud";
  }
  if (row.status === "modified" && row.newer) return `Newer on the ${row.newer}`;
  return "";
}
