import { listDrives, type Drive } from "$lib/api/fs";

/**
 * Shared drive list and free-space state for the current window.
 *
 * Refreshed on mount, after operations that change free space (copy, move, delete,
 * emptying the Recycle Bin), and whenever the window returns to the front.
 */
let drives = $state.raw<Drive[]>([]);
let seq = 0;
let applied = 0;

function sameDrives(a: Drive[], b: Drive[]): boolean {
  return (
    a.length === b.length &&
    a.every(
      (d, i) =>
        d.path === b[i].path &&
        d.total === b[i].total &&
        d.free === b[i].free &&
        d.ejectable === b[i].ejectable,
    )
  );
}

/** Re-queries the OS for drive capacity and free space, ignoring stale out-of-order replies. */
async function refresh(): Promise<Drive[]> {
  const id = ++seq;
  try {
    const next = await listDrives();
    if (id > applied) {
      applied = id;
      if (!sameDrives(drives, next)) drives = next;
    }
    return drives;
  } catch {
    return drives;
  }
}

export const driveSpace = {
  get drives() {
    return drives;
  },
  refresh,
};

export function driveSpaceChanged(): void {
  void refresh();
}
