import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";
import type { Digests } from "$lib/checksum";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { ArchiveListing } from "$lib/archive";
import type { CompareRow } from "$lib/compare";
import { binName } from "$lib/shortcuts";
import type { ImageInfo } from "$lib/imageinfo";
import { joinPath, parentOf, pathSegments, separatorOf } from "$lib/paths";

/** A directory entry (decoded from `fs::Entry` in src-tauri/src/fs/mod.rs). */
export interface Entry {
  name: string;
  path: string;
  isDir: boolean;
  size: number;
  /** Milliseconds since the Unix epoch. */
  modified: number | null;
  hidden: boolean;
  /** Whether the entry is a symbolic link or NTFS junction. */
  isSymlink?: boolean;
  /** Whether the symlink's target is missing or unreadable. */
  isBroken?: boolean;
  /** Optional 1-based line number from an in-file content search hit. */
  line?: number;
  /** Optional trimmed excerpt of the first matching line from content search. */
  snippet?: string;
}

/** Wire format from Rust (`fs::Entry`): `[name, flags, size, modified]`. */
type WireEntry = [name: string, flags: number, size: number, modified: number | null];
const FLAG_DIR = 1;
const FLAG_HIDDEN = 2;
const FLAG_SYMLINK = 4;
const FLAG_BROKEN = 8;

const decode = (path: string, [name, flags, size, modified]: WireEntry): Entry => ({
  name,
  path,
  isDir: (flags & FLAG_DIR) !== 0,
  size,
  modified,
  hidden: (flags & FLAG_HIDDEN) !== 0,
  isSymlink: (flags & FLAG_SYMLINK) !== 0,
  isBroken: (flags & FLAG_BROKEN) !== 0,
});

export async function listDir(path: string): Promise<Entry[]> {
  const wire = await invoke<WireEntry[]>("list_dir", { path });
  const base = joinPath(path, "");
  return wire.map((w) => decode(base + w[0], w));
}

/** Every item that carries `tag`, from any folder, with the tag ids of each, by path. */
export async function tagFiles(
  tag: number,
): Promise<{ entries: Entry[]; tags: Record<string, number[]> }> {
  const wire = await invoke<[string, WireEntry, number[]][]>("tag_files", { tag });
  return {
    entries: wire.map(([path, w]) => decode(path, w)),
    tags: Object.fromEntries(wire.map(([path, , ids]) => [path, ids])),
  };
}

/** What a smart folder looks for. Everything given must hold. */
export interface SmartCriteria {
  /** Items must have all of these tags. */
  tags: number[];
  /** Part of the name, or a pattern with `*` and `?`; empty for any name. */
  text: string;
  /** Changed within this many days up to now. */
  modifiedDays: number | null;
  /** Only in this folder or below; needed when no tag is given. */
  folder: string | null;
}
/** A saved search, worked out again each time it is opened. */
export interface SmartFolder {
  id: number;
  name: string;
  criteria: SmartCriteria;
}
/** What `smartOpen` rejects with when a newer look at the same smart folder took over (`smart::SUPERSEDED`). */
export const SMART_SUPERSEDED = "A newer look at this smart folder took over";
export const smartList = () => invoke<SmartFolder[]>("smart_list");
/** Adds a smart folder, or changes the one with `id`. Rejects with why it can't be saved. */
export const smartSave = (id: number | null, name: string, criteria: SmartCriteria) =>
  invoke<SmartFolder>("smart_save", { id, name, criteria });
export const smartDelete = (id: number) => invoke<void>("smart_delete", { id });
/** What the smart folder matches right now, with the tag ids of each, by path. */
export async function smartOpen(
  id: number,
): Promise<{ entries: Entry[]; tags: Record<string, number[]> }> {
  const wire = await invoke<[string, WireEntry, number[]][]>("smart_open", { id });
  return {
    entries: wire.map(([path, w]) => decode(path, w)),
    tags: Object.fromEntries(wire.map(([path, , ids]) => [path, ids])),
  };
}
export const homeDir = () => invoke<string>("home_dir");
export const watchDir = (path: string) => invoke<void>("watch_dir", { path });
export const openPath = (path: string) => invoke<void>("open_path", { path });

/** Starts a native OS drag so files can be dropped into Explorer and other apps. */
export const startDrag = (paths: string[]) => invoke<void>("start_drag", { paths });

/** The modifier keys held right now; a native drop doesn't report them. */
export const modifierKeys = () =>
  invoke<{ ctrl: boolean; shift: boolean; space: boolean }>("modifier_keys");

/**
 * Makes `path` the one file the `preview://` protocol serves, and resolves to its URL. Naming
 * a file replaces the last; `releasePreview` closes the access.
 */
export async function previewUrl(path: string): Promise<string> {
  await invoke<void>("preview_allow", { path });
  return convertFileSrc(path, "preview");
}

export const releasePreview = () => invoke<void>("preview_allow", { path: null });

/** What the core says for a file that is only in the cloud: it is not read until opened on purpose. */
export const CLOUD_ONLY = "Only in the cloud";

/** A plugin found in the plugins folder; see `load` in `$lib/plugins`. */
export interface PluginFound {
  id: string;
  manifest: string | null;
  error: string | null;
  digest: string | null;
  bundled: boolean;
}
export const pluginsList = () => invoke<PluginFound[]>("plugins_list");
/** Lets a plugin be served: its files as they are must be the code with `digest` (what was approved). */
export const pluginsPin = (id: string, digest: string) =>
  invoke<void>("plugins_pin", { id, digest });
/** The plugins folder (made if missing), for opening in the file manager. */
export const pluginsFolder = () => invoke<string>("plugins_folder");

/** Where a plugin's page is served from (the `plugin://` protocol): `<id>/<file>`. */
export function pluginUrl(id: string, file: string): string {
  const base = convertFileSrc("x", "plugin").slice(0, -1);
  return base + id + "/" + file.split("/").map(encodeURIComponent).join("/");
}

/** The start of a text file; rejects for files that are not text. */
export const readTextPreview = (path: string, encoding?: string) =>
  invoke<{ text: string; truncated: boolean; encoding: string; bom: boolean }>(
    "read_text_preview",
    { path, encoding: encoding ?? null },
  );

/** A piece of a text file: from byte `offset`, up to `length` bytes, cut at characters. */
export interface TextRange {
  text: string;
  /** Where the text starts in the file, in bytes. */
  start: number;
  /** Where the next piece starts. */
  end: number;
  /** The file's size in bytes. */
  size: number;
  /** The encoding the text was read in: `utf-8`, `utf-16le`, `utf-16be` or `windows-1252`. */
  encoding: string;
  /** The file starts with a byte-order mark. */
  bom: boolean;
}
export const readTextRange = (path: string, offset: number, length: number, encoding?: string) =>
  invoke<TextRange>("read_text_range", { path, offset, length, encoding: encoding ?? null });

/**
 * What is inside a zip or tar archive, read from its index: nothing is unpacked. An archive that is
 * encrypted, damaged or of another kind is a listing that says so; only an unreadable file rejects.
 */
export const listArchive = (path: string) => invoke<ArchiveListing>("list_archive", { path });

/**
 * A picture's size and EXIF details; null for anything the core can't read (never an error).
 * The place it was taken is only included when `withLocation` is true.
 */
export const readImageInfo = (path: string, withLocation = false) =>
  invoke<ImageInfo | null>("read_image_info", { path, withLocation });

/** A piece of a file as bytes: from byte `offset`, up to `length` bytes. */
export interface BytesRange {
  data: Uint8Array;
  /** Where the bytes start in the file. */
  start: number;
  /** Where the next piece starts. */
  end: number;
  /** The file's size in bytes. */
  size: number;
}
/** The core sends the start and the size (8 bytes each, little endian), then the bytes. */
export async function readBytesRange(
  path: string,
  offset: number,
  length: number,
): Promise<BytesRange> {
  const buf = await invoke<ArrayBuffer>("read_bytes_range", { path, offset, length });
  const view = new DataView(buf);
  const start = Number(view.getBigUint64(0, true));
  const size = Number(view.getBigUint64(8, true));
  const data = new Uint8Array(buf, 16);
  return { data, start, end: start + data.length, size };
}

/** A raster image read from the folder of a file a plugin is previewing. */
export interface SiblingImage {
  mime: string;
  data: Uint8Array;
}

/** The core sends 1 byte for the MIME type's length, its UTF-8 bytes, then the image bytes. */
export async function readSiblingImage(path: string, relative: string): Promise<SiblingImage> {
  const buf = await invoke<ArrayBuffer>("read_sibling_image", { path, relative });
  const bytes = new Uint8Array(buf);
  const mimeLen = bytes[0] ?? 0;
  const mime = new TextDecoder().decode(bytes.subarray(1, 1 + mimeLen));
  const data = bytes.subarray(1 + mimeLen);
  return { mime, data };
}

/** An item in the Recycle Bin. */
export interface BinItem {
  id: string;
  name: string;
  original: string;
  /** Seconds since 1970. */
  deleted: number;
}
/** What an item weighs: bytes for a file, an entry count for a folder. */
export interface BinSize {
  id: string;
  size: number | null;
  entries: number | null;
}
/** The screens a tab can show in the spot of a folder path. */
export const BIN_PATH = "folio:recycle-bin";
export const STORAGE_PATH = "folio:storage";
export const CLEANUP_PATH = "folio:cleanup";
export const SETTINGS_PATH = "folio:settings";
export const PLUGINS_PATH = "folio:plugins";
export const TAGS_PATH = "folio:tags";

export type Place = "bin" | "storage" | "cleanup" | "settings" | "plugins" | "tags";

const PLACES: Record<string, { place: Place; title: string }> = {
  [BIN_PATH]: { place: "bin", title: binName() },
  [STORAGE_PATH]: { place: "storage", title: "Storage" },
  [CLEANUP_PATH]: { place: "cleanup", title: "Cleanup" },
  [SETTINGS_PATH]: { place: "settings", title: "Settings" },
  [PLUGINS_PATH]: { place: "plugins", title: "Plugins" },
  [TAGS_PATH]: { place: "tags", title: "Tags" },
};

/** The screen a tab's path stands for, or null for a real folder. */
export const placeOf = (path: string): Place | null => PLACES[path]?.place ?? null;
/** What a tab showing a screen is called, or null for a real folder. */
export const placeTitle = (path: string): string | null => PLACES[path]?.title ?? null;

export const binList = () => invoke<BinItem[]>("bin_list");
export const binSizes = () => invoke<BinSize[]>("bin_sizes");
/** An item as listed; the core acts on it only if all of it still matches. */
export type BinRef = Pick<BinItem, "id" | "original" | "deleted">;
export const binRestore = (items: BinRef[]) => invoke<void>("bin_restore", { items });
/** Deletes items from the Recycle Bin for good; ask first. */
export const binPurge = (items: BinRef[], onProgress: (done: number) => void) => {
  const progress = new Channel<number>();
  progress.onmessage = onProgress;
  return invoke<void>("bin_purge", { items, progress });
};

/** A folder with its size from the scan cache. */
export interface SizedDir {
  path: string;
  name: string;
  bytes: number;
  files: number;
}
export interface BigFile {
  path: string;
  size: number;
  /** Seconds since 1970. */
  modified: number;
}
export interface ScanRoot {
  root: string;
  scannedAt: number;
  bytes: number;
  files: number;
}
export interface ScanProgress {
  root: string;
  files: number;
  bytes: number;
}
export interface ScanDone extends ScanProgress {
  cancelled: boolean;
  error: string | null;
  /** The drive's file table was read (fast scan) instead of walking the folders. */
  fast: boolean;
  /** Why a fast scan was not used and the folders were walked, when that happened. */
  note: string | null;
}
/**
 * Scans a folder in the background; progress and the end arrive as events. `fast` reads the
 * drive's file table through an elevated helper, after Windows' own permission prompt.
 */
export const scanStart = (root: string, fast = false) => invoke<void>("scan_start", { root, fast });
export const scanCancel = () => invoke<void>("scan_cancel");
/** The subfolders of a scanned folder, largest first. */
export const scanChildren = (dir: string) => invoke<SizedDir[]>("scan_children", { dir });
export const scanLarge = (min: number, limit: number) =>
  invoke<BigFile[]>("scan_large", { min, limit });
/** Large files untouched for a while, biggest first; never from a protected location. */
export const cleanupLargeOld = (minBytes: number, olderThanDays: number, limit: number) =>
  invoke<BigFile[]>("cleanup_large_old", { minBytes, olderThanDays, limit });
/** Installers and archives in Downloads untouched for a while, biggest first. */
export const cleanupOldDownloads = (olderThanDays: number, limit: number) =>
  invoke<BigFile[]>("cleanup_old_downloads", { olderThanDays, limit });
/** An unfinished copy left behind (`*.folio-partial`): a file, or a folder with all in it. */
export interface PartialCopy extends BigFile {
  isDir: boolean;
}
/** Unfinished copies left alone for a while. Fails while a copy or move is running. */
export const cleanupPartials = (olderThanDays: number, limit: number) =>
  invoke<PartialCopy[]>("cleanup_partials", { olderThanDays, limit });
/** Moves listed unfinished copies to the Recycle Bin, those still exactly as listed. */
export const cleanupTrashPartials = (items: PartialCopy[]) =>
  invoke<CleanupTrash>("cleanup_trash_partials", { items });
/** A file that programs can make again, in one of the few places cleanup looks for them. */
export interface TempFile extends BigFile {
  /** The kind of place it is in: "Temporary files", "Chrome cache". */
  place: string;
}
/** A place on the list of where temp files and caches are looked for. */
export interface TempPlace {
  label: string;
  path: string;
  minAgeDays: number;
}
/** Files in the short list of places that keep throw-away files, and the places looked in. */
export const cleanupTemp = (limit: number) =>
  invoke<{ files: TempFile[]; places: TempPlace[]; complete: boolean }>("cleanup_temp", {
    limit,
  });
/** Moves listed temp files to the Recycle Bin: those still in a listed place and exactly as listed. */
export const cleanupTrashTemp = (items: TempFile[]) =>
  invoke<CleanupTrash>("cleanup_trash_temp", { items });
/** Copies of one file: same size and same content, newest first. */
export interface DuplicateGroup {
  id: string;
  size: number;
  files: BigFile[];
}
export interface Duplicates {
  groups: DuplicateGroup[];
  /** False when the search stopped at its limits, so there may be more. */
  complete: boolean;
  /** Files that could not be read and were left out. */
  unreadable: number;
}
/** Stops the duplicate search in progress. */
export const cleanupDuplicatesCancel = () => invoke<void>("cleanup_duplicates_cancel");
/** Groups of identical files among the scanned files of at least `minBytes`. */
export const cleanupDuplicates = (minBytes: number) =>
  invoke<Duplicates>("cleanup_duplicates", { minBytes });
/** A reviewed group: every copy, and the ones to move to the Recycle Bin. */
export interface ReviewedGroup {
  files: BigFile[];
  remove: string[];
}
/** Moves the marked copies; the core never moves a group's last copy. */
export const cleanupTrashDuplicates = (groups: ReviewedGroup[]) =>
  invoke<CleanupTrash>("cleanup_trash_duplicates", { groups });
/** Result of `cleanup_trash`. */
export interface CleanupTrash {
  job: number | null;
  leftAlone: number;
}
/** Moves cleanup-listed files to the Recycle Bin, those still exactly as listed. */
/** `keep` are the copies groups of duplicates keep: never moved from a plain list. */
export const cleanupTrash = (items: BigFile[], keep: string[]) =>
  invoke<CleanupTrash>("cleanup_trash", { items, keep });
export interface Drive {
  path: string;
  total: number;
  free: number;
  ejectable: boolean;
}
export const listDrives = () => invoke<Drive[]>("list_drives");
export const ejectDrive = (path: string) => invoke<void>("eject_drive", { path });
/** Bytes per category in a scanned folder: Documents, Images, Video, Audio, Archives, Apps, Other. */
export const scanCategories = (dir: string) => invoke<number[]>("scan_categories", { dir });
export const SCAN_CATEGORIES = [
  "Documents",
  "Images",
  "Video",
  "Audio",
  "Archives",
  "Apps",
  "Other",
] as const;
export const scanRunning = () => invoke<boolean>("scan_running");
/** The size of a scanned folder: [bytes, files], or null if it hasn't been scanned. */
export const scanSize = (dir: string) => invoke<[number, number] | null>("scan_size", { dir });
/** What a folder holds, counted fresh from the disk. */
export interface Measured {
  bytes: number;
  files: number;
  folders: number;
  /** Why it was not counted, if it was not: the numbers are then zero. */
  skipped: "network" | "cloud" | "large" | null;
}
/**
 * Counts a folder in the background; null if `measureCancel(id)` stopped it first. A folder
 * that was not counted (too big, or not to be read unasked) answers with `skipped` set.
 * `auto` marks a count nobody asked for, which a network folder, a cloud-only folder or the
 * top of a drive is not given. Call `measureCancel` only for a count that is still running.
 */
export const measureDir = (id: number, dir: string, auto = false) =>
  invoke<Measured | null>("measure_dir", { id, dir, auto });
export const measureCancel = (id: number) => invoke<void>("measure_cancel", { id });
export const scanRoots = () => invoke<ScanRoot[]>("scan_roots");
export const onScanProgress = (cb: (p: ScanProgress) => void): Promise<UnlistenFn> =>
  listen<ScanProgress>("scan-progress", (e) => cb(e.payload));
export const onScanDone = (cb: (d: ScanDone) => void): Promise<UnlistenFn> =>
  listen<ScanDone>("scan-done", (e) => cb(e.payload));

/** Opt-in crash reporting, kept on this computer. */
export interface CrashState {
  /** null until the user has answered. */
  consent: boolean | null;
  sessions: number;
  crashed: number;
  reports: number;
  dir: string;
}
export const crashState = () => invoke<CrashState>("crash_state");
export const crashSet = (on: boolean) => invoke<CrashState>("crash_set", { on });
export const crashClear = () => invoke<CrashState>("crash_clear");
/** Shows the folder where crash reports are kept. */
export const logsOpen = () => invoke<void>("logs_open");

/** Fails with a reason while Folio is busy with files: an update must wait for it. */
export const updateGate = () => invoke<void>("update_gate");
export const updateRestart = () => invoke<void>("update_restart");

/** Puts the latest cut or copy on the system clipboard, so Explorer can paste it too. */
export const clipboardMirror = (paths: string[], cut: boolean) =>
  invoke<void>("clipboard_mirror", { paths, cut });
/** Whether another program has unconsumed files on the system clipboard. */
export const clipboardHasFiles = () => invoke<boolean>("clipboard_has_files");
/** A folder visit entry ranked by frecency (visit count + recency). */
export interface VisitEntry {
  path: string;
  visits: number;
  lastVisit: number;
  score: number;
}

export const historyRecord = (path: string) => invoke<void>("history_record", { path });
export const historyTop = (limit = 200) => invoke<VisitEntry[]>("history_top", { limit });
export const historyClear = () => invoke<void>("history_clear");

/** Files cut or copied in another program since the last look, if any. */
export const clipboardTake = () => invoke<[string[], boolean] | null>("clipboard_take");

/** An item on the clipboard shelf, checked against the disk when it was listed. */
export interface ShelfItem {
  path: string;
  mode: "copy" | "cut";
  /** False for an item that went missing after it was shelved. */
  exists: boolean;
  isDir: boolean;
  size: number;
}
export const shelfList = () => invoke<ShelfItem[]>("shelf_list");
/** Puts items on the shelf to copy or move later; the files are not touched. */
export const shelfAdd = (paths: string[], mode: "copy" | "cut") =>
  invoke<void>("shelf_add", { paths, mode });
export const shelfSetMode = (path: string, mode: "copy" | "cut") =>
  invoke<void>("shelf_set_mode", { path, mode });
/** Takes items off the shelf; the files are not touched. */
export const shelfRemove = (paths: string[]) => invoke<void>("shelf_remove", { paths });
export const shelfClear = () => invoke<void>("shelf_clear");

/** A tag: one of the seven colours, or a named tag with an optional colour. */
export interface Tag {
  id: number;
  name: string;
  /** One of the seven colour names, or null for a plain named tag. */
  color: string | null;
  /** How many items carry the tag. */
  items: number;
}
export const tagList = () => invoke<Tag[]>("tag_list");
/** Why tags won't be saved, if the tag database can't be used. */
export const tagStoreError = () => invoke<string | null>("tag_store_error");
export const tagCreate = (name: string, color: string | null) =>
  invoke<Tag>("tag_create", { name, color });
export const tagDelete = (id: number) => invoke<void>("tag_delete", { id });
export const tagRename = (id: number, name: string) => invoke<void>("tag_rename", { id, name });
export const tagRecolor = (id: number, color: string | null) =>
  invoke<void>("tag_recolor", { id, color });
/**
 * Tags `paths` with `tag`, or untags them if they all have it. `skipped` counts items that
 * couldn't be tagged.
 */
export const tagToggle = (paths: string[], tag: number) =>
  invoke<{ on: boolean; skipped: number }>("tag_toggle", { paths, tag });
/** The tagged items directly in `dir`: [name, tag ids]. */
export const tagsInDir = (dir: string) => invoke<[string, number[]][]>("tags_in_dir", { dir });

/** Shows the native OS context menu for `paths` at the cursor (Windows only for now). */
export const showContextMenu = (paths: string[], extended: boolean) =>
  invoke<void>("show_context_menu", { paths, extended });

/** URL of the OS thumbnail (or icon) for `path`, served by the Rust `thumb://` protocol. */
export const thumbUrl = (path: string, size: number) =>
  `${convertFileSrc(path, "thumb")}?s=${size}`;

/** Explorer's rule: dragging within a volume moves, across volumes copies. */
export function sameVolume(a: string, b: string): boolean {
  const root = (p: string) =>
    /^[a-zA-Z]:/.test(p)
      ? p.slice(0, 2).toLowerCase()
      : p.startsWith("\\\\")
        ? p.split("\\").slice(0, 4).join("\\").toLowerCase()
        : "/";
  return root(a) === root(b);
}

/** Undoes the latest file operation; resolves to its name, rejects with why it can't. */
export const undoOperation = () => invoke<string>("undo");
/** Redoes the latest undone file operation. */
export const redoOperation = () => invoke<string>("redo");
/** Starts moving to the Recycle Bin in the background; resolves to the job id. */
export const trashPaths = (targets: string[]) => invoke<number>("trash_paths", { targets });
export const renamePath = (path: string, newName: string) =>
  invoke<string>("rename_path", { path, newName });
/** One item of a batch rename and the name it should get. */
export interface RenamePlan {
  path: string;
  newName: string;
}
/** Why each rename of the batch can't be done (null where it can), in order. */
export const checkRenames = (plan: RenamePlan[]) =>
  invoke<(string | null)[]>("check_renames", { plan });
/** Renames the batch as one undo step; resolves to each item's new path. */
export const renameMany = (plan: RenamePlan[]) => invoke<string[]>("rename_many", { plan });
export const createFile = (parent: string, name: string) =>
  invoke<string>("create_file", { parent, name });
export const openTerminal = (dir: string) => invoke<void>("open_terminal", { dir });

/** Whether folders open with Folio (the "Open folders with Folio" setting), asked of the system. */
export const defaultManagerState = () => invoke<boolean>("default_manager_state");
/** Turns that setting on or off; resolves to what it is afterwards. */
export const defaultManagerSet = (on: boolean) => invoke<boolean>("default_manager_set", { on });
/** Folders Folio was started with (given by the system), once. */
export const launchFolders = () => invoke<string[]>("launch_folders");
/** Folders another start of Folio, or the system, asked this window to open. */
export const onOpenFolders = (cb: (folders: string[]) => void): Promise<UnlistenFn> =>
  listen<string[]>("open-folders", (e) => cb(e.payload));
export const createFolder = (parent: string, name: string) =>
  invoke<string>("create_folder", { parent, name });
/** Result of `copy_paths` (`commands::Copied`). */
export interface Copied {
  /** The folder copied into. */
  dest: string;
  /** The copy of each source. */
  paths: string[];
  /** Links that weren't copied because they can't be recreated on this system. */
  skipped: string[];
  /** Links in the copy that should point into it but still lead to the original. */
  notRepointed: string[];
}
/** A name in the destination that an item being copied or moved would collide with. */
export interface Conflict {
  source: string;
  existing: string;
  name: string;
  sourceIsDir: boolean;
  existingIsDir: boolean;
  /** Bytes; 0 for a folder. */
  sourceSize: number;
  existingSize: number;
  /** Milliseconds since the Unix epoch. */
  sourceModified: number | null;
  existingModified: number | null;
  /** False when replacing would also take the item itself or the destination. */
  canReplace: boolean;
  /** Identity of the existing item as shown; given back so a changed item isn't replaced. */
  existingId: string | null;
}
/** What to do about one conflict: replace (existing goes to the Recycle Bin), skip, or keep both. */
export type Choice = "replace" | "skip" | "both";
export const findConflicts = (sources: string[], dest: string) =>
  invoke<Conflict[]>("find_conflicts", { sources, dest });

/** A checksum being computed: `result` is null once it is cancelled. */
export interface ChecksumJob {
  result: Promise<Digests | null>;
  cancel: () => void;
}
/** Ids start from the time, so a reloaded page does not reuse one still in use. */
let checksumIds = Date.now();
/** Computes the SHA-256 of a file in the background, and with `older` its SHA-1 and MD5. */
export function startChecksum(path: string, older: boolean): ChecksumJob {
  const id = ++checksumIds;
  let running = true;
  const result = invoke<Digests | null>("checksum", { id, path, older }).finally(() => {
    running = false;
  });
  const cancel = () => {
    // A job that has ended has nothing to stop, and a stop for it would be left behind.
    if (running) invoke("checksum_cancel", { id }).catch(() => {});
    running = false;
  };
  return { result, cancel };
}

/**
 * Starts copying in the background; resolves to the id of the job in the queue. The
 * existing items for the sources in `replace` go to the Recycle Bin first.
 */
export const copyPaths = (
  sources: string[],
  dest: string,
  replace: string[] = [],
  replaceIds: (string | null)[] = [],
) => invoke<number>("copy_paths", { sources, dest, replace, replaceIds });
/** Result of `move_paths` (`commands::Moved`). */
export interface Moved {
  /** The folder moved into. */
  dest: string;
  /** Where each source ended up. */
  paths: string[];
  /** Sources a move to another drive had to leave: changed, in use, or links. */
  leftBehind: string[];
  /** Links in the moved folder that should point into it but dangle or are missing. */
  notRepointed: string[];
}
/** Starts moving in the background; resolves to the id of the job in the queue. */
export const movePaths = (
  sources: string[],
  dest: string,
  replace: string[] = [],
  replaceIds: (string | null)[] = [],
) => invoke<number>("move_paths", { sources, dest, replace, replaceIds });

/** How far a PDF is made smaller (`ops::pdf::Preset`). */
export type PdfPreset = "lossless" | "high" | "balanced" | "small" | "smallest";
/** What a finished tool job (PDF or picture) made. */
export interface MadeFile {
  path: string;
  /** Bytes of the inputs together, and of the new file. */
  before: number;
  after: number;
  /** One file made smaller, as opposed to merged, turned or cropped. */
  compressed: boolean;
  /** Something the user should read, when the job did not go as it should. */
  note?: string;
  /** What to say when it went well, in place of "Saved <name>". */
  message?: string;
}
/** Joins the PDFs in the order given into a new file called `name` next to the first. */
export const pdfMerge = (paths: string[], name: string) =>
  invoke<number>("pdf_merge", { paths, name });
/** Saves a smaller copy of a PDF as `name` next to it. */
export const pdfCompress = (path: string, preset: PdfPreset, name: string) =>
  invoke<number>("pdf_compress", { path, preset, name });

/** Packs items from one folder into a new zip next to them, named `name` or after them. */
export const zipCompress = (paths: string[], name?: string) =>
  invoke<number>("zip_compress", { paths, name: name ?? null });
/** Unpacks a zip into a new folder next to it, named after it. */
export const zipExtract = (path: string) => invoke<number>("zip_extract", { path });

/** What `tagsExport` wrote. */
export interface TagsExported {
  path: string;
  tags: number;
  files: number;
  /** Tagged items left out because they are no longer where they were tagged. */
  leftOut: number;
}
/** What `tagsImport` did. */
export interface TagsRestored {
  tagsCreated: number;
  filesTagged: number;
  missing: number;
}
/** Writes all tags and what carries them to a new "Folio tags.json" in `dir` (Documents if none). */
export const tagsExport = (dir?: string) =>
  invoke<TagsExported>("tags_export", { dir: dir ?? null });
/** Adds the tags of a tags file to the ones here; nothing is taken away. */
export const tagsImport = (path: string) => invoke<TagsRestored>("tags_import", { path });

/** How far a picture is made smaller (`ops::image_edit::Preset`). */
export type ImagePreset = "high" | "balanced" | "small" | "smallest";
/** One edit of a picture (`ops::image_edit::Edit`). Crop is in pixels of the picture as shown. */
export type ImageEdit =
  | { kind: "rotate"; turns: number }
  | { kind: "compress"; preset: ImagePreset }
  | { kind: "crop"; x: number; y: number; width: number; height: number };
/** Edits a picture in the background: as a copy next to it, or in its place (the original
 * goes to the Recycle Bin and Undo brings it back). */
export const imageEdit = (path: string, edit: ImageEdit, save: "copy" | "replace") =>
  invoke<number>("image_edit", { path, edit, save });
/** How many bytes the picture would be after `preset`; rejects if it can't be made smaller. */
export const imageEstimate = (path: string, preset: ImagePreset) =>
  invoke<number>("image_estimate", { path, preset });

/** A copy, move or delete in the operations queue (`queue::JobView`). */
export interface Job {
  id: number;
  kind: "copy" | "move" | "trash" | "edit";
  label: string;
  state: "queued" | "running" | "paused" | "done" | "failed" | "cancelled";
  bytesDone: number;
  bytesTotal: number;
  itemsDone: number;
  itemsTotal: number;
  /** Bytes per second, smoothed. */
  speed: number;
  etaSecs: number | null;
  error: string | null;
  /** `Copied`, `Moved` or `{ count, leftAlone }` once the job is done. */
  result: Copied | Moved | MadeFile | { count: number; leftAlone: number } | null;
}
/** Fires whenever a job started from this window changes. */
export const onQueueUpdate = (cb: (job: Job) => void): Promise<UnlistenFn> =>
  getCurrentWebviewWindow().listen<Job>("queue-update", (e) => cb(e.payload));
/** A command chosen in the macOS app menu: the id of the shortcut it stands for. */
export const onMenuAction = (cb: (id: string) => void): Promise<UnlistenFn> =>
  getCurrentWebviewWindow().listen<string>("menu-action", (e) => cb(e.payload));
/** Fires when closing this window was refused because its operations are still going. */
export const onCloseBlocked = (cb: () => void): Promise<UnlistenFn> =>
  getCurrentWebviewWindow().listen("queue-close-blocked", () => cb());
export const queuePause = (id: number) => invoke<void>("queue_pause", { id });
export const queueResume = (id: number) => invoke<void>("queue_resume", { id });
export const queueCancel = (id: number) => invoke<void>("queue_cancel", { id });
export const queueDismiss = (id: number) => invoke<void>("queue_dismiss", { id });

/** Fires (debounced) when the folder this window watches changes on disk. */
export const onDirChanged = (cb: (path: string) => void): Promise<UnlistenFn> =>
  getCurrentWebviewWindow().listen<{ path: string }>("dir-changed", (e) => cb(e.payload.path));

/** Tabs saved for this window (`session::WindowTabs`), or null for a fresh window. */
export interface WindowTabs {
  tabs: string[];
  active: number;
  /** Each tab's view mode, in tab order; "" (or absent) is the default. */
  views?: string[];
  /** Each tab's collapsed sidebar sections, comma separated, in tab order. */
  collapsed?: string[];
  /** Each tab's sort order (e.g. "modified:desc"), in tab order; "" (or absent) is the default. */
  sorts?: string[];
}

export const windowTabs = () => invoke<WindowTabs | null>("window_tabs");
export const saveTabs = (
  tabs: string[],
  active: number,
  views: string[],
  collapsed: string[],
  sorts: string[],
) => invoke<void>("save_tabs", { tabs, active, views, collapsed, sorts });

/** Opens a new window showing `tabs`, its top-left corner at logical screen position (x, y). */
export const openWindow = (tabs: WindowTabs, x: number, y: number) =>
  invoke<void>("open_window", { tabs, x, y });

/** A window's saved layout: its tabs plus dual-pane state (`workspaces::WorkspaceLayout`). */
export interface WorkspaceLayout extends WindowTabs {
  dualPane: boolean;
  secondPath: string;
}

/** A named saved workspace (`workspaces::Workspace`). */
export interface Workspace {
  id: number;
  name: string;
  layout: WorkspaceLayout;
}

/** A workspace resolved against the current filesystem (`workspaces::ResolvedWorkspace`). */
export interface ResolvedWorkspace {
  id: number;
  name: string;
  layout: WorkspaceLayout;
  missingTabs: string[];
  missingSecond: string | null;
  fellBack: boolean;
}

export const workspaceList = () => invoke<Workspace[]>("workspace_list");
export const workspaceSave = (id: number | null, name: string, layout: WorkspaceLayout) =>
  invoke<Workspace>("workspace_save", { id, name, layout });
export const workspaceUpdate = (id: number, layout: WorkspaceLayout) =>
  invoke<Workspace>("workspace_update", { id, layout });
export const workspaceRename = (id: number, name: string) =>
  invoke<Workspace>("workspace_rename", { id, name });
export const workspaceDelete = (id: number) => invoke<void>("workspace_delete", { id });
export const workspaceResolve = (id: number, fallback: string) =>
  invoke<ResolvedWorkspace>("workspace_resolve", { id, fallback });
/** Fires whenever any window saves, updates, renames, or deletes a workspace. */
export const onWorkspacesChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen("workspaces-changed", () => cb());

export { joinPath, parentOf, pathSegments, separatorOf };

/** What a recursive search looks for (see `search::Query` in src-tauri/src/search.rs). */
export interface SearchQuery {
  /** Part of a name, or a pattern with `*` and `?`; empty matches every name. */
  text: string;
  /** Size limits in bytes; folders have no size, so a limit leaves them out. */
  minSize: number | null;
  maxSize: number | null;
  hidden: boolean;
  /** When true, search inside text files instead of matching filenames. */
  contents?: boolean;
}

/** One message of a running search: more matches, or the end. */
export type SearchEvent =
  | { kind: "hits"; hits: Entry[] }
  | { kind: "done"; scanned: number; cancelled: boolean; truncated: boolean };

/**
 * Searches `dir` and everything below it, calling `onEvent` as matches are found. Resolves
 * when the search is over (it ends with a "done" event); `searchCancel(id)` ends it early.
 */
export async function searchDir(
  id: number,
  dir: string,
  query: SearchQuery,
  onEvent: (event: SearchEvent) => void,
): Promise<void> {
  const events = new Channel<SearchEvent>();
  events.onmessage = onEvent;
  await invoke<void>("search_dir", { id, dir, query, events });
}
export const searchCancel = (id: number) => invoke<void>("search_cancel", { id });

/** How a folder comparison ended (`compare::Outcome`). */
export interface CompareOutcome {
  scanned: number;
  /** Identical items found, including any past what was sent. */
  identical: number;
  cancelled: boolean;
  truncated: boolean;
}

export type CompareEvent =
  { kind: "rows"; rows: CompareRow[] } | ({ kind: "done" } & CompareOutcome);

/** Ids start from the time, so a reloaded page does not reuse one still in use. */
let compareIds = Date.now();

/**
 * Compares two folders without changing either; rows arrive through `onEvent`. `cancel`
 * stops it.
 */
export function startCompare(
  left: string,
  right: string,
  options: { contents: boolean; hidden: boolean },
  onEvent: (event: CompareEvent) => void,
): { done: Promise<void>; cancel: () => void } {
  const id = ++compareIds;
  let running = true;
  const events = new Channel<CompareEvent>();
  events.onmessage = onEvent;
  const done = invoke<void>("compare_dirs", { id, left, right, options, events }).finally(() => {
    running = false;
  });
  const cancel = () => {
    if (running) invoke("compare_cancel", { id }).catch(() => {});
    running = false;
  };
  return { done, cancel };
}

/** The items whose names are taken on the other side, to ask about before copying them. */
export const compareConflicts = (from: string, to: string, items: string[]) =>
  invoke<{ path: string; conflict: Conflict }[]>("compare_conflicts", { from, to, items });

/** Copies these paths below `from` to the same places below `to`, as one job and undo step. */
export const compareCopy = (
  from: string,
  to: string,
  items: string[],
  replace: { path: string; id: string | null }[],
) => invoke<number>("compare_copy", { from, to, items, replace });

/** Which build this is and what it runs on (`about::AppInfo`). */
export interface AppInfo {
  version: string;
  /** The commit the build was made from, or "unknown". */
  commit: string;
  /** The day it was built, `YYYY-MM-DD` in UTC. */
  buildDate: string;
  tauri: string;
  /** The web view that draws the window, if it could be asked. */
  webview: string | null;
  os: string;
  arch: string;
}
export const appInfo = () => invoke<AppInfo>("app_info");

/** Git status of a direct child entry in the open folder. */
export type GitFileStatus = "ignored" | "untracked" | "staged" | "modified" | "conflict";

/** Branch name and per-entry Git statuses for a directory inside a Git repo. */
export interface GitRepoStatus {
  branch: string;
  entries: Record<string, GitFileStatus>;
}

/** Queries Git status asynchronously for `dir`, returning null outside a Git repo. */
export const gitStatus = (dir: string) => invoke<GitRepoStatus | null>("git_status", { dir });

/** Symlink target and permission details for one entry (`fs::EntryDetails`). */
export interface EntryDetails {
  symlinkTarget: string | null;
  broken: boolean;
  readonly: boolean;
  unixMode: number | null;
}

export const inspectEntry = (path: string) => invoke<EntryDetails>("inspect_entry", { path });

export const setEntryPermissions = (
  path: string,
  opts: { readonly?: boolean; unixMode?: number },
) =>
  invoke<EntryDetails>("set_entry_permissions", {
    path,
    readonly: opts.readonly ?? null,
    unixMode: opts.unixMode ?? null,
  });
