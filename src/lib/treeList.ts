/**
 * Pure flattening helper for inline expandable folders in List view.
 *
 * Inserts lazily-loaded child entries directly after their expanded parent folder so the
 * virtualized flat scroller, selection, cursor, and context menus work uniformly at any depth.
 */

export interface TreeEntryLike {
  path: string;
  isDir: boolean;
}

export interface FlattenedTree<T extends TreeEntryLike> {
  entries: T[];
  /** Nesting depth (0 for top-level entries, 1+ for expanded children). */
  depths: Record<string, number>;
  /** Direct parent folder path for each nested child entry. */
  parents: Record<string, string>;
}

const MAX_TREE_DEPTH = 8;

/**
 * Flattens `roots` with any expanded folders' children from `childrenByPath`, transforming
 * each level's children via `prepare` (e.g. filter + sort). Guards against cycles and caps
 * nesting at `MAX_TREE_DEPTH`.
 */
export function flattenTree<T extends TreeEntryLike>(
  roots: readonly T[],
  expanded: ReadonlySet<string>,
  childrenByPath: Readonly<Record<string, readonly T[]>>,
  prepare: (items: readonly T[]) => T[],
): FlattenedTree<T> {
  const depths: Record<string, number> = Object.create(null);
  const parents: Record<string, string> = Object.create(null);
  if (expanded.size === 0) {
    return { entries: [...roots], depths, parents };
  }

  const out: T[] = [];
  const ancestors = new Set<string>();

  function visit(list: readonly T[], depth: number, parentPath: string | null) {
    for (const item of list) {
      out.push(item);
      if (depth > 0) {
        depths[item.path] = depth;
        if (parentPath !== null) parents[item.path] = parentPath;
      }
      if (
        item.isDir &&
        depth < MAX_TREE_DEPTH &&
        expanded.has(item.path) &&
        !ancestors.has(item.path)
      ) {
        const rawChildren = childrenByPath[item.path];
        if (rawChildren && rawChildren.length > 0) {
          ancestors.add(item.path);
          visit(prepare(rawChildren), depth + 1, item.path);
          ancestors.delete(item.path);
        }
      }
    }
  }

  visit(roots, 0, null);
  return { entries: out, depths, parents };
}
