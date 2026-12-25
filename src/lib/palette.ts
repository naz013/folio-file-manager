/** Fuzzy matching and the list of recent folders behind the command palette (Ctrl+K). */

const RECENT_KEY = "folio.recent";
const RECENT_LIMIT = 20;

/**
 * How well `query` matches `text`: its letters must appear in order, and runs, word starts
 * and early matches score higher. Null when it doesn't match at all.
 */
export function fuzzyScore(query: string, text: string): number | null {
  const q = query.toLowerCase().replace(/\s+/g, "");
  if (!q) return 0;
  const t = text.toLowerCase();
  let score = 0;
  let from = 0;
  let previous = -2;
  for (const ch of q) {
    const at = t.indexOf(ch, from);
    if (at < 0) return null;
    // A letter right after the last one, or at the start of a word, counts for more.
    const wordStart = at === 0 || /[\s\\/._-]/.test(t[at - 1]);
    score += 1 + (at === previous + 1 ? 3 : 0) + (wordStart ? 2 : 0) - Math.min(at - from, 5) * 0.1;
    previous = at;
    from = at + 1;
  }
  // Shorter texts that match are the better match.
  return score - t.length * 0.01;
}

/** Converts a SQLite frecency score into a bounded ranking boost for `Ctrl+K`. */
export function frecencyBoost(score: number): number {
  if (!Number.isFinite(score) || score <= 0) return 0;
  return Math.min(4.0, Math.log1p(score) * 0.9);
}

/**
 * Matches `query` against an item's `label`, and optionally its full path `detail`
 * (with a slight preference for label matches so folder basenames win ties).
 */
export function scorePaletteMatch(query: string, label: string, detail?: string): number | null {
  const onLabel = fuzzyScore(query, label);
  const onDetail = detail ? fuzzyScore(query, detail) : null;
  if (onLabel === null && onDetail === null) return null;
  if (onLabel !== null && onDetail !== null) return Math.max(onLabel + 0.5, onDetail);
  return onLabel !== null ? onLabel + 0.5 : onDetail;
}

export function loadRecent(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    if (Array.isArray(saved)) return saved.filter((p): p is string => typeof p === "string");
  } catch {
    // Unreadable: start with none.
  }
  return [];
}

/** Canonical key for deduplicating folder paths in the command palette. */
export function normPathKey(path: string): string {
  const trimmed = path.trim();
  if (trimmed.includes("\\") || /^[a-z]:/i.test(trimmed)) {
    let s = trimmed.replaceAll("/", "\\").toLowerCase();
    while (s.length > 3 && s.endsWith("\\")) s = s.slice(0, -1);
    return s;
  }
  let s = trimmed;
  while (s.length > 1 && s.endsWith("/")) s = s.slice(0, -1);
  return s;
}

/** Two spellings of one Windows path differ only in case. */
const same = (a: string, b: string) => normPathKey(a) === normPathKey(b);

export function clearRecent() {
  try {
    localStorage.removeItem(RECENT_KEY);
  } catch {
    // Nothing to clear.
  }
}

/** Puts `path` first among the recent folders, once. */
export function recordRecent(path: string) {
  const next = [path, ...loadRecent().filter((p) => !same(p, path))].slice(0, RECENT_LIMIT);
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify(next));
  } catch {
    // Recent folders just aren't kept.
  }
}
