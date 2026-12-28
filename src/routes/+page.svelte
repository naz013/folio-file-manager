<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import { getVersion } from "@tauri-apps/api/app";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import {
    copyPaths,
    createFile,
    createFolder,
    ejectDrive,
    openTerminal,
    findConflicts,
    compareConflicts,
    compareCopy,
    tagCreate,
    tagDelete,
    tagRename,
    tagRecolor,
    tagList,
    clipboardMirror,
    clipboardHasFiles,
    historyClear,
    historyRecord,
    historyTop,
    gitStatus,
    type GitRepoStatus,
    type VisitEntry,
    onScanDone,
    scanChildren,
    scanRunning,
    scanCancel,
    scanStart,
    crashSet,
    crashState,
    clipboardTake,
    shelfAdd,
    shelfClear,
    shelfList,
    shelfRemove,
    shelfSetMode,
    type ShelfItem,
    tagFiles,
    SMART_SUPERSEDED,
    smartDelete,
    smartList,
    smartOpen,
    smartSave,
    type SmartCriteria,
    type SmartFolder,
    searchCancel,
    searchDir,
    type SearchQuery,
    tagToggle,
    tagsInDir,
    type Tag,
    homeDir,
    listDir,
    movePaths,
    onDirChanged,
    openPath,
    onCloseBlocked,
    onOpenFolders,
    launchFolders,
    onMenuAction,
    onQueueUpdate,
    openWindow,
    joinPath,
    parentOf,
    pathSegments,
    queueCancel,
    queueDismiss,
    queuePause,
    queueResume,
    renamePath,
    renameMany,
    type RenamePlan,
    sameVolume,
    saveTabs,
    modifierKeys,
    showContextMenu,
    startDrag,
    redoOperation,
    trashPaths,
    undoOperation,
    watchDir,
    windowTabs,
    workspaceDelete,
    workspaceList,
    workspaceRename,
    workspaceResolve,
    workspaceSave,
    workspaceUpdate,
    onWorkspacesChanged,
    type Workspace,
    type WorkspaceLayout,
    type Copied,
    type Choice,
    type Conflict,
    type Entry,
    releasePreview,
    type Job,
    type MadeFile,
    tagsExport,
    tagsImport,
    zipCompress,
    zipExtract,
    type Moved,
    BIN_PATH,
    CLEANUP_PATH,
    PLUGINS_PATH,
    TAGS_PATH,
    SETTINGS_PATH,
    STORAGE_PATH,
    placeOf,
    placeTitle,
  } from "$lib/api/fs";
  import { motionMs, type FlashKind, type NavDirection } from "$lib/animate";
  import { dragScroll, scrollableAxes } from "$lib/autoscroll";
  import { driveSpace, driveSpaceChanged } from "$lib/driveSpace.svelte";
  import { watchWindowFront } from "$lib/windowFront";
  import { formatSize } from "$lib/format";
  import { editableImage, previewKind } from "$lib/preview";
  import { clipboardText, copiedMessage, type CopyKind } from "$lib/copyPath";
  import {
    DEFAULT_SORT,
    formatSort,
    parseSort,
    sizeKey,
    sortEntries,
    type SortKey,
    type SortState,
  } from "$lib/sort";
  import {
    binName,
    forSystem,
    hintFor,
    matchShortcut,
    onWindows,
    SHORTCUTS,
    type ScopeId,
  } from "$lib/shortcuts";

  /** What this system calls its bin. */
  const bin = binName();
  import ConflictDialog from "$lib/components/ConflictDialog.svelte";
  import CompareView from "$lib/components/CompareView.svelte";
  import type { CompareSide } from "$lib/compare";
  import ContextMenu, { type MenuItem } from "$lib/components/ContextMenu.svelte";
  import QuickLook from "$lib/components/QuickLook.svelte";
  import TagsView from "$lib/components/TagsView.svelte";
  import TagStoreWarning from "$lib/components/TagStoreWarning.svelte";
  import PluginsView from "$lib/components/PluginsView.svelte";
  import AboutDialog from "$lib/components/AboutDialog.svelte";
  import ShortcutsDialog from "$lib/components/ShortcutsDialog.svelte";
  import SmartFolderDialog from "$lib/components/SmartFolderDialog.svelte";
  import WorkspaceDialog from "$lib/components/WorkspaceDialog.svelte";
  import TagDialog from "$lib/components/TagDialog.svelte";
  import BulkRenameDialog from "$lib/components/BulkRenameDialog.svelte";
  import EmptyState from "$lib/components/EmptyState.svelte";
  import SearchBar from "$lib/components/SearchBar.svelte";
  import TagChips from "$lib/components/TagChips.svelte";
  import QuickFilters from "$lib/components/QuickFilters.svelte";
  import {
    NO_QUICK_FILTER,
    isQuickActive,
    quickMatcher,
    toggleKind,
    type DateRange,
    type QuickFilter,
  } from "$lib/quickFilter";
  import ChecksumCopy from "$lib/components/ChecksumCopy.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import Inspector from "$lib/components/Inspector.svelte";
  import Palette, { type PaletteItem } from "$lib/components/Palette.svelte";
  import ShelfPanel from "$lib/components/ShelfPanel.svelte";
  import { clearRecent, loadRecent, normPathKey, recordRecent } from "$lib/palette";
  import { TAG_COLORS, tagColor } from "$lib/tags";
  import OpsPill from "$lib/components/OpsPill.svelte";
  import Sidebar from "$lib/components/Sidebar.svelte";
  import WindowControls from "$lib/components/WindowControls.svelte";
  import TabBar from "$lib/components/TabBar.svelte";
  import Toolbar, { type View } from "$lib/components/Toolbar.svelte";
  import { isPinned, pinName, slotOver } from "$lib/favorites";
  import { GROUP_OPTIONS, orderEntriesByGroup, type GroupBy } from "$lib/grouping";
  import { DEFAULT_COL_WIDTHS, type OptionalColumn } from "$lib/listColumns";
  import { SCALE_STOPS, nearestStop } from "$lib/gridScale";
  import { driveForPath, selectionFileBytes } from "$lib/statusBar";
  import { flattenTree } from "$lib/treeList";
  import { matchVimKey } from "$lib/vim";
  import { createSpring } from "$lib/spring";
  import { trashable } from "$lib/trashDrop";
  import { sideFolder, sideTarget } from "$lib/pane";
  import SidePane from "$lib/components/SidePane.svelte";
  import PluginFrame from "$lib/components/PluginFrame.svelte";
  import { actionEvent, actionsFor, groupActions, type ActionHit } from "$lib/plugins";
  import { plugins, reloadPlugins, setPluginNotifier } from "$lib/plugins.svelte";
  import {
    movePinned,
    pinFolders,
    movePinnedTo,
    settings,
    startPath,
    unpinFolder,
    updateSettings,
  } from "$lib/settings.svelte";
  import SettingsView from "$lib/components/SettingsView.svelte";
  import WhatsNewDialog from "$lib/components/WhatsNewDialog.svelte";
  import HelpDialog from "$lib/components/HelpDialog.svelte";
  import OnboardingTour from "$lib/components/OnboardingTour.svelte";
  import ImageToolsDialog from "$lib/components/ImageToolsDialog.svelte";
  import PdfToolsDialog from "$lib/components/PdfToolsDialog.svelte";
  import UpdateBanner from "$lib/components/UpdateBanner.svelte";
  import { checkForUpdate } from "$lib/updates.svelte";
  import { bundledNotes } from "$lib/notes";
  import { shouldShowNotes } from "$lib/whatsnew";
  import CrashPrompt from "$lib/components/CrashPrompt.svelte";
  import StorageView from "$lib/components/StorageView.svelte";
  import CleanupView from "$lib/components/CleanupView.svelte";
  import BinView from "$lib/components/BinView.svelte";
  import {
    PALETTES,
    applyAccent,
    applyPalette,
    applyTheme,
    loadAccent,
    loadPalette,
    loadTheme,
    onAccentChange,
    onPaletteChange,
    onThemeChange,
    setAccent,
    setPalette,
    setTheme,
    type Accent,
    type Palette as ColorPalette,
    type Theme,
  } from "$lib/theme";
  import ColumnView from "$lib/components/ColumnView.svelte";
  import FileView from "$lib/components/FileView.svelte";
  import GalleryView from "$lib/components/GalleryView.svelte";
  import {
    jumpTo,
    measureArrowHold,
    measureJumps,
    measureScroll,
    nextPaint,
    perfConfig,
    perfReport,
    settleTiles,
  } from "$lib/perf";

  let home = $state("");
  let path = $state("");
  // Raw (not deeply proxied): listings are replaced wholesale, and proxying 50k objects is slow.
  let entries = $state.raw<Entry[]>([]);
  /** The folder could not be listed, so the empty tab says that rather than "empty folder". */
  let unreadable = $state(false);
  /** The last search stopped on an error, so an empty list is not "no matches". */
  let searchFailed = $state(false);
  let cleanupStart = $state<"large" | "downloads" | "duplicates" | "partials">("large");
  /** Bumped each time a cleanup list is asked for, so one already open starts over on it. */
  let cleanupRun = $state(0);

  function openCleanup(start: typeof cleanupStart) {
    cleanupStart = start;
    cleanupRun++;
    showScreen(CLEANUP_PATH);
  }
  /** A size scan is running (it is shared by every window). */
  let scanning = $state(false);

  async function startScan() {
    if (noFolder) return notify("Open a folder first", true);
    // Set first: the scan can end before the call returns.
    scanning = true;
    try {
      await scanStart(path, settings.fastScan);
      notify(
        settings.fastScan
          ? "Windows may ask for permission to read the drive's file table"
          : "Scanning folder sizes in the background",
      );
    } catch (e) {
      scanning = false;
      notify(String(e), true);
    }
  }
  /** Asked once, in the first window, until the user has answered. */
  let askCrash = $state(false);
  /** The crash-report question has been looked up, so the tour knows whether to wait for it. */
  let crashKnown = $state(false);
  let theme = $state<Theme>(loadTheme());
  let palette = $state<ColorPalette>(loadPalette());
  let accent = $state<Accent>(loadAccent());

  let back = $state<string[]>([]);
  let forward = $state<string[]>([]);

  /**
   * Tabs of this window. The active tab's live state is the page state above (path,
   * history, selection); inactive tabs keep a plain, non-reactive memory and are
   * re-listed on switch, so only one listing is ever held.
   */
  interface Tab {
    id: number;
    path: string;
    /** Set once the view was changed in this tab; null follows the default. */
    view: View | null;
    /** The sidebar sections this tab has folded away. */
    collapsed: string[];
    /** How this tab orders its list. */
    sort: SortState;
    /** Optional grouping mode for Grid/List views in this tab. */
    group?: GroupBy;
  }
  interface TabMemory {
    back: string[];
    forward: string[];
    selection: string[];
    scrollTop: number;
    /** The gallery's filmstrip scrolls sideways. */
    scrollLeft: number;
  }
  let tabs = $state<Tab[]>([]);
  let active = $state(-1);

  // Each tab remembers its own view; a tab that was never changed follows the default from
  // Settings, which shows at once.
  let view = $derived<View>(tabs[active]?.view ?? settings.defaultView);

  function setView(next: View) {
    if (tabs[active]) tabs[active].view = next;
  }

  let groupBy = $derived<GroupBy>(tabs[active]?.group ?? "none");

  function setGroupBy(next: GroupBy) {
    if (tabs[active]) tabs[active].group = next;
  }

  /** Folds a sidebar section away, or opens it again, in the active tab only. */
  function toggleSection(section: string) {
    const tab = tabs[active];
    if (!tab) return;
    tab.collapsed = tab.collapsed.includes(section)
      ? tab.collapsed.filter((s) => s !== section)
      : [...tab.collapsed, section];
  }
  let nextTabId = 0;
  // Deliberately not reactive: nothing renders from it, and proxying large selections is slow.
  // eslint-disable-next-line svelte/prefer-svelte-reactivity
  const memory = new Map<number, TabMemory>();
  /** Bumped by every navigation. A listing that arrives after a newer one started is dropped. */
  let navGen = 0;
  /** Id of the tab whose listing is on screen; differs from the active tab while it loads. */
  let shownTabId = -1;
  /** Set once restored tabs are loaded, so the empty initial state is never saved. */
  let restored = $state(false);
  const tourOpen = $derived(restored && crashKnown && !askCrash && !settings.onboarded);
  let saveTimer: ReturnType<typeof setTimeout>;

  const asView = (v: string | undefined): View | null =>
    v === "grid" || v === "list" || v === "columns" || v === "gallery" ? v : null;

  const folderName = (p: string) => placeTitle(p) ?? pathSegments(p).at(-1)?.name ?? p;
  let tabPaths = $derived(tabs.map((t) => t.path));
  let tabViews = $derived(tabs.map((t) => t.view ?? ""));
  let tabCollapsed = $derived(tabs.map((t) => t.collapsed.join(",")));
  let tabSorts = $derived(tabs.map((t) => formatSort(t.sort)));
  let tabList = $derived(tabs.map((t, i) => ({ id: t.id, title: folderName(tabPaths[i]) })));

  const selection = new SvelteSet<string>();
  let anchor = $state(-1);
  let cursor = $state(-1);
  let renaming = $state<string | null>(null);

  /** Items marked with Ctrl+X or Ctrl+C, kept until they are pasted or removed. */
  let shelf = $state<ShelfItem[]>([]);
  let shelfOpen = $state(false);
  let cutSet = $derived(new Set(shelf.filter((i) => i.mode === "cut").map((i) => i.path)));
  /** Set while an item pulled out of the shelf panel is being dragged. */
  let shelfDrag: ShelfItem | null = null;

  async function loadShelf() {
    shelf = await shelfList().catch(() => shelf);
  }

  /** Folder under a native drag (from Folio itself or another app). */
  let dropTarget = $state<string | null>(null);
  /** Where a dragged folder would be pinned in the Favorites, as a place in the list. */
  let pinSlot = $state<number | null>(null);
  /** A pinned folder is being dragged to a new place; it must never be moved or copied. */
  let favDrag: string | null = null;

  let toast = $state<{ id: number; text: string; error: boolean; ms: number } | null>(null);
  let toastSeq = 0;
  let toastTimer: ReturnType<typeof setTimeout>;

  /** What the page asks of the list showing the folder, whichever view that is. */
  interface ListApi {
    focusList(): void;
    scrollToIndex(index: number): void;
    scrollToTop(): void;
    scrollElement(): HTMLElement;
    columns(): number;
    /** Only the grid has tiles to size: bigger (1), smaller (-1), usual (0); false if not a grid. */
    zoomGrid?(dir: number): boolean;
    /** Plays a directional slide-fade on folder navigation when supported by the view. */
    animateNav?(direction: NavDirection): void;
  }
  let fileView = $state<ListApi>();

  // ---- Plugins ----

  /** Plugins whose action has been run, so their unseen page exists; made on first use. */
  const pluginsUsed = new SvelteSet<string>();
  const pluginFrames = $state<Record<string, PluginFrame | undefined>>({});
  const runningPlugins = $derived(
    plugins.list.flatMap((p) =>
      p.enabled && p.manifest && pluginsUsed.has(p.id) ? [{ ...p, manifest: p.manifest }] : [],
    ),
  );

  async function runPluginAction(hit: ActionHit, paths: string[]) {
    pluginsUsed.add(hit.plugin.id);
    await tick();
    pluginFrames[hit.plugin.id]?.send(actionEvent(hit.action.id, paths), paths);
  }

  /** Menu entries for the actions of enabled plugins that fit the selection. */
  function pluginItems(): MenuItem[] {
    const picked = selected();
    const hits = actionsFor(
      plugins.list,
      picked.map((e) => ({ path: e.path, name: e.name, isDir: e.isDir })),
    );
    const group = groupActions(hits);
    if (!group) return [];
    // After Folio's own items and a divider, under a heading that says whose they are.
    return [
      "separator",
      {
        group: group.heading,
        entries: group.entries.map((e) => ({
          label: e.title,
          source: e.source,
          run: () =>
            runPluginAction(
              e.hit,
              picked.map((p) => p.path),
            ),
        })),
      },
    ];
  }

  // ---- Second pane ----

  /** Which pane has the keyboard while two are shown. */
  let activePane = $state<"main" | "side">("main");
  let sidePane = $state<SidePane>();
  /** Bumped when something finished that may have changed the second pane's folder. */
  let sideRefresh = $state(0);
  /** A press or focus anywhere but the second pane gives the keyboard back to the first. */
  function leavePane(e: Event) {
    if (!(e.target as Element | null)?.closest?.("[data-pane=side]")) activePane = "main";
  }

  // Hiding the pane (or showing a screen over it) leaves the keyboard with the first.
  $effect(() => {
    if (!showSide) activePane = "main";
  });

  function togglePanes() {
    const on = !settings.dualPane;
    if (on && !settings.secondPath) {
      updateSettings({ dualPane: true, secondPath: place ? startPath(home) : path });
    } else {
      updateSettings({ dualPane: on });
    }
    activePane = "main";
  }

  /** F6: the keyboard goes to the other pane. */
  async function switchPane() {
    if (!showSide) return;
    activePane = activePane === "main" ? "side" : "main";
    await tick();
    if (activePane === "main") fileView?.focusList();
    else document.querySelector<HTMLElement>("[data-pane=side] [role=listbox]")?.focus();
  }

  /** Copies or moves items into the folder of the pane they are not in. */
  async function sendToOther(paths: string[], copy: boolean, fromSide: boolean) {
    if (!showSide || !paths.length) return;
    const dest = fromSide ? path : settings.secondPath;
    if (!dest || (fromSide && noFolder)) {
      notify("Open a folder in the other pane first", true);
      return;
    }
    await dropMany(paths, dest, copy);
  }

  /** Like a drop, but the verb is chosen by the caller instead of by the keys held. */
  async function dropMany(paths: string[], dest: string, copy: boolean) {
    const sources = paths.filter((p) => p !== dest && parentOf(p) !== dest);
    if (!sources.length) return notify("They are in that folder already");
    await transfer(sources, dest, copy);
  }

  async function trashPaneItems(paths: string[]) {
    await run(() => trashPaths(paths));
  }

  function sideMenu(paths: string[], folder: string, e: MouseEvent | { x: number; y: number }) {
    const at = "clientX" in e ? { x: e.clientX, y: e.clientY } : e;
    if ("shiftKey" in e && e.shiftKey) {
      nativeMenu(paths.length ? paths : [folder], true);
      return;
    }
    const one = paths.length === 1 ? paths[0] : null;
    const file = one && sidePane?.selectedEntries().find((e) => e.path === one && !e.isDir);
    menu = {
      ...at,
      items: paths.length
        ? [
            { label: "Open", run: () => one && sidePane?.openItem(one) },
            {
              label: "Copy to the other pane",
              hint: "F5",
              run: () => sendToOther(paths, true, true),
            },
            {
              label: "Move to the other pane",
              hint: "Shift+F5",
              run: () => sendToOther(paths, false, true),
            },
            {
              label: "Copy path",
              hint: hintFor("copyPath"),
              run: () => copyAsText(sidePane?.selectedPaths() ?? paths, "path"),
            },
            ...(file ? [{ label: "Copy SHA-256", run: () => copySha256(file.path) }] : []),
            ...compareItems(sidePane?.selectedEntries() ?? []),
            "separator",
            {
              label: `Move to ${bin}`,
              hint: hintFor("trash"),
              danger: true,
              run: () => trashPaneItems(paths),
            },
            "separator",
            { label: "More options", run: () => nativeMenu(paths) },
          ]
        : [
            ...compareItems([]),
            { label: "Open in terminal", run: () => terminalIn(folder) },
            { label: "More options", run: () => nativeMenu([folder]) },
          ],
    };
  }
  /** The tint a folder takes from its tags; one function, so the lists don't see a new one on every render. */
  const tintFor = (p: string) => tintOf(tagMap[p]);
  let toolbar: Toolbar | undefined = $state();

  /** Ids of the tags the folder is filtered by: an item must have all of them. */
  let tagFilter = $state<number[]>([]);
  /** The quick-filter chips (kind, date, size) and whether their bar is open. */
  let quick = $state<QuickFilter>(NO_QUICK_FILTER);
  let quickOpen = $state(false);
  function resetQuick() {
    quick = NO_QUICK_FILTER;
    quickOpen = false;
  }
  function changeQuick(next: QuickFilter) {
    quick = next;
    selection.clear();
    anchor = cursor = -1;
  }
  /**
   * What the list shows instead of a folder, from many folders at once: the items with a tag,
   * or what a smart folder matches. Null when the list shows a folder.
   */
  type ResultView = { name: string; tag: Tag } | { name: string; smart: SmartFolder };
  let resultView = $state<ResultView | null>(null);
  /** The saved searches, in the sidebar. */
  let smartFolders = $state<SmartFolder[]>([]);
  /** The smart folder dialog: a new folder, or the one being changed. */
  let smartDialog = $state<{ folder: SmartFolder | null } | null>(null);
  /** The items a result view lists, read afresh. */
  const readResult = (view: ResultView) =>
    "smart" in view ? smartOpen(view.smart.id) : tagFiles(view.tag.id);
  /** The search whose matches the list shows instead of the folder's items; null when none. */
  let search = $state<{ running: boolean; found: number; truncated: boolean } | null>(null);
  /** Whether the search bar is open. */
  let searchOpen = $state(false);
  let searchBar: SearchBar | undefined = $state();
  /** What the list's matches were found by, to find them again after a change. */
  let searchQuery: SearchQuery | null = null;
  /** Tells a search's answers from those of an older one. */
  let searchId = 0;
  /** Matches that have arrived but are not in the list yet: the list is updated in steps. */
  let searchPending: Entry[] = [];
  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  const SEARCH_STEP_MS = 100;
  /** The screen the tab shows instead of a folder: the Recycle Bin, Storage, Cleanup or Settings. */
  const place = $derived(placeOf(path));
  const inBin = $derived(place === "bin");

  /** Screens (Storage, Settings...) fill the area, so the second pane waits for a folder. */
  const showSide = $derived(settings.dualPane && !place);
  const sideActive = $derived(showSide && activePane === "side");
  /** Folders and the Recycle Bin have an inspector; the other screens do not. */
  const inspectorAvailable = $derived(!place || inBin);
  /** There is no folder to create in, paste into or open a terminal in. */
  const noFolder = $derived(!!resultView || !!search || place !== null);
  /** The last real folder a tab showed, for Storage to open on. */
  let lastFolder = $state("");
  /** The list's order, set from the column headers; remembered per tab. */
  let sort = $derived<SortState>(tabs[active]?.sort ?? DEFAULT_SORT);
  /** Sizes of the folders shown, from the scan cache; empty where nothing was scanned. */
  let folderSizes = $state<Record<string, number>>({});
  /** Inline-expanded folders in List view and their lazily loaded children. */
  const expanded = new SvelteSet<string>();
  let expandedChildren = $state<Record<string, Entry[]>>({});
  const treeEnabled = $derived(view === "list" && !noFolder && groupBy === "none");

  $effect(() => {
    void path;
    void treeEnabled;
    untrack(() => {
      if (expanded.size > 0 || Object.keys(expandedChildren).length > 0) {
        expanded.clear();
        expandedChildren = {};
      }
    });
  });

  async function toggleExpand(entry: Entry) {
    if (!entry.isDir || !treeEnabled) return;
    if (expanded.has(entry.path)) {
      expanded.delete(entry.path);
      return;
    }
    expanded.add(entry.path);
    if (!expandedChildren[entry.path]) {
      const target = entry.path;
      const loaded = await listDir(target).catch(() => null);
      if (loaded && expanded.has(target)) {
        expandedChildren = { ...expandedChildren, [target]: loaded };
      }
    }
  }

  let quickMatch = $derived(quickMatcher(quick));
  const prepareEntries = (list: readonly Entry[]) =>
    sortEntries(
      list.filter(
        (e) =>
          (settings.showHidden || !e.hidden) &&
          tagFilter.every((id) => tagMap[e.path]?.includes(id)) &&
          quickMatch(e),
      ),
      sort,
      (p) => folderSizes[sizeKey(p)],
      !search,
    );

  let visibleTree = $derived.by(() => {
    const sorted = prepareEntries(entries);
    if (treeEnabled && expanded.size > 0) {
      return flattenTree(sorted, expanded, expandedChildren, prepareEntries);
    }
    const ordered =
      groupBy !== "none" && (view === "grid" || view === "list" || !!resultView || !!search)
        ? orderEntriesByGroup(sorted, groupBy)
        : sorted;
    return {
      entries: ordered,
      depths: {} as Record<string, number>,
      parents: {} as Record<string, string>,
    };
  });

  let visible = $derived(visibleTree.entries);
  let treeDepths = $derived(visibleTree.depths);
  let treeParents = $derived(visibleTree.parents);

  let selectionStats = $derived(selectionFileBytes(visible, selection, cursor));
  let currentDrive = $derived(noFolder ? null : driveForPath(path, driveSpace.drives));

  /** Asynchronous Git status for the open folder (null outside repos or when disabled). */
  let gitInfo = $state<GitRepoStatus | null>(null);
  let gitForPath = "";
  let gitReqId = 0;

  $effect(() => {
    const dir = noFolder || !settings.showGitStatus ? null : path;
    // Re-query when the folder's listing refreshes after watcher or file operations.
    void entries;
    if (!dir) {
      gitInfo = null;
      gitForPath = "";
      return;
    }
    if (gitForPath !== dir) {
      gitInfo = null;
      gitForPath = dir;
    }
    const req = ++gitReqId;
    const timer = setTimeout(() => {
      gitStatus(dir)
        .then((res) => {
          if (req === gitReqId) gitInfo = res;
        })
        .catch(() => {
          if (req === gitReqId) gitInfo = null;
        });
    }, 100);
    return () => {
      clearTimeout(timer);
      if (req === gitReqId) gitReqId++;
    };
  });

  /** A rubber band over the empty space selects these items. */
  function bandSelect(paths: string[]) {
    selection.clear();
    for (const p of paths) selection.add(p);
    cursor = anchor = paths.length ? visible.findIndex((e) => e.path === paths.at(-1)) : -1;
  }

  /** Clicking a header sorts by it; clicking it again reverses the order. */
  function sortBy(key: SortKey) {
    const tab = tabs[active];
    if (!tab) return;
    keepCursor(() => {
      tab.sort = {
        key,
        desc: tab.sort.key === key ? !tab.sort.desc : key === "modified" || key === "size",
      };
    });
  }

  /** Sets an explicit sort key and direction, keeping the cursor on the same item. */
  function setSort(key: SortKey, desc: boolean) {
    const tab = tabs[active];
    if (!tab) return;
    keepCursor(() => {
      tab.sort = { key, desc };
    });
  }

  /** Runs a change that may re-order the list, then puts the cursor and anchor back on their items. */
  function keepCursor(change: () => void) {
    const at = visible[cursor]?.path;
    const from = visible[anchor]?.path;
    change();
    if (at !== undefined) cursor = visible.findIndex((e) => e.path === at);
    if (from !== undefined) anchor = visible.findIndex((e) => e.path === from);
  }

  /** Reads the sizes of the folders in `dir` from the cache, without holding up the listing. */
  async function loadFolderSizes(dir: string) {
    const sizes = await scanChildren(dir).catch(() => []);
    // A tag's items come from many folders, so there is nothing to read for them.
    if (dir !== path || resultView || search) return;
    keepCursor(() => {
      folderSizes = Object.fromEntries(sizes.map((s) => [sizeKey(s.path), s.bytes]));
    });
  }

  const flashed = new SvelteMap<string, FlashKind>();
  const flashTimers: Record<string, ReturnType<typeof setTimeout>> = {};

  /** Briefly highlights `paths` in the file view to confirm a user action. */
  function flashPaths(paths: string[], kind: FlashKind = "accent") {
    if (!paths.length) return;
    const ms = motionMs(kind === "accent" ? "--duration-flash" : "--duration-base");
    if (!ms) return;
    for (const p of paths) {
      flashed.set(p, kind);
      const prev = flashTimers[p];
      if (prev) clearTimeout(prev);
      flashTimers[p] = setTimeout(() => {
        delete flashTimers[p];
        flashed.delete(p);
      }, ms + 40);
    }
  }

  function notify(text: string, error = false) {
    // A long error stays long enough to be read.
    const ms = error ? Math.max(5000, text.length * 60) : 2500;
    toast = { id: ++toastSeq, text, error, ms };
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = null), ms);
  }

  const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

  /** Ends a search in progress and drops its answers; the list is the caller's to reload. */
  function stopSearch() {
    if (search?.running) searchCancel(searchId).catch(() => {});
    searchId++;
    search = null;
    clearTimeout(searchTimer);
    searchTimer = undefined;
    searchPending = [];
  }

  /** Puts the matches that have arrived into the list. */
  function showFound() {
    clearTimeout(searchTimer);
    searchTimer = undefined;
    if (!searchPending.length) return;
    entries = entries.concat(searchPending);
    searchPending = [];
    if (search) search = { ...search, found: entries.length };
  }

  /**
   * Reloads the current folder, keeping the selection for paths that still exist. `quiet`: a
   * check made on a timer, which says nothing if it fails.
   */
  async function refresh(select?: string[], quiet = false): Promise<boolean> {
    if (search) {
      // The matches are not the folder's items: they are found again, unless the search
      // is still going and will find the change by itself.
      if (!search.running && searchQuery) runSearch(searchQuery);
      return true;
    }
    if (place) return true;
    const gen = navGen;
    let list: Entry[];
    let tags: Record<string, number[]>;
    try {
      if (resultView) {
        ({ entries: list, tags } = await readResult(resultView));
      } else {
        [list, tags] = await Promise.all([listDir(path), fetchTagMap(path)]);
      }
    } catch (e) {
      // A newer look at the same smart folder took over: it will show its own answer.
      if (String(e) === SMART_SUPERSEDED) return true;
      if (quiet) quietError = String(e);
      else notify(String(e), true);
      return false;
    }
    if (gen !== navGen) return true; // the tab switched or navigated meanwhile
    // A check on a timer that finds nothing new leaves the list alone: no redraw, nothing lost.
    if (quiet && sameListing(list, tags)) return true;
    const at = visible[cursor]?.path;
    entries = list;
    tagMap = tags;
    // Only what is shown can stay selected.
    const existing = new Set(visible.map((e) => e.path));
    const keep = (select ?? [...selection]).filter((p) => existing.has(p));
    selection.clear();
    keep.forEach((p) => selection.add(p));
    if (keep.length) cursor = visible.findIndex((e) => e.path === keep[keep.length - 1]);
    else cursor = at === undefined ? -1 : visible.findIndex((e) => e.path === at);
    anchor = cursor;
    return true;
  }

  /** Why the last check on a timer failed, for the note when it keeps failing. */
  let quietError = "";

  /** Whether `list` and `tags` are what the list shows already. */
  function sameListing(list: Entry[], tags: Record<string, number[]>): boolean {
    return (
      list.length === entries.length &&
      list.every((e, i) => {
        const shown = entries[i];
        return (
          e.path === shown.path &&
          e.isDir === shown.isDir &&
          e.size === shown.size &&
          e.modified === shown.modified
        );
      }) &&
      JSON.stringify(tags) === JSON.stringify(tagMap)
    );
  }

  /** Shows `target` in the active tab. Resolves to false on error, null if a newer navigation took over. */
  async function load(target: string, quiet = false): Promise<boolean | null> {
    const gen = ++navGen;
    // Counts on the Tags screen are as of when it is shown.
    if (target === TAGS_PATH) loadTagDefs();
    stopSearch();
    // Looking at the same folder again (leaving a search) keeps the bar.
    if (target !== path) searchOpen = false;
    if (placeOf(target)) {
      entries = [];
      unreadable = false;
      path = target;
      resultView = null;
      tagFilter = [];
      resetQuick();
      tagMap = {};
      if (tabs[active]) {
        tabs[active].path = target;
        shownTabId = tabs[active].id;
      }
      selection.clear();
      anchor = cursor = -1;
      renaming = null;
      return true;
    }
    let list: Entry[];
    let tags: Record<string, number[]>;
    try {
      [list, tags] = await Promise.all([listDir(target), fetchTagMap(target)]);
    } catch (e) {
      if (gen !== navGen) return null;
      if (!quiet) notify(String(e), true);
      return false;
    }
    if (gen !== navGen) return null;
    entries = list;
    unreadable = false;
    path = target;
    resultView = null;
    tagFilter = [];
    resetQuick();
    tagMap = tags;
    recordRecent(target);
    bumpVisitHistory(target);
    historyRecord(target).catch(() => {});
    lastFolder = target;
    if (tabs[active]) {
      tabs[active].path = target;
      shownTabId = tabs[active].id;
    }
    selection.clear();
    anchor = cursor = -1;
    renaming = null;
    fileView?.scrollToTop();
    loadFolderSizes(target);
    watchDir(target).catch((e) => console.warn("watch failed", e));
    return true;
  }

  /** Opens `target`; resolves to whether it is now shown (null: a newer navigation won). */
  async function navigate(target: string, quiet = false): Promise<boolean | null> {
    if (target === path && !resultView && !search) return true;
    const from = path;
    const ok = await load(target, quiet);
    if (ok) {
      if (from) back.push(from);
      forward = [];
      if (from && !placeOf(target)) {
        const dir: NavDirection = isInside(target, from)
          ? "forward"
          : isInside(from, target)
            ? "back"
            : "none";
        fileView?.animateNav?.(dir);
      }
    }
    return ok;
  }

  async function goBack() {
    // A tag view or a search is not a step in the history: back leaves it, for the folder it came from.
    if (resultView || search) {
      searchOpen = false;
      await load(path);
      fileView?.animateNav?.("back");
      return;
    }
    const prev = back.pop();
    if (!prev) return;
    const from = path;
    const ok = await load(prev);
    if (ok) {
      forward.push(from);
      if (!placeOf(prev)) fileView?.animateNav?.("back");
    } else if (ok === false) back.push(prev);
  }

  async function goForward() {
    const next = forward.pop();
    if (!next) return;
    const from = path;
    const ok = await load(next);
    if (ok) {
      back.push(from);
      if (!placeOf(next)) fileView?.animateNav?.("forward");
    } else if (ok === false) forward.push(next);
  }

  // ---- Tabs ----

  const newTab = (
    p: string,
    view: View | null = null,
    collapsed: string[] = [],
    sort: SortState = { ...DEFAULT_SORT },
  ): Tab => ({
    id: nextTabId++,
    path: p,
    view,
    collapsed,
    sort,
  });

  /** Remembers the live page state of the active tab before another tab takes over. */
  function snapshot() {
    const t = tabs[active];
    if (!t) return;
    // Switched away before this tab's listing arrived: the selection and scroll on
    // screen belong to the previous tab, so keep what this tab remembered.
    const live = t.id === shownTabId;
    const prev = memory.get(t.id);
    memory.set(t.id, {
      back: [...back],
      forward: [...forward],
      selection: live ? [...selection] : (prev?.selection ?? []),
      scrollTop: live ? (fileView?.scrollElement().scrollTop ?? 0) : (prev?.scrollTop ?? 0),
      scrollLeft: live ? (fileView?.scrollElement().scrollLeft ?? 0) : (prev?.scrollLeft ?? 0),
    });
  }

  async function activate(index: number) {
    if (index === active || !tabs[index]) return;
    snapshot();
    active = index;
    const t = tabs[index];
    const m = memory.get(t.id);
    back = m ? [...m.back] : [];
    forward = m ? [...m.forward] : [];
    // A restored folder may be gone; fall back to home rather than an empty tab.
    let ok = await load(t.path);
    if (ok === false && t.path !== home) ok = await load(home);
    if (ok === null) return; // a newer navigation took over
    if (!ok) {
      // Nothing could be listed: show an empty tab, not the previous tab's files.
      entries = [];
      unreadable = true;
      path = t.path;
      selection.clear();
    }
    if (!m) return;
    const gen = navGen;
    await tick();
    if (gen !== navGen) return;
    if (fileView) {
      const el = fileView.scrollElement();
      if (m.scrollTop) el.scrollTop = m.scrollTop;
      if (m.scrollLeft) el.scrollLeft = m.scrollLeft;
    }
    if (!m.selection.length && !m.scrollLeft) return;
    // Restore the selection after the folder has painted; on a huge selection it is the slow part.
    await nextPaint();
    if (gen !== navGen) return;
    // A filmstrip that was just mounted places itself at the start once it has a width, which
    // undoes the position set above: set it again, now that it has.
    if (m.scrollLeft && fileView) fileView.scrollElement().scrollLeft = m.scrollLeft;
    if (!m.selection.length) return;
    const existing = new Set(entries.map((e) => e.path));
    const keep = m.selection.filter((p) => existing.has(p));
    keep.forEach((p) => selection.add(p));
    cursor = anchor = keep.length ? visible.findIndex((e) => e.path === keep[keep.length - 1]) : -1;
    // The cursor tile is in view, at least.
    if (m.scrollLeft && cursor >= 0) fileView?.scrollToIndex(cursor);
  }

  /** Closed tabs in this window, newest last (for Ctrl+Shift+T / "Reopen closed tab"). */
  const closedTabs: {
    path: string;
    view: View | null;
    collapsed: string[];
    sort: SortState;
    group?: GroupBy;
  }[] = [];
  const CLOSED_TAB_LIMIT = 20;
  /** Drive or folder to inspect when opening Storage breakdown from a drive context menu. */
  let storageStart = $state("");
  let storageRun = $state(0);
  /** True when "Empty Recycle Bin…" is chosen from the sidebar context menu. */
  let emptyBinAsk = $state(false);
  /** Tag id to open in inline rename mode when navigating to TagsView from the sidebar menu. */
  let editTagId = $state<number | null>(null);

  /** Opens `target` in a new tab right after the active one. */
  function openTab(target: string, background = false) {
    tabs.splice(active + 1, 0, newTab(target));
    if (!background) activate(active + 1);
  }

  /** Duplicates the tab at `index` right beside it, keeping its path, view, and sort. */
  function duplicateTab(index: number) {
    const src = tabs[index];
    if (!src) return;
    const copy = newTab(src.path);
    copy.view = src.view;
    copy.collapsed = [...src.collapsed];
    copy.sort = { ...src.sort };
    copy.group = src.group;
    tabs.splice(index + 1, 0, copy);
    if (index < active) active++;
    activate(index + 1);
  }

  /** Reopens the most recently closed tab in this window. */
  function reopenTab() {
    const last = closedTabs.pop();
    if (!last) return;
    const restored = newTab(last.path);
    restored.view = last.view;
    restored.collapsed = [...last.collapsed];
    restored.sort = { ...last.sort };
    restored.group = last.group;
    tabs.splice(active + 1, 0, restored);
    activate(active + 1);
  }

  /** Closes every tab except the one at `keep`. */
  async function closeOtherTabs(keep: number) {
    if (tabs.length <= 1 || !tabs[keep]) return;
    const keepId = tabs[keep].id;
    const activeId = tabs[active]?.id;
    for (let i = tabs.length - 1; i >= 0; i--) {
      if (tabs[i].id !== keepId) {
        const [closed] = tabs.splice(i, 1);
        recordClosed(closed);
        memory.delete(closed.id);
      }
    }
    if (activeId === keepId) {
      active = 0;
    } else {
      active = -1;
      await activate(0);
    }
  }

  /** Closes all tabs to the right of `index`. */
  async function closeTabsToRight(index: number) {
    if (index < 0 || index >= tabs.length - 1) return;
    const activeRemoved = active > index;
    for (let i = tabs.length - 1; i > index; i--) {
      const [closed] = tabs.splice(i, 1);
      recordClosed(closed);
      memory.delete(closed.id);
    }
    if (activeRemoved) {
      active = -1;
      await activate(index);
    }
  }

  function recordClosed(tab: Tab) {
    closedTabs.push({
      path: tab.path,
      view: tab.view,
      collapsed: [...tab.collapsed],
      sort: { ...tab.sort },
      group: tab.group,
    });
    if (closedTabs.length > CLOSED_TAB_LIMIT) closedTabs.shift();
  }

  /** Storage, Cleanup or Settings: in a tab of its own, or the one that already shows it. */
  function showScreen(target: string) {
    const open = tabs.findIndex((t) => t.path === target);
    if (open >= 0) activate(open);
    else openTab(target);
  }

  async function closeTab(index: number) {
    if (tabs.length === 1) {
      await closeWindow();
      return;
    }
    const [closed] = tabs.splice(index, 1);
    recordClosed(closed);
    memory.delete(closed.id);
    if (index < active) active--;
    else if (index === active) {
      active = -1; // the closed tab's state must not be snapshotted into its neighbour
      await activate(Math.min(index, tabs.length - 1));
    }
  }

  function moveTab(from: number, to: number) {
    const activeId = tabs[active]?.id;
    const [t] = tabs.splice(from, 1);
    tabs.splice(to, 0, t);
    active = tabs.findIndex((x) => x.id === activeId);
  }

  async function detachTab(index: number, x: number, y: number) {
    if (tabs.length === 1) return;
    const { id, path: target } = tabs[index];
    try {
      await openWindow(
        {
          tabs: [target],
          active: 0,
          views: [tabs[index].view ?? ""],
          collapsed: [tabs[index].collapsed.join(",")],
          sorts: [formatSort(tabs[index].sort)],
        },
        x,
        y,
      );
    } catch (e) {
      notify(String(e), true);
      return;
    }
    // Tabs may have changed while the window opened; close the detached one by id.
    const now = tabs.findIndex((t) => t.id === id);
    if (now >= 0) await closeTab(now);
  }

  function cycleTab(delta: number) {
    if (tabs.length > 1) activate((active + delta + tabs.length) % tabs.length);
  }

  function persistTabs(
    paths = tabPaths,
    index = active,
    views = tabViews,
    collapsed = tabCollapsed,
    sorts = tabSorts,
  ) {
    clearTimeout(saveTimer);
    return saveTabs(paths, Math.max(index, 0), views, collapsed, sorts).catch((e) =>
      console.warn("saving tabs failed", e),
    );
  }

  /** Closing goes through the onCloseRequested handler in onMount, which saves first. */
  const closeWindow = () => getCurrentWindow().close();

  // Windows open without a title bar; the setting gives the system's back.
  $effect(() => {
    void getCurrentWindow().setDecorations(settings.nativeFrame);
  });

  // Save the tab list shortly after it settles.
  $effect(() => {
    if (!restored) return;
    const paths = tabPaths;
    const index = active;
    const views = tabViews;
    const collapsed = tabCollapsed;
    const sorts = tabSorts;
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => persistTabs(paths, index, views, collapsed, sorts), 300);
  });

  /** Open `dir` and put the selection on `item` in it, or on its first item if there is none. */
  async function goSelect(dir: string, item: string | null) {
    const ok = await navigate(dir);
    if (!ok) return;
    const at =
      item === null ? (visible.length ? 0 : -1) : visible.findIndex((e) => e.path === item);
    selectOnly(at);
    if (at >= 0) fileView?.scrollToIndex(at);
    fileView?.focusList();
  }

  const isTagsFile = (e: Entry) => !e.isDir && e.name.toLowerCase().endsWith(".json");

  /** Adds the tags in a tags file to the ones here. */
  async function importTags(file: Entry) {
    const done = await run(() => tagsImport(file.path));
    if (!done) return;
    await loadTagDefs();
    await refresh();
    const missing = done.missing ? `, ${plural(done.missing, "file")} not found here` : "";
    notify(
      `Tags added: ${plural(done.filesTagged, "file")} tagged, ${plural(done.tagsCreated, "new tag")}${missing}`,
      done.missing > 0,
    );
  }

  /** Saves all tags to a tags file in the open folder. */
  async function exportTags() {
    if (noFolder) return;
    const done = await run(() => tagsExport(path));
    if (!done) return;
    notify(
      `Saved ${done.path.split(/[\\/]/).pop()}: ${plural(done.tags, "tag")}, ${plural(done.files, "tagged file")}${done.leftOut ? `. ${plural(done.leftOut, "tagged file")} could not be found and ${done.leftOut === 1 ? "was" : "were"} left out` : ""}`,
      done.leftOut > 0,
    );
    await refresh([done.path]);
  }

  const ARCHIVE_ENDINGS = [".zip", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".7z"];
  /** An archive Folio can unpack: zip, tar (plain, gzip or xz) or 7z. */
  const isArchive = (e: Entry) =>
    !e.isDir && ARCHIVE_ENDINGS.some((ending) => e.name.toLowerCase().endsWith(ending));

  /** Packs the selection into a zip next to it, in the background. */
  async function compressSelection() {
    const picked = selected();
    if (picked.length && !noFolder) await run(() => zipCompress(picked.map((e) => e.path)));
  }

  /** Unpacks each selected archive into a folder of its own, in the background. */
  async function extractSelection() {
    for (const archive of selected().filter(isArchive)) await run(() => zipExtract(archive.path));
  }

  function open(entry: Entry) {
    if (entry.isDir) navigate(entry.path);
    else openPath(entry.path).catch((e) => notify(String(e), true));
  }

  // ---- Selection ----

  function selectOnly(index: number) {
    selection.clear();
    if (index >= 0) selection.add(visible[index].path);
    anchor = cursor = index;
  }

  function selectRange(from: number, to: number) {
    selection.clear();
    const [a, b] = from < to ? [from, to] : [to, from];
    for (let i = Math.max(a, 0); i <= b; i++) selection.add(visible[i].path);
  }

  function itemClick(index: number, e: MouseEvent) {
    const p = visible[index].path;
    fileView?.focusList();
    if (e.shiftKey && anchor >= 0) {
      selectRange(anchor, index);
      cursor = index;
    } else if (e.ctrlKey || e.metaKey) {
      if (selection.has(p)) selection.delete(p);
      else selection.add(p);
      anchor = cursor = index;
    } else {
      selectOnly(index);
    }
  }

  function moveCursor(delta: number, extend: boolean) {
    if (!visible.length) return;
    const next = cursor < 0 ? 0 : Math.min(visible.length - 1, Math.max(0, cursor + delta));
    if (extend && anchor >= 0) selectRange(anchor, next);
    else {
      selection.clear();
      selection.add(visible[next].path);
      anchor = next;
    }
    cursor = next;
    fileView?.scrollToIndex(next);
    fileView?.focusList();
  }

  // ---- Operations ----

  const selected = () => visible.filter((e) => selection.has(e.path));

  async function run<T>(op: () => Promise<T>, done?: (r: T) => string): Promise<T | undefined> {
    try {
      const r = await op();
      if (done) notify(done(r));
      return r;
    } catch (e) {
      notify(String(e), true);
    }
  }

  /** Ctrl+Z / Ctrl+Y: reverse or repeat the latest file operation. */
  async function stepHistory(redo: boolean) {
    const before = new Set(entries.map((e) => e.path));
    const name = await run(redo ? redoOperation : undoOperation);
    if (name !== undefined) notify(`${redo ? "Redid" : "Undid"}: ${name}`);
    // Partly done, too: what was reversed shows even when something couldn't be.
    await refresh([]);
    const appeared = entries.filter((e) => !before.has(e.path)).map((e) => e.path);
    if (appeared.length) flashPaths(appeared);
  }

  async function trashSelected() {
    const items = selected();
    if (!items.length) return;
    // Runs in the background; `onJobUpdate` reports and refreshes when it is done.
    await run(() => trashPaths(items.map((e) => e.path)));
  }

  async function newFolder() {
    if (noFolder) return notify("Open a folder first", true);
    const created = await run(() => createFolder(path, "New folder"));
    if (created) {
      await refresh([created]);
      flashPaths([created]);
      renaming = created;
    }
  }

  /** Makes an empty file with `name` in the folder shown and opens its name for editing. */
  async function newFile(name = "New file.txt") {
    if (noFolder) return notify("Open a folder first", true);
    const created = await run(() => createFile(path, name));
    if (created) {
      await refresh([created]);
      flashPaths([created]);
      renaming = created;
    }
  }

  async function terminalIn(dir: string) {
    await run(() => openTerminal(dir));
  }

  async function commitRename(entry: Entry, name: string) {
    if (renaming !== entry.path) return;
    renaming = null;
    const trimmed = name.trim();
    if (!trimmed || trimmed === entry.name) return;
    const renamed = await run(() => renamePath(entry.path, trimmed));
    if (renamed) {
      await refresh([renamed]);
      flashPaths([renamed]);
    }
  }

  /** What a transfer did: whether the user cancelled, and which items were queued. */
  type Transferred = { cancelled: boolean; started: string[] };

  async function transfer(paths: string[], dest: string, copy: boolean): Promise<Transferred> {
    return transferBatch([{ paths, copy }], dest);
  }

  /**
   * Copies and moves several sets of items into `dest` after one round of questions about
   * name clashes, so a cancel stops all of them.
   */
  async function transferBatch(
    groups: { paths: string[]; copy: boolean }[],
    dest: string,
  ): Promise<Transferred> {
    const cancelled = { cancelled: true, started: [] };
    // One question at a time.
    if (asking) return cancelled;
    const everything = groups.flatMap((g) => g.paths);
    const conflicts = await run(() => findConflicts(everything, dest));
    if (!conflicts) return cancelled;
    let choices: Record<string, Choice> = {};
    if (conflicts.length) {
      const asked = await askAboutConflicts(
        conflicts,
        groups.every((g) => g.copy) ? "copy" : "move",
      );
      if (!asked) return cancelled;
      choices = asked;
    }
    const started: string[] = [];
    for (const { paths, copy } of groups) {
      const sources = paths.filter((p) => choices[p] !== "skip");
      if (!sources.length) continue;
      const replace = sources.filter((p) => choices[p] === "replace");
      const replaceIds = replace.map(
        (p) => conflicts.find((c) => c.source === p)?.existingId ?? null,
      );
      const id = await run(() =>
        copy
          ? copyPaths(sources, dest, replace, replaceIds)
          : movePaths(sources, dest, replace, replaceIds),
      );
      if (id !== undefined) started.push(...sources);
    }
    return { cancelled: false, started };
  }

  // ---- Name conflicts ----

  /** The conflict being asked about, and how many are still to come. */
  let asking = $state<{ conflict: Conflict; remaining: number; verb: "copy" | "move" } | null>(
    null,
  );
  let answer: ((choice: Choice | "cancel", all: boolean) => void) | null = null;

  /** Asks about each conflict in turn; "do this for all" settles the rest. Null if cancelled. */
  async function askAboutConflicts(
    conflicts: Conflict[],
    verb: "copy" | "move",
  ): Promise<Record<string, Choice> | null> {
    const choices: Record<string, Choice> = {};
    for (let i = 0; i < conflicts.length; i++) {
      const conflict = conflicts[i];
      asking = { conflict, remaining: conflicts.length - i - 1, verb };
      const [choice, all] = await new Promise<[Choice | "cancel", boolean]>((resolve) => {
        answer = (c, a) => resolve([c, a]);
      });
      asking = null;
      if (choice === "cancel") return null;
      // Replace only where it is allowed; the rest keep both.
      const pick = (c: Conflict): Choice =>
        choice === "replace" && !c.canReplace ? "both" : choice;
      choices[conflict.source] = pick(conflict);
      if (all) {
        for (const rest of conflicts.slice(i + 1)) choices[rest.source] = pick(rest);
        break;
      }
    }
    return choices;
  }

  // ---- Comparing folders ----

  /** The two folders being compared; null when the comparison is closed. */
  let comparing = $state<{ left: string; right: string } | null>(null);

  /** The two folders of a selection, to compare them; null for any other selection. */
  const folderPair = (picked: Entry[]) =>
    picked.length === 2 && picked.every((e) => e.isDir)
      ? { left: picked[0].path, right: picked[1].path }
      : null;

  /** The folders of the two panes; null unless both show one. */
  const panePair = () =>
    showSide && !noFolder && settings.secondPath
      ? { left: path, right: settings.secondPath }
      : null;

  /** Menu entries that start a comparison, for whichever pairs there are. */
  function compareItems(picked: Entry[]): MenuItem[] {
    const pair = inBin ? null : folderPair(picked);
    const panes = picked.length ? null : panePair();
    return [
      ...(pair
        ? [{ label: "Compare folders", icon: "compare" as const, run: () => (comparing = pair) }]
        : []),
      ...(panes
        ? [
            {
              label: "Compare the two panes",
              icon: "compare" as const,
              run: () => (comparing = panes),
            },
          ]
        : []),
    ];
  }

  /**
   * Copies what the comparison found missing or newer: first the questions about names
   * already taken, then one job in the queue.
   */
  async function copyAcross(fromSide: CompareSide, items: string[]) {
    const session = comparing;
    if (!session || asking) return;
    const { left, right } = session;
    const [from, to] = fromSide === "left" ? [left, right] : [right, left];
    const clashes = await run(() => compareConflicts(from, to, items));
    // Closed while the names were being checked: nothing more is asked or copied.
    if (!clashes || comparing !== session) return;
    let choices: Record<string, Choice> = {};
    if (clashes.length) {
      const asked = await askAboutConflicts(
        clashes.map((c) => c.conflict),
        "copy",
      );
      if (!asked || comparing !== session) return;
      choices = asked;
    }
    const skipped = new Set(
      clashes.filter((c) => choices[c.conflict.source] === "skip").map((c) => c.path),
    );
    const wanted = items.filter((item) => !skipped.has(item));
    if (!wanted.length) return;
    const replace = clashes
      .filter((c) => choices[c.conflict.source] === "replace")
      .map((c) => ({ path: c.conflict.source, id: c.conflict.existingId }));
    const id = await run(() => compareCopy(from, to, wanted, replace));
    if (id !== undefined) comparing = null;
  }

  // ---- Operations queue ----

  let jobs = $state<Job[]>([]);
  /** Jobs whose end has been reported, so each is reported once. */
  const reported = new SvelteSet<number>();

  function onJobUpdate(job: Job) {
    const at = jobs.findIndex((j) => j.id === job.id);
    if (at < 0) jobs.push(job);
    else jobs[at] = job;
    if (reported.has(job.id)) return;
    if (job.state === "done" || job.state === "failed" || job.state === "cancelled") {
      sideRefresh++;
      driveSpaceChanged();
    }
    if (job.state === "done") {
      reported.add(job.id);
      reportDone(job);
    } else if (job.state === "failed" || job.state === "cancelled") {
      reported.add(job.id);
      notify(job.error ?? "Failed", job.state === "failed");
      // What was done before it stopped shows too.
      refresh([]);
    }
  }

  /** Dismissed by the user, or by itself once it has been seen. */
  function dismissJob(id: number) {
    jobs = jobs.filter((j) => j.id !== id);
    queueDismiss(id).catch(() => {});
  }

  function reportDone(job: Job) {
    if (job.kind === "trash") {
      const { count, leftAlone, unconfirmed, noRoom, noRoomWhy, noBin } = (job.result as {
        count: number;
        leftAlone: number;
        unconfirmed?: number;
        noRoom?: number;
        noRoomWhy?: string | null;
        noBin?: number;
      } | null) ?? { count: 0, leftAlone: 0 };
      const note = leftAlone
        ? ` ${plural(leftAlone, "item")} changed before it could be deleted and was left alone.`
        : "";
      const full = noRoom
        ? ` ${plural(noRoom, "item")} did not fit in the ${bin} and ${noRoom === 1 ? "was" : "were"} left alone${noRoomWhy ? `. ${noRoomWhy}` : ": too big for the room it has, or its size could not be read."}`
        : "";
      // Never deleted for good in its place: Folio leaves alone what is on a drive with no
      // Recycle Bin (network, removable, or set to delete at once), and what is in one already.
      const nobin = noBin
        ? ` ${plural(noBin, "item")} ${noBin === 1 ? "was" : "were"} left alone: not on a drive with a ${bin}, or already in one. Folio does not delete items on such a drive for good.`
        : "";
      if (unconfirmed) {
        // Never say "moved" for what may be gone for good; keep the row so it is read.
        notify(
          `${plural(unconfirmed, "item")} left without a ${bin} entry and may have been deleted permanently (the bin may be turned off or full).${count ? ` ${plural(count, "item")} moved to the ${bin}.` : ""}${note}${full}${nobin}`,
          true,
        );
        refresh([]);
        return;
      }
      notify(
        `${count ? `Moved ${plural(count, "item")} to ${bin}.` : `Nothing was moved to the ${bin}.`}${note}${full}${nobin}`,
        leftAlone > 0 || !!noRoom || !!noBin,
      );
      // Finished and quiet: no need to keep the row around.
      if (!leftAlone && !noRoom && !noBin) dismissJob(job.id);
      refresh([]);
      return;
    }
    if (job.kind === "edit") {
      const made = job.result as MadeFile | null;
      if (!made) return;
      const name = made.path.split(/[\\/]/).pop() ?? made.path;
      if (made.note) {
        notify(made.note, true);
        refresh([]);
        return;
      }
      const smaller = made.before - made.after;
      notify(
        made.message ??
          (made.compressed && smaller > 0
            ? `Saved ${name}: ${formatSize(smaller)} smaller (${Math.round((smaller / made.before) * 100)}%)`
            : `Saved ${name}`),
      );
      dismissJob(job.id);
      const inHere = parentOf(made.path) === path;
      refresh(inHere ? [made.path] : []).then(() => {
        if (inHere) flashPaths([made.path]);
      });
      return;
    }
    const result = job.result as Copied | Moved | null;
    if (!result) return;
    const copy = job.kind === "copy";
    const dest = result.dest;
    const created = result.paths;
    const verb = copy ? "Copied" : "Moved";
    const done = created.length ? `${verb} ${plural(created.length, "item")}. ` : "";
    // Shown in the error style so it's noticed; nothing is lost either way.
    const notes: string[] = [];
    if ("skipped" in result && result.skipped.length) {
      notes.push(`Skipped ${plural(result.skipped.length, "link")}: links can't be copied yet.`);
    }
    if ("leftBehind" in result && result.leftBehind.length) {
      const n = result.leftBehind.length;
      notes.push(
        `${plural(n, "item")} stayed in the original folder: changed during the move, in use, or a link.`,
      );
    }
    if (result.notRepointed.length) {
      const n = result.notRepointed.length;
      notes.push(
        `${plural(n, "link")} in the ${copy ? "copy" : "moved folder"} couldn't be pointed at its new place and may not work or may be missing.`,
      );
    }
    if (notes.length) {
      notify(`${done}${notes.join(" ")}`, true);
    } else {
      notify(`${verb} ${plural(created.length, "item")}`);
      dismissJob(job.id);
    }
    refresh(dest === path ? created : []).then(() => {
      if (dest === path && created.length) flashPaths(created);
      else if (entries.some((e) => e.path === dest)) flashPaths([dest]);
    });
  }

  /** Pastes the shelf into the folder shown: what was cut moves, what was copied is copied. */
  async function paste() {
    // Files cut or copied in Explorer since the last look arrive as a group on the shelf.
    const outside = await clipboardTake().catch(() => null);
    if (outside) await run(() => shelfAdd(outside[0], outside[1] ? "cut" : "copy"));
    // Another window may have used the shelf since it was last read.
    await loadShelf();
    await pasteItems(shelf);
  }

  /** Whether `inner` is `outer` or lies inside it. */
  function isInside(inner: string, outer: string): boolean {
    const norm = (p: string) => p.replace(/[\\/]+$/, "").toLowerCase();
    const [i, o] = [norm(inner), norm(outer)];
    return i === o || i.startsWith(o + "\\") || i.startsWith(o + "/");
  }

  /**
   * Pastes `items` from the shelf into the folder shown, and takes off the shelf what was
   * queued. An item that can't be pasted here stays on it.
   */
  async function pasteItems(items: ShelfItem[]) {
    if (noFolder) return notify("Open a folder first", true);
    const dest = path;
    const ready = items.filter((i) => i.exists);
    if (!ready.length) return notify("Nothing on the shelf can be pasted", true);
    // A folder can't go into itself, and what is inside another shelved item travels with it.
    const usable = ready.filter(
      (i) =>
        !(i.isDir && isInside(dest, i.path)) &&
        !ready.some((o) => o !== i && o.isDir && isInside(i.path, o.path)),
    );
    if (usable.length < ready.length) {
      notify(
        "Some items stay on the shelf: a folder can't go into itself, or is inside another item",
        true,
      );
    }
    const groups = (["cut", "copy"] as const)
      .map((mode) => ({
        copy: mode === "copy",
        paths: usable.filter((i) => i.mode === mode).map((i) => i.path),
      }))
      .filter((g) => g.paths.length);
    if (!groups.length) return;
    const { started } = await transferBatch(groups, dest);
    if (started.length) {
      await run(() => shelfRemove(started));
      await loadShelf();
    }
  }

  async function shelfMark(mode: "copy" | "cut") {
    const paths = selected().map((e) => e.path);
    if (!paths.length) return;
    await run(() => shelfAdd(paths, mode));
    // The latest batch also goes to the system clipboard, for Explorer.
    await clipboardMirror(paths, mode === "cut").catch(() =>
      notify("Could not put the files on the system clipboard", true),
    );
    await loadShelf();
    if (mode === "copy") flashPaths(paths, "copy");
    notify(
      `Added ${plural(paths.length, "item")} to the shelf: ${mode === "cut" ? "move" : "copy"}`,
    );
  }

  async function shelfRemoveItems(paths: string[]) {
    await run(() => shelfRemove(paths));
    await loadShelf();
  }

  /** A shelf item dropped on a folder: pasted there, by its own mode. */
  async function pasteShelfItem(item: ShelfItem, dest: string) {
    const { started } = await transfer([item.path], dest, item.mode === "copy");
    if (started.length) {
      await run(() => shelfRemove([item.path]));
      await loadShelf();
    }
  }

  /** An item pulled out of the shelf panel is dragged like a file in the list. */
  function dragShelfItem(item: ShelfItem) {
    shelfDrag = item;
    dragOut([item.path]);
  }

  // ---- Native drag & drop ----

  /** Finds the folder element under a drag position (physical pixels). */
  function folderAt(pos: { x: number; y: number }): string | null {
    const el = document.elementFromPoint(pos.x / devicePixelRatio, pos.y / devicePixelRatio);
    return el?.closest<HTMLElement>("[data-drop-path]")?.dataset.dropPath ?? null;
  }

  /** The native drag in progress began as a shelf item's drag. */
  let nativeFromShelf = false;

  /** Whether an element is the Recycle Bin entry in the sidebar or the open Recycle Bin. */
  const overBin = (el: Element | null | undefined) => !!el?.closest("[data-drop-bin]");

  /** A drop on the Recycle Bin always trashes, whatever Ctrl or Shift say: it is the same as
   *  Delete (a background job, in the undo history), without a question. */
  async function dropOnBin(paths: string[]) {
    dragKeys = { ctrl: false, shift: false };
    const items = trashable(paths);
    if (items.length) await run(() => trashPaths(items));
  }

  /** Explorer's rule: Ctrl copies, Shift moves, otherwise it follows the drive. */
  function copyOnDrop(
    keys: { ctrl: boolean; shift: boolean },
    sources: string[],
    dest: string,
  ): boolean {
    if (keys.ctrl) return true;
    if (keys.shift) return false;
    return !sources.every((s) => sameVolume(s, dest));
  }

  /**
   * The modifier keys as of the last poll during the drag. People often let go of Ctrl or
   * Shift as they drop, so reading them after the drop arrives would see them already up.
   */
  let dragKeys = { ctrl: false, shift: false };

  // ---- Spring-loaded folders ----

  /** The folder whose countdown is running, for the ring. */
  let springPath = $state<string | null>(null);
  let springMs = $state(0);
  /** What is being dragged; those folders never spring open. */
  let dragPaths: string[] = [];
  /** Where the drag is, in CSS pixels, for auto-scroll and for re-checking after a spring. */
  let dragPos: { x: number; y: number } | null = null;
  /** Where the tab was when a spring-loaded trip began; the trip is one history entry. */
  let trip: { from: string } | null = null;
  let dragTimer: ReturnType<typeof setInterval> | undefined;
  let spaceWasDown: boolean | null = null;

  /**
   * What the drag can spring-open: a folder (its path), a tab ("tab:<id>") or the new-tab
   * button ("new"). A target that just opened waits for the pointer to leave before it can
   * open again, so hovering + doesn't keep adding tabs.
   */
  let spent: string | null = null;

  const spring = createSpring({
    delayMs: () => settings.springDelayMs,
    eligible: (target) => {
      if (target === spent) return false;
      if (target === "new") return true;
      const side = sideFolder(target);
      if (side !== null) return side !== settings.secondPath && !dragPaths.includes(side);
      if (target.startsWith("tab:")) return Number(target.slice(4)) !== tabs[active]?.id;
      return target !== path && !dragPaths.includes(target);
    },
    open: springGo,
    ring: (target, ms) => {
      springPath = target && (sideFolder(target) ?? target);
      springMs = ms;
    },
  });

  /** Counts drags, so work that outlives its drag can tell. */
  let dragId = 0;

  /** Ends the current spring-loaded trip: the folders it went through are one step back. */
  async function settleTrip() {
    const started = trip;
    trip = null;
    if (!started || path === started.from) return;
    if (settings.returnAfterDrop) {
      // The tab goes back to where the drag began before it is left behind.
      await load(started.from, true);
    } else {
      back.push(started.from);
      forward = [];
    }
  }

  async function springGo(target: string) {
    const id = dragId;
    const side = sideFolder(target);
    if (side !== null) {
      // The second pane has no history trip to settle: it just goes there.
      spent = target;
      await sidePane?.navigate(side);
      await nextPaint();
      if (id === dragId && dragPos) hoverAt(dragPos);
      return;
    }
    if (target === "new" || target.startsWith("tab:")) {
      // Another tab has its own history, so the trip so far is complete.
      await settleTrip();
      spent = target;
      if (target === "new") openTab(path);
      else {
        const index = tabs.findIndex((t) => t.id === Number(target.slice(4)));
        if (index >= 0) await activate(index);
      }
      await nextPaint();
      if (id === dragId && dragPos) hoverAt(dragPos);
      return;
    }
    const from = path;
    if (await load(target, true)) {
      if (id === dragId) {
        trip ??= { from };
      } else if (!settings.returnAfterDrop) {
        // The drag ended while this was loading: its trip is over, so record it now.
        back.push(from);
        forward = [];
      }
      // The list under the pointer changed: whatever is there now starts its own countdown.
      await nextPaint();
      if (id === dragId && dragPos) hoverAt(dragPos);
    }
  }

  /**
   * Where a folder dropped here would be pinned: a place in the Favorites list, or null when
   * the pointer is not over the Favorites or is over the middle of an item (a drop there goes
   * into that folder). Only the gaps between items, and the empty space below, pin.
   */
  function slotAt(el: Element | null, y: number): number | null {
    const zone = el?.closest("[data-pin-drop]");
    if (!zone) return null;
    const pick = (item: HTMLElement, at: number) => {
      const box = item.getBoundingClientRect();
      const index = item.dataset.pinIndex;
      return slotOver(
        index === undefined
          ? { fixed: true, last: "pinLast" in item.dataset }
          : { index: Number(index) },
        at,
        box.top,
        box.height,
      );
    };
    const onItem = el?.closest<HTMLElement>("[data-drop-path]");
    if (onItem) return pick(onItem, y);
    // Not on an item: the heading (or a folded section) pins nothing, the gap between two
    // items is the bottom of the one above, and below the last item is the end of the list.
    const items = [...zone.querySelectorAll<HTMLElement>("[data-drop-path]")];
    if (!items.length || y < items[0].getBoundingClientRect().top) return null;
    const above = items.filter((i) => i.getBoundingClientRect().bottom <= y).pop();
    if (!above) return null;
    if (above === items[items.length - 1]) return settings.pinnedFolders.length;
    return pick(above, above.getBoundingClientRect().bottom - 1);
  }

  /** Whether dropping at `slot` would change the list, so there is a line to show for it. */
  function slotMatters(slot: number): boolean {
    if (favDrag !== null) {
      const from = settings.pinnedFolders.indexOf(favDrag);
      return slot !== from && slot !== from + 1;
    }
    return foldersOf(dragPaths).some((p) => !isPinned(settings.pinnedFolders, p));
  }

  /** Whether what is being dragged can be pinned: a folder, or a favorite being moved. */
  function pinnable(paths: string[]): boolean {
    return favDrag !== null || foldersOf(paths).length > 0;
  }

  /** The dragged folders, for pinning; a drag of files (or from another app) pins nothing. */
  function foldersOf(paths: string[]): string[] {
    return paths.filter(
      (p) => entries.some((e) => e.path === p && e.isDir) || (showSide && sidePane?.isFolder(p)),
    );
  }

  function hoverAt(pos: { x: number; y: number }) {
    dragPos = pos;
    const el = document.elementFromPoint(pos.x, pos.y);
    // The Recycle Bin takes files only: not a favorite, nor an item pulled off the shelf.
    if (
      overBin(el) &&
      favDrag === null &&
      !shelfDrag &&
      !nativeFromShelf &&
      trashable(dragPaths).length
    ) {
      dropTarget = BIN_PATH;
      pinSlot = null;
      spent = null;
      spring.hover(null);
      return;
    }
    const slot = !shelfDrag && pinnable(dragPaths) ? slotAt(el, pos.y) : null;
    pinSlot = slot !== null && slotMatters(slot) ? slot : null;
    // A favorite being moved never drops into a folder; between items, nothing opens either.
    const intoFolder = favDrag === null && slot === null;
    dropTarget = intoFolder
      ? (el?.closest<HTMLElement>("[data-drop-path]")?.dataset.dropPath ?? null)
      : null;
    const springed = intoFolder
      ? (dropTarget ?? el?.closest<HTMLElement>("[data-spring]")?.dataset.spring ?? null)
      : null;
    // A folder in the second pane opens in that pane, not in the tab.
    const target =
      springed !== null && springed === dropTarget && el?.closest("[data-pane=side]")
        ? sideTarget(springed)
        : springed;
    if (target !== spent) spent = null;
    spring.hover(target);
  }

  const EDGE = 48;
  const MAX_SCROLL = 24;

  /**
   * Scrolls the list while the drag is near an edge: its top or bottom, or, for the gallery's
   * filmstrip, which scrolls sideways, its left or right.
   */
  function autoScroll() {
    if (!dragPos) return;
    // Either pane's list, whichever the pointer is near.
    for (const lists of [fileView, showSide ? sidePane : undefined]) {
      if (!lists) continue;
      const list = lists.scrollElement();
      const { dx, dy } = dragScroll(
        dragPos.x,
        dragPos.y,
        list.getBoundingClientRect(),
        scrollableAxes(list, getComputedStyle(list).overflowX),
        EDGE,
        MAX_SCROLL,
      );
      if (!dx && !dy) continue;
      const [x, y] = [list.scrollLeft, list.scrollTop];
      list.scrollBy(dx, dy);
      // Different items are under the pointer now.
      if (list.scrollLeft !== x || list.scrollTop !== y) hoverAt(dragPos);
    }
  }

  async function dragTick() {
    autoScroll();
    // An in-app drag gets real key events; only a native one needs the keys polled.
    if (inAppDrag) return;
    const keys = await modifierKeys().catch(() => null);
    if (!keys) return;
    dragKeys = keys;
    // A drag owns the keyboard, so Space is read from here rather than a key event. The
    // first sample only says whether it was already down.
    if (spaceWasDown !== null && keys.space && !spaceWasDown) spring.openNow();
    spaceWasDown = keys.space;
  }

  function dragStarted(paths: string[]) {
    dragId++;
    dragPaths = paths;
    if (dragTimer === undefined) dragTimer = setInterval(dragTick, 50);
  }

  /** The drag ended, dropped or cancelled. Settles where the tab stays. */
  async function dragEnded() {
    dragId++;
    clearInterval(dragTimer);
    dragTimer = undefined;
    spaceWasDown = null;
    spent = null;
    dragPos = null;
    dragPaths = [];
    spring.stop();
    dropTarget = null;
    pinSlot = null;
    favDrag = null;
    const started = trip;
    trip = null;
    if (!started) return;
    if (settings.returnAfterDrop) {
      await load(started.from, true);
    } else if (path !== started.from) {
      // The whole trip is one step back.
      back.push(started.from);
      forward = [];
    }
  }

  /** Where a drop that lands on no folder goes: the folder shown, if one is. */
  const dropFallback = (at?: { x: number; y: number }): string | null => {
    // Over the second pane's empty space: its folder, not the tab's.
    if (showSide && at && document.elementFromPoint(at.x, at.y)?.closest("[data-pane=side]")) {
      return settings.secondPath || null;
    }
    return noFolder ? null : path;
  };

  async function dropPaths(paths: string[], dest: string) {
    // Dropping items back into the folder they came from is a no-op.
    const sources = paths.filter((p) => p !== dest && parentOf(p) !== dest);
    if (!sources.length) return;
    // Held at the last drag-over, or still held now: either counts.
    const now = await modifierKeys().catch(() => dragKeys);
    const keys = { ctrl: dragKeys.ctrl || now.ctrl, shift: dragKeys.shift || now.shift };
    dragKeys = { ctrl: false, shift: false };
    await transfer(sources, dest, copyOnDrop(keys, sources, dest));
  }

  // ---- Dragging items ----
  //
  // A drag starts inside the page, where it gets live pointer and key events: that is what
  // lets folders spring open, the list auto-scroll and Ctrl / Shift pick copy or move. A
  // native OS drag runs a modal loop that holds back the page's events, so it only takes
  // over once the pointer leaves the window, to drop into Explorer and other apps.

  /** The in-page drag in progress: what is dragged and where its label is drawn. */
  let inAppDrag = $state<{ paths: string[]; x: number; y: number } | null>(null);

  function dragOut(paths: string[]) {
    inAppDrag = { paths, x: -999, y: -999 };
    dragStarted(paths);
    window.addEventListener("pointermove", dragMove);
    window.addEventListener("pointerup", dragUp);
    window.addEventListener("pointercancel", dragCancel);
    window.addEventListener("keydown", dragKey, true);
    window.addEventListener("blur", dragCancel);
  }

  function stopInAppDrag() {
    window.removeEventListener("pointermove", dragMove);
    window.removeEventListener("pointerup", dragUp);
    window.removeEventListener("pointercancel", dragCancel);
    window.removeEventListener("keydown", dragKey, true);
    window.removeEventListener("blur", dragCancel);
    inAppDrag = null;
    shelfDrag = null;
  }

  function dragMove(e: PointerEvent) {
    if (!inAppDrag) return;
    dragKeys = { ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey };
    const outside =
      e.clientX < 0 || e.clientY < 0 || e.clientX >= innerWidth || e.clientY >= innerHeight;
    if (!(e.buttons & 1) || outside) {
      // Left the window with the button down: the OS takes the drag from here.
      const paths = inAppDrag.paths;
      const moving = favDrag !== null;
      // A shelf item taken out and brought back in is still a shelf item: not for the bin.
      const fromShelf = shelfDrag !== null;
      stopInAppDrag();
      void dragEnded();
      nativeFromShelf = fromShelf;
      // A favorite is a shortcut, not the folder: it does not leave for Explorer.
      if (e.buttons & 1 && !moving) startDrag(paths).catch((err) => notify(String(err), true));
      return;
    }
    inAppDrag.x = e.clientX;
    inAppDrag.y = e.clientY;
    hoverAt({ x: e.clientX, y: e.clientY });
  }

  /** The click that follows a drag must not change the selection. */
  function swallowNextClick() {
    const stop = (e: Event) => e.stopPropagation();
    window.addEventListener("click", stop, true);
    setTimeout(() => window.removeEventListener("click", stop, true));
  }

  function dragUp(e: PointerEvent) {
    if (!inAppDrag) return;
    // Letting go outside the window is not a drop here.
    if (e.clientX < 0 || e.clientY < 0 || e.clientX >= innerWidth || e.clientY >= innerHeight) {
      dragCancel();
      return;
    }
    swallowNextClick();
    const { paths } = inAppDrag;
    dragKeys = { ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey };
    const onFolder = folderAt({
      x: e.clientX * devicePixelRatio,
      y: e.clientY * devicePixelRatio,
    });
    const fromShelf = shelfDrag;
    // Decided from where the button was released, not from the last move.
    const fav = favDrag;
    const onBin = overBin(document.elementFromPoint(e.clientX, e.clientY));
    const slot =
      !fromShelf && pinnable(paths)
        ? slotAt(document.elementFromPoint(e.clientX, e.clientY), e.clientY)
        : null;
    stopInAppDrag();
    void dragEnded();
    if (fav) {
      // Dropped between items it moves; anywhere else nothing happens.
      if (slot !== null) movePinnedTo(fav, slot);
    } else if (fromShelf) {
      // A shelf item is pasted only where it was dropped on a folder, never just "here".
      if (onFolder) pasteShelfItem(fromShelf, onFolder);
    } else if (onBin) {
      dropOnBin(paths);
    } else if (slot !== null) {
      pinFolders(foldersOf(paths), slot);
    } else {
      const dest = onFolder ?? dropFallback({ x: e.clientX, y: e.clientY });
      if (dest) dropPaths(paths, dest);
    }
  }

  function dragCancel() {
    shelfDrag = null;
    if (!inAppDrag) return;
    swallowNextClick();
    stopInAppDrag();
    void dragEnded();
  }

  function dragKey(e: KeyboardEvent) {
    if (!inAppDrag) return;
    // Nothing else acts on keys mid-drag.
    e.stopImmediatePropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      dragCancel();
    } else if (e.key === " ") {
      e.preventDefault();
      spring.openNow();
    }
  }

  // ---- Tags ----

  let tagDefs = $state<Tag[]>([]);
  /** Tag ids of the tagged items in this folder, by item name. */
  let tagMap = $state<Record<string, number[]>>({});
  let tagsOpen = $state(false);
  /** The About dialog. */
  let aboutOpen = $state(false);
  /** The keyboard shortcuts list. */
  let shortcutsOpen = $state(false);
  let helpOpen = $state(false);
  /** The version whose release notes are shown, or "" while they are not. */
  let notesVersion = $state("");
  let notesChecked = false;

  /** This build's version, read once so the notes can open without waiting for it. */
  let appVersion = "";
  getVersion().then(
    (v) => (appVersion = v),
    () => {},
  );

  function showNotes() {
    // Without a version there is nothing to name; the dialog would have no notes either.
    if (appVersion) notesVersion = appVersion;
  }

  // Once the tab is restored and nothing else is asking for attention, a new version's notes
  // show once. A fresh install (the tour has not been seen) is only marked as seen.
  $effect(() => {
    if (!restored || !crashKnown || askCrash || notesChecked) return;
    notesChecked = true;
    getVersion().then(
      (version) => {
        const notes = bundledNotes(version);
        const seen = settings.lastSeenVersion;
        if (shouldShowNotes({ onboarded: settings.onboarded, seen, version, notes })) {
          notesVersion = version;
        } else if (seen !== version) {
          updateSettings({ lastSeenVersion: version });
        }
      },
      () => {},
    );
  });

  // Nothing selected (it was moved or deleted meanwhile): nothing to tag.
  $effect(() => {
    if (tagsOpen && selection.size === 0) tagsOpen = false;
  });

  async function loadTagDefs() {
    tagDefs = await tagList().catch(() => tagDefs);
  }

  /** Which items of `dir` are tagged, by path. Empty if the index can't be read. */
  async function fetchTagMap(dir: string): Promise<Record<string, number[]>> {
    const found = await tagsInDir(dir).catch(() => []);
    return Object.fromEntries(found.map(([name, ids]) => [joinPath(dir, name), ids]));
  }

  const tagColors = (path: string) =>
    (tagMap[path] ?? [])
      .map((id) => tagDefs.find((t) => t.id === id))
      .filter((t): t is Tag => !!t)
      .map((t) => ({ name: t.name, color: tagColor(t.color) }));

  /** Tags of the sidebar's folders (Home and its subfolders), by path; kept apart from the listing. */
  let sideTags = $state<Record<string, number[]>>({});

  let sideSeq = 0;

  async function loadSideTags() {
    const seq = ++sideSeq;
    const up = parentOf(home);
    // The folders that hold the pinned favorites, so those icons take their tag colour too.
    const holders = settings.pinnedFolders
      .map((p) => parentOf(p))
      .filter((d, i, all): d is string => !!d && all.indexOf(d) === i && d !== home && d !== up);
    const [inHome, inUp, ...inHolders] = await Promise.all([
      fetchTagMap(home),
      up ? fetchTagMap(up) : Promise.resolve({}),
      ...holders.map((d) => fetchTagMap(d).catch(() => ({}))),
    ]);
    // A newer read began meanwhile: it wins.
    if (seq === sideSeq) sideTags = Object.assign({}, ...inHolders, inUp, inHome);
  }

  // Tags changed (here or in the listing): re-read the sidebar's folders.
  $effect(() => {
    void tagDefs;
    void tagMap;
    void settings.pinnedFolders;
    if (home) void loadSideTags();
  });

  /** The colour of the first colour tag on the item, so a folder's icon matches its first dot. */
  const tintOf = (ids: number[] | undefined) => {
    for (const id of ids ?? []) {
      const color = tagDefs.find((t) => t.id === id)?.color;
      if (color) return tagColor(color);
    }
    return null;
  };

  /** Gives the tag to the selected items, or takes it from them if they all have it. */
  async function toggleTag(id: number) {
    const picked = selected();
    if (!picked.length) return;
    const done = await run(() =>
      tagToggle(
        picked.map((e) => e.path),
        id,
      ),
    );
    if (!done) return;
    await Promise.all([refresh(), loadTagDefs()]);
    if (done.on) {
      flashPaths(
        picked.map((e) => e.path),
        "tag",
      );
    }
    const name = tagDefs.find((t) => t.id === id)?.name ?? "tag";
    const count = picked.length - done.skipped;
    const left = done.skipped ? ` (${plural(done.skipped, "item")} can't be tagged)` : "";
    notify(
      (done.on ? `Tagged ${plural(count, "item")}: ${name}` : `Removed ${name}`) + left,
      done.skipped > 0,
    );
  }

  /** For the tag dialog and context menu: how many of the selected items have each tag. */
  let tagState = $derived.by(() => {
    const out: Record<number, "all" | "some" | "none"> = {};
    const picked = selected();
    if (!picked.length || Object.keys(tagMap).length === 0) {
      for (const t of tagDefs) out[t.id] = "none";
      return out;
    }
    const counts: Record<number, number> = {};
    for (const e of picked) {
      const ids = tagMap[e.path];
      if (!ids) continue;
      for (const id of ids) counts[id] = (counts[id] ?? 0) + 1;
    }
    for (const t of tagDefs) {
      const have = counts[t.id] ?? 0;
      out[t.id] = have === 0 ? "none" : have === picked.length ? "all" : "some";
    }
    return out;
  });

  let bulkOpen = $state(false);

  // The selection changed under the dialog: it renames what it was opened with, so close it.
  $effect(() => {
    if (bulkOpen && selection.size < 2) bulkOpen = false;
  });

  /** Renames the batch in one undo step; resolves to an error message or null. */
  async function renameBatch(plan: RenamePlan[]): Promise<string | null> {
    try {
      const to = await renameMany(plan);
      notify(`Renamed ${plan.length} items`);
      await refresh(to);
      flashPaths(to);
      return null;
    } catch (e) {
      await refresh();
      return String(e);
    }
  }

  async function createTag(name: string, color: string | null): Promise<string | null> {
    try {
      await tagCreate(name, color);
      await loadTagDefs();
      return null;
    } catch (e) {
      return String(e);
    }
  }

  /** Runs a change to a tag from the Tags screen. Resolves to why it failed, or null. */
  async function changeTag(change: () => Promise<unknown>): Promise<string | null> {
    try {
      await change();
    } catch (e) {
      return String(e);
    }
    await loadTagDefs();
    return null;
  }

  async function removeTag(id: number) {
    await run(() => tagDelete(id));
    await loadTagDefs();
    if (resultView && "tag" in resultView && resultView.tag.id === id) await load(path);
    else await refresh();
  }

  /** The tags that can filter this folder: the ones on its items, plus any in use. */
  let chipTags = $derived(
    tagDefs.filter(
      (t) => tagFilter.includes(t.id) || Object.values(tagMap).some((ids) => ids.includes(t.id)),
    ),
  );

  function toggleFilter(id: number) {
    tagFilter = tagFilter.includes(id) ? tagFilter.filter((t) => t !== id) : [...tagFilter, id];
    selection.clear();
    anchor = cursor = -1;
  }

  /** Opens the search bar, or moves to it when it is open. */
  function openSearch() {
    if (place || resultView) return;
    searchOpen = true;
    searchBar?.focus();
  }

  /** Closes the search bar and shows the folder again. */
  async function closeSearch() {
    const was = search;
    searchOpen = false;
    stopSearch();
    if (was) await load(path);
  }

  /** Searches the open folder and everything below it, showing matches as they come in. */
  async function runSearch(query: SearchQuery | null) {
    if (place || resultView) return;
    if (!query) {
      // Nothing to look for any more: the folder's own items come back.
      if (search) {
        stopSearch();
        await load(path);
      }
      return;
    }
    stopSearch();
    searchQuery = query;
    const id = ++searchId;
    navGen++;
    entries = [];
    tagMap = {};
    folderSizes = {};
    selection.clear();
    anchor = cursor = -1;
    renaming = null;
    searchFailed = false;
    search = { running: true, found: 0, truncated: false };
    fileView?.scrollToTop();
    try {
      await searchDir(id, path, { ...query, hidden: settings.showHidden }, (event) => {
        if (id !== searchId) return;
        if (event.kind === "hits") {
          // Sorting the whole list for every batch would stall the window.
          searchPending.push(...event.hits);
          searchTimer ??= setTimeout(showFound, SEARCH_STEP_MS);
        } else {
          showFound();
          search = { running: false, found: entries.length, truncated: event.truncated };
        }
      });
    } catch (e) {
      if (id !== searchId) return;
      search = { running: false, found: entries.length, truncated: false };
      searchFailed = true;
      notify(String(e), true);
    }
  }

  /** Shows what `view` lists, from any folder, in place of a folder. */
  async function openResultView(view: ResultView) {
    const gen = navGen;
    let found: Awaited<ReturnType<typeof readResult>>;
    try {
      found = await readResult(view);
    } catch (e) {
      // A newer look at the same smart folder took over: it will show its own answer.
      if (String(e) !== SMART_SUPERSEDED) notify(String(e), true);
      return;
    }
    // Another navigation began while the items were being found: it wins.
    if (gen !== navGen) return;
    navGen++;
    stopSearch();
    searchOpen = false;
    resultView = view;
    tagFilter = [];
    resetQuick();
    entries = found.entries;
    tagMap = found.tags;
    selection.clear();
    anchor = cursor = -1;
    renaming = null;
    fileView?.scrollToTop();
  }

  /** Shows every item with `tag`, from any folder, in the list. */
  async function openTagView(tag: Tag) {
    // From a screen such as Tags, the items replace it in this tab.
    if (place) await load(lastFolder || startPath(home));
    await openResultView({ name: tag.name, tag });
  }

  /** Shows what a smart folder matches now; it stays current while it is open. */
  const openSmart = (smart: SmartFolder) => openResultView({ name: smart.name, smart });

  async function loadSmart() {
    smartFolders = await smartList().catch(() => smartFolders);
  }

  /** Saves a smart folder from the dialog. Resolves to why it can't be saved, or null. */
  async function saveSmart(
    id: number | null,
    name: string,
    criteria: SmartCriteria,
  ): Promise<string | null> {
    let saved: SmartFolder;
    try {
      saved = await smartSave(id, name, criteria);
    } catch (e) {
      return String(e);
    }
    smartDialog = null;
    await loadSmart();
    // Changed while shown, or just made: show what it matches.
    await openSmart(saved);
    return null;
  }

  async function removeSmart(folder: SmartFolder) {
    try {
      await smartDelete(folder.id);
    } catch (e) {
      // Still there: the dialog stays, and so does the folder.
      notify(String(e), true);
      return;
    }
    smartDialog = null;
    await loadSmart();
    if (resultView && "smart" in resultView && resultView.smart.id === folder.id) await load(path);
  }

  // ---- Saved workspaces ----

  let workspaces = $state<Workspace[]>([]);
  /** The workspace last switched to or saved in this window, for highlighting. */
  let activeWorkspace = $state<number | null>(null);
  /** Non-null while the Save / Rename workspace dialog is open. */
  let workspaceDialog = $state<{ workspace: Workspace | null } | null>(null);
  /** Bumped by every workspace switch so a slow probe never overwrites a newer switch. */
  let workspaceGen = 0;

  async function loadWorkspaces() {
    workspaces = await workspaceList().catch(() => workspaces);
    if (activeWorkspace !== null && !workspaces.some((w) => w.id === activeWorkspace)) {
      activeWorkspace = null;
    }
  }

  function currentLayout(): WorkspaceLayout {
    return {
      tabs: [...tabPaths],
      active: Math.max(active, 0),
      views: [...tabViews],
      collapsed: [...tabCollapsed],
      sorts: [...tabSorts],
      dualPane: settings.dualPane,
      secondPath: settings.dualPane ? settings.secondPath : "",
    };
  }

  function workspaceSummary(layout: WorkspaceLayout): string {
    const count = plural(layout.tabs.length, "tab");
    return layout.dualPane ? `${count} · dual pane` : count;
  }

  async function submitWorkspace(name: string): Promise<string | null> {
    const editing = workspaceDialog?.workspace ?? null;
    let saved: Workspace;
    try {
      saved = editing
        ? await workspaceRename(editing.id, name)
        : await workspaceSave(null, name, currentLayout());
    } catch (e) {
      return String(e);
    }
    workspaceDialog = null;
    if (!editing) activeWorkspace = saved.id;
    await loadWorkspaces();
    notify(editing ? `Renamed workspace to “${saved.name}”` : `Saved workspace “${saved.name}”`);
    return null;
  }

  async function updateWorkspace(ws: Workspace) {
    try {
      await workspaceUpdate(ws.id, currentLayout());
    } catch (e) {
      notify(String(e), true);
      return;
    }
    activeWorkspace = ws.id;
    await loadWorkspaces();
    notify(`Updated workspace “${ws.name}”`);
  }

  async function removeWorkspace(ws: Workspace) {
    try {
      await workspaceDelete(ws.id);
    } catch (e) {
      notify(String(e), true);
      return;
    }
    if (activeWorkspace === ws.id) activeWorkspace = null;
    await loadWorkspaces();
    notify(`Deleted workspace “${ws.name}”`);
  }

  async function switchWorkspace(ws: Workspace) {
    const gen = ++workspaceGen;
    let resolved;
    try {
      resolved = await workspaceResolve(ws.id, startPath(home));
    } catch (e) {
      if (gen === workspaceGen) notify(String(e), true);
      return;
    }
    if (gen !== workspaceGen) return;
    const { layout } = resolved;
    memory.clear();
    tabs = layout.tabs.map((p, i) =>
      newTab(
        p,
        asView(layout.views?.[i]),
        layout.collapsed?.[i]?.split(",").filter(Boolean),
        parseSort(layout.sorts?.[i]),
      ),
    );
    active = -1;
    if (layout.dualPane) {
      updateSettings({
        dualPane: true,
        secondPath: layout.secondPath || startPath(home),
      });
    } else if (settings.dualPane) {
      updateSettings({ dualPane: false });
    }
    activePane = "main";
    activeWorkspace = ws.id;
    await activate(layout.active);

    const missing = [...resolved.missingTabs];
    if (resolved.missingSecond) missing.push(resolved.missingSecond);
    if (missing.length > 0) {
      const sample = missing.slice(0, 2).join(", ");
      const more = missing.length > 2 ? ` (+${missing.length - 2} more)` : "";
      notify(
        resolved.fellBack
          ? `Workspace “${ws.name}”: folders unavailable (${sample}${more}). Saved workspace was kept.`
          : `Switched to “${ws.name}” (${plural(missing.length, "folder")} unavailable: ${sample}${more})`,
        true,
      );
    } else {
      notify(`Switched to “${ws.name}”`);
    }
  }

  function openTabBarMenu(at: { x: number; y: number }) {
    const current = workspaces.find((w) => w.id === activeWorkspace) ?? null;
    const items: MenuItem[] = [
      { label: "Save workspace…", run: () => (workspaceDialog = { workspace: null }) },
      ...(current
        ? [
            {
              label: `Update “${current.name}” with current tabs`,
              run: () => updateWorkspace(current),
            },
          ]
        : []),
    ];
    if (workspaces.length > 0) {
      items.push("separator");
      for (const ws of workspaces) {
        items.push({
          label: ws.id === activeWorkspace ? `✓ ${ws.name}` : ws.name,
          run: () => switchWorkspace(ws),
        });
      }
    }
    menu = { x: at.x, y: at.y, items };
  }

  // A smart folder is worked out again while it is open, so what changed anywhere shows without
  // a visit to the folder. How soon depends on how long working it out takes, so a big search
  // doesn't keep the disk busy.
  const SMART_EVERY_MS = 15_000;
  $effect(() => {
    const view = resultView;
    if (!view || !("smart" in view)) return;
    let timer: ReturnType<typeof setTimeout>;
    let last = 0;
    let busy = false;
    let live = true;
    let failures = 0;
    /** How long the last check took: the wait to the next is a multiple of it. */
    let cost = 0;
    const check = async () => {
      if (busy || !live) return;
      busy = true;
      const began = performance.now();
      try {
        if (!document.hidden) {
          failures = (await refresh(undefined, true)) ? 0 : failures + 1;
          // Once, when it has failed three times running: the list is no longer current.
          if (failures === 3) {
            notify(`This smart folder can't be updated: ${quietError}`, true);
          }
        }
      } finally {
        busy = false;
        last = performance.now();
        cost = last - began;
      }
      if (live) timer = setTimeout(check, Math.max(SMART_EVERY_MS, 20 * cost));
    };
    timer = setTimeout(check, SMART_EVERY_MS);
    // Back in the window after working elsewhere: look at once, unless just looked, or the
    // last look was slow enough that the wait to the next one is the point.
    const focused = () => {
      if (performance.now() - last > Math.max(2000, 5 * cost)) {
        clearTimeout(timer);
        void check();
      }
    };
    window.addEventListener("focus", focused);
    return () => {
      live = false;
      clearTimeout(timer);
      window.removeEventListener("focus", focused);
    };
  });

  // ---- Command palette (Ctrl+K) ----

  let paletteOpen = $state(false);
  let paletteItems = $state<PaletteItem[]>([]);
  /** Cached SQLite frecency history, kept warm in the background for instant Ctrl+K open. */
  let visitHistory = $state<VisitEntry[]>([]);

  function refreshHistory() {
    historyTop(200)
      .then((rows) => {
        visitHistory = rows;
      })
      .catch(() => {});
  }

  function bumpVisitHistory(visitedPath: string) {
    const key = normPathKey(visitedPath);
    const now = Math.floor(Date.now() / 1000);
    const idx = visitHistory.findIndex((v) => normPathKey(v.path) === key);
    if (idx >= 0) {
      const cur = visitHistory[idx];
      const visits = cur.visits + 1;
      visitHistory[idx] = { path: visitedPath, visits, lastVisit: now, score: visits * 4 };
    } else {
      visitHistory = [
        { path: visitedPath, visits: 1, lastVisit: now, score: 4 },
        ...visitHistory.slice(0, 199),
      ];
    }
  }

  async function clearNavigationHistory() {
    try {
      await historyClear();
      clearRecent();
      visitHistory = [];
      notify("Navigation history cleared");
    } catch (e) {
      notify(String(e), true);
    }
  }

  /** Everything the palette can do right now: folders to go to, and actions. */
  function buildPalette(): PaletteItem[] {
    const places: Record<string, PaletteItem> = Object.create(null);
    const currentKey = normPathKey(path);
    const add = (p: string, recent?: number, frecency?: number) => {
      if (!p) return;
      const key = normPathKey(p);
      if (key === currentKey) return;
      if (key in places) {
        if (frecency !== undefined && (places[key].frecency ?? 0) < frecency) {
          places[key].frecency = frecency;
        }
        return;
      }
      places[key] = {
        kind: "folder",
        label: folderName(p),
        detail: p,
        recent,
        frecency,
        run: () => navigate(p),
      };
    };
    visitHistory.forEach((v, i) => add(v.path, i, v.score));
    loadRecent().forEach((p, i) => add(p, i));
    for (const sub of ["", "Desktop", "Documents", "Downloads", "Pictures"]) {
      add(sub ? joinPath(home, sub) : home);
    }
    // What is in the folder shown.
    for (const e of entries) if (e.isDir) add(e.path);

    const picked = selected();
    const any = picked.length > 0;
    const one = picked.length === 1;
    // Read now: the palette's field takes the keyboard from the second pane once it opens.
    const toCopy = activePaths(picked);
    const anyToCopy = toCopy.length > 0;
    const toHash = inBin ? null : activeFile(picked);
    const pair = inBin
      ? null
      : folderPair(sideActive ? (sidePane?.selectedEntries() ?? []) : picked);
    const panes = panePair();
    // The tiles show in the grid, and in the gallery where it falls back to one (a search).
    const gridOn = !place && (view === "grid" || (view === "gallery" && !!(resultView || search)));
    const action = (label: string, detail: string | undefined, run: () => void, when = true) =>
      when ? [{ kind: "action" as const, label, detail, run }] : [];
    const actions: PaletteItem[] = [
      ...action("New folder", hintFor("newFolder"), newFolder, !noFolder),
      ...action("New text file", "", () => newFile(), !noFolder),
      ...action("New Markdown file", "", () => newFile("New file.md"), !noFolder),
      ...action("Open in terminal", "", () => terminalIn(path), !noFolder),
      ...action("Copy", hintFor("copy"), copySelection, any),
      ...action("Cut", hintFor("cut"), cutSelection, any),
      ...action("Copy path", hintFor("copyPath"), () => copyAsText(toCopy, "path"), anyToCopy),
      ...action("Copy name", undefined, () => copyAsText(toCopy, "name"), anyToCopy),
      ...action("Copy parent path", undefined, () => copyAsText(toCopy, "parent"), anyToCopy),
      ...action("Copy SHA-256", undefined, () => toHash && copySha256(toHash), !!toHash),
      ...action("Compare folders", undefined, () => (comparing = pair), !!pair),
      ...action("Compare the two panes", undefined, () => (comparing = panes), !!panes),
      ...action("Paste", hintFor("paste"), paste, !noFolder),
      ...action("Open the clipboard shelf", hintFor("shelf"), () => (shelfOpen = true)),
      ...action(
        settings.dualPane ? "Hide the second pane" : "Show a second pane",
        hintFor("panes"),
        togglePanes,
        !place,
      ),
      ...action("Move between the two panes", hintFor("paneSwitch"), switchPane, showSide),
      ...action("Bigger tiles", hintFor("gridBigger"), () => fileView?.zoomGrid?.(1), gridOn),
      ...action("Smaller tiles", hintFor("gridSmaller"), () => fileView?.zoomGrid?.(-1), gridOn),
      ...action(
        "Tiles at their usual size",
        hintFor("gridReset"),
        () => fileView?.zoomGrid?.(0),
        gridOn,
      ),
      ...action(
        "Copy to the other pane",
        hintFor("toOther"),
        () => sendToOther([...selection], true, false),
        showSide && any,
      ),
      ...action(
        "Move to the other pane",
        "Shift+F5",
        () => sendToOther([...selection], false, false),
        showSide && any,
      ),
      ...action("Open", hintFor("open"), () => open(selected()[0]), one),
      ...action(
        "Open in new tab",
        undefined,
        () => openTab(selected()[0].path, true),
        one && selected()[0].isDir,
      ),
      ...action("Rename", hintFor("rename"), () => (renaming = selected()[0]?.path ?? null), one),
      ...action(
        "Rename selected items…",
        hintFor("rename"),
        () => (bulkOpen = true),
        selected().length > 1,
      ),
      ...action(`Move to ${bin}`, hintFor("trash"), trashSelected, any),
      ...action("Quick Look", hintFor("quickLook"), openQuickLook, any),
      ...action("Tags…", undefined, () => (tagsOpen = true), any),
      ...action("New smart folder…", undefined, () => (smartDialog = { folder: null })),
      ...smartFolders.flatMap((s) =>
        action(`Smart folder: ${s.name}`, undefined, () => openSmart(s)),
      ),
      ...action("Save workspace…", undefined, () => (workspaceDialog = { workspace: null })),
      ...workspaces.flatMap((w) => [
        ...action(`Workspace: ${w.name}`, workspaceSummary(w.layout), () => switchWorkspace(w)),
        ...action(`Update workspace: ${w.name}`, undefined, () => updateWorkspace(w)),
        ...action(`Rename workspace: ${w.name}`, undefined, () => {
          workspaceDialog = { workspace: w };
        }),
        ...action(`Delete workspace: ${w.name}`, undefined, () => removeWorkspace(w)),
      ]),
      ...tagDefs
        .filter((t) => t.id <= 7)
        .flatMap((t) => action(`Tag: ${t.name}`, String(t.id), () => toggleTag(t.id), any)),
      ...action(
        "More options (system menu)",
        undefined,
        () => nativeMenu(selected().map((e) => e.path)),
        any,
      ),
      ...action("Clear selection", hintFor("clear"), clearSelectionAndClipboard, any),
      ...action(
        "Select all",
        hintFor("selectAll"),
        () => selectRange(0, visible.length - 1),
        visible.length > 0,
      ),
      ...action("Search this folder", hintFor("search"), openSearch, !place && !resultView),
      ...action(
        quickOpen ? "Hide quick filters" : "Quick filters (kind, date, size)",
        "",
        () => (quickOpen ? resetQuick() : (quickOpen = true)),
        !place && !resultView && !search,
      ),
      ...action("Undo", hintFor("undo"), () => stepHistory(false)),
      ...action("Redo", hintFor("redo"), () => stepHistory(true)),
      ...action("Back", hintFor("back"), goBack, back.length > 0 || !!resultView || !!search),
      ...action("Forward", hintFor("forward"), goForward, forward.length > 0),
      ...action("Up one folder", hintFor("up"), goUp),
      ...action("Refresh", undefined, () => refresh()),
      ...action("Go to a path…", hintFor("goTo"), () => toolbar?.edit(), !noFolder),
      ...action("New tab", hintFor("tabNew"), () => openTab(startPath(home))),
      ...action("Close tab", hintFor("tabClose"), () => closeTab(active)),
      ...action(
        "Next tab",
        "Ctrl+Tab",
        () => activate((active + 1) % tabs.length),
        tabs.length > 1,
      ),
      ...action(
        "Previous tab",
        "Ctrl+Shift+Tab",
        () => activate((active - 1 + tabs.length) % tabs.length),
        tabs.length > 1,
      ),
      ...tabs.flatMap((t, i) =>
        action(
          `Switch to tab: ${folderName(t.path)}`,
          i < 9 ? forSystem(`Ctrl+${i + 1}`) : undefined,
          () => activate(i),
          i !== active,
        ),
      ),
      ...action("Compress to ZIP", "", compressSelection, any && !noFolder),
      ...action("Extract archive", "", extractSelection, selected().some(isArchive)),
      ...action("Export tags to this folder", "", exportTags, !noFolder),
      ...action(
        "Import tags from the selected file",
        "",
        () => importTags(selected()[0]),
        selected().length === 1 && isTagsFile(selected()[0]),
      ),
      ...action("Clear navigation history", undefined, clearNavigationHistory),
      ...action("Grid view", undefined, () => setView("grid"), !place && view !== "grid"),
      ...action("List view", undefined, () => setView("list"), !place && view !== "list"),
      ...action("Column view", undefined, () => setView("columns"), !place && view !== "columns"),
      ...action("Gallery view", undefined, () => setView("gallery"), !place && view !== "gallery"),
      ...action(
        settings.showHidden ? "Hide hidden files" : "Show hidden files",
        hintFor("hidden"),
        () => updateSettings({ showHidden: !settings.showHidden }),
      ),
      ...action(
        settings.showInspector ? "Hide the inspector" : "Show the inspector",
        hintFor("inspector"),
        () => updateSettings({ showInspector: !settings.showInspector }),
        inspectorAvailable,
      ),
      ...action("Light theme", undefined, () => chooseTheme("light"), theme !== "light"),
      ...action("Dark theme", undefined, () => chooseTheme("dark"), theme !== "dark"),
      ...action(
        "Follow the system theme",
        undefined,
        () => chooseTheme("system"),
        theme !== "system",
      ),
      ...PALETTES.flatMap((p) =>
        action(`Palette: ${p.name}`, undefined, () => choosePalette(p.id), palette !== p.id),
      ),
      ...GROUP_OPTIONS.flatMap(([key, label]) =>
        action(
          `Group by: ${label}`,
          undefined,
          () => setGroupBy(key),
          !noFolder && (view === "grid" || view === "list") && groupBy !== key,
        ),
      ),
      ...action("Reopen closed tab", hintFor("tabReopen"), reopenTab, closedTabs.length > 0),
      ...action("Settings", hintFor("settings"), () => showScreen(SETTINGS_PATH)),
      ...action("Keyboard shortcuts", hintFor("shortcuts"), () => (shortcutsOpen = true)),
      ...action("Help", hintFor("help"), () => (helpOpen = true)),
      ...action("About Folio", undefined, () => (aboutOpen = true)),
      ...action(bin, "", () => navigate(BIN_PATH)),
      ...action("Storage breakdown", "", () => {
        storageStart = "";
        showScreen(STORAGE_PATH);
      }),
      ...action("Plugins", "", () => showScreen(PLUGINS_PATH)),
      ...action("All tags", "", () => showScreen(TAGS_PATH)),
      ...action("Clean up large and old files", "", () => {
        openCleanup("large");
      }),
      ...action("Clean up unfinished copies", "", () => {
        openCleanup("partials");
      }),
      ...action("Find duplicate files", "", () => {
        openCleanup("duplicates");
      }),
      ...action("Clean up old downloads", "", () => {
        openCleanup("downloads");
      }),
      ...action("Scan this folder for sizes", "", startScan, !scanning && !noFolder),
      ...action("Cancel the size scan", "", () => scanCancel(), scanning),
    ];
    return [...Object.values(places), ...actions];
  }

  function openPalette() {
    paletteItems = buildPalette();
    paletteOpen = true;
    refreshHistory();
  }

  function chooseTheme(t: Theme) {
    theme = t;
    setTheme(t);
  }

  function choosePalette(p: ColorPalette) {
    palette = p;
    setPalette(p);
  }

  function chooseAccent(a: Accent) {
    accent = a;
    setAccent(a);
  }

  // ---- Quick Look ----

  /** The file being previewed, by path so a refresh doesn't change what is shown. */
  let look = $state<string | null>(null);
  /** The PDFs the PDF tools dialog works on, while it is open. */
  let pdfTools = $state<Entry[] | null>(null);

  /** The picture the image tools dialog works on, while it is open. */
  let imageTools = $state<Entry | null>(null);
  const isEditable = (e: Entry) => !e.isDir && editableImage(e.name);

  const isPdf = (e: Entry) => !e.isDir && previewKind(e.name, false) === "pdf";
  /** The selected PDFs if there are several, else the one previewed or selected. */
  function openPdfTools(fallback?: Entry) {
    const chosen = selected().filter(isPdf);
    // A previewed file that is not in the selection is the one meant, not the selection.
    const previewed = fallback && isPdf(fallback) ? fallback : null;
    const usesSelection = chosen.length >= 2 && (!previewed || selection.has(previewed.path));
    const pdfs = usesSelection ? chosen : previewed ? [previewed] : chosen;
    if (pdfs.length) pdfTools = pdfs;
  }
  let lookIndex = $derived(look ? visible.findIndex((e) => e.path === look) : -1);

  // The file went away (deleted, or another folder opened): nothing left to preview.
  $effect(() => {
    if (look && lookIndex < 0) look = null;
  });

  function openQuickLook() {
    const at =
      cursor >= 0 && selection.has(visible[cursor]?.path)
        ? cursor
        : visible.findIndex((e) => selection.has(e.path));
    if (at >= 0) look = visible[at].path;
  }

  /** Moves the preview (and the selection with it) to the next or previous item. */
  function lookStep(delta: number) {
    const to = Math.min(visible.length - 1, Math.max(0, lookIndex + delta));
    if (to === lookIndex) return;
    selectOnly(to);
    fileView?.scrollToIndex(to);
    look = visible[to].path;
  }

  function lookKey(e: KeyboardEvent) {
    // The registry says which keys are Quick Look's: none with Ctrl or Alt.
    const found = matchShortcut(e, "look");
    if (!found) return;
    // Holding Space (the key that opened it) must not close it again straight away.
    if (e.repeat && found.id === "lookClose") {
      e.preventDefault();
      return;
    }
    if (found.id === "lookClose") look = null;
    else lookStep(e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 1);
    e.preventDefault();
  }

  // ---- Context menu ----

  /** Folio's own menu, while one is open. */
  let menu = $state<{ items: MenuItem[]; x: number; y: number } | null>(null);
  /** Bumped on every menu open or close so async clipboard checks never overwrite a newer menu. */
  let menuGen = 0;

  function openMenu(items: MenuItem[], x: number, y: number) {
    menuGen++;
    menu = { items, x, y };
  }

  function closeMenu() {
    menuGen++;
    menu = null;
  }

  function openTabMenu(index: number, e: MouseEvent) {
    const tab = tabs[index];
    if (!tab) return;
    const isFolder = !placeOf(tab.path);
    openMenu(
      [
        { label: "Duplicate tab", icon: "copy", run: () => duplicateTab(index) },
        {
          label: "Reopen closed tab",
          icon: "refresh",
          hint: hintFor("tabReopen"),
          disabled: closedTabs.length === 0,
          run: reopenTab,
        },
        "separator",
        {
          label: "Close tab",
          icon: "x",
          hint: hintFor("tabClose"),
          run: () => closeTab(index),
        },
        {
          label: "Close other tabs",
          disabled: tabs.length <= 1,
          run: () => closeOtherTabs(index),
        },
        {
          label: "Close tabs to the right",
          disabled: index >= tabs.length - 1,
          run: () => closeTabsToRight(index),
        },
        ...(tabs.length > 1
          ? [
              "separator" as const,
              {
                label: "Move to new window",
                icon: "externalLink" as const,
                run: () => detachTab(index, e.screenX - 120, e.screenY - 20),
              },
            ]
          : []),
        ...(isFolder
          ? [
              "separator" as const,
              {
                label: "Copy folder path",
                icon: "link" as const,
                run: () => copyAsText([tab.path], "path"),
              },
              {
                label: "Open in terminal",
                icon: "terminal" as const,
                run: () => terminalIn(tab.path),
              },
            ]
          : []),
      ],
      e.clientX,
      e.clientY,
    );
  }

  function openFavoriteMenu(favPath: string, e: MouseEvent) {
    openMenu(
      [
        { label: "Open in new tab", icon: "plus", run: () => openTab(favPath, true) },
        { label: "Open in terminal", icon: "terminal", run: () => terminalIn(favPath) },
        { label: "Copy path", icon: "link", run: () => copyAsText([favPath], "path") },
      ],
      e.clientX,
      e.clientY,
    );
  }

  async function ejectVolume(drivePath: string) {
    const prefix = drivePath.replace(/[\\/]+$/, "").toLowerCase();
    const isOnDrive = (p: string) => {
      const lower = p.toLowerCase();
      return lower === prefix || lower.startsWith(`${prefix}\\`) || lower.startsWith(`${prefix}/`);
    };
    const fallback = startPath(home);
    // Close extra tabs pointing at this drive, and move the remaining active tab off it
    // so Folio releases directory watchers before the OS dismounts the volume.
    for (let i = tabs.length - 1; i >= 0; i--) {
      if (tabs.length > 1 && isOnDrive(tabs[i].path)) {
        closeTab(i);
      }
    }
    if (isOnDrive(path)) {
      await navigate(fallback);
    }
    if (settings.dualPane && isOnDrive(settings.secondPath)) {
      await sidePane?.navigate(fallback);
    }
    try {
      await ejectDrive(drivePath);
      driveSpaceChanged();
      notify(`Safely ejected ${drivePath.slice(0, 2)}`);
    } catch (e) {
      notify(String(e), true);
    }
  }

  function openDriveMenu(drivePath: string, e: MouseEvent) {
    const ejectable = driveSpace.drives.find((d) => d.path === drivePath)?.ejectable === true;
    openMenu(
      [
        { label: "Open in new tab", icon: "plus", run: () => openTab(drivePath, true) },
        {
          label: "Space breakdown",
          icon: "hardDrive",
          run: () => {
            storageStart = drivePath;
            storageRun++;
            showScreen(STORAGE_PATH);
          },
        },
        { label: "Copy path", icon: "link", run: () => copyAsText([drivePath], "path") },
        ...(ejectable
          ? [
              "separator" as const,
              { label: "Eject", icon: "eject" as const, run: () => ejectVolume(drivePath) },
            ]
          : []),
      ],
      e.clientX,
      e.clientY,
    );
  }

  async function recolorTag(id: number, color: string | null) {
    const err = await changeTag(() => tagRecolor(id, color));
    if (err) notify(err, true);
  }

  function openTagMenu(tag: Tag, e: MouseEvent) {
    const colorName = (c: string) => c[0].toUpperCase() + c.slice(1);
    openMenu(
      [
        { label: "Show tagged items", icon: "tag", run: () => openTagView(tag) },
        "separator",
        {
          label: "Rename tag…",
          icon: "edit",
          run: () => {
            editTagId = tag.id;
            showScreen(TAGS_PATH);
          },
        },
        {
          label: "Recolor tag",
          icon: "tag",
          submenu: TAG_COLORS.map((c) => ({
            label: colorName(c),
            checked: tag.color === c,
            run: () => {
              recolorTag(tag.id, c);
            },
          })),
        },
        "separator",
        {
          label: "Delete tag",
          icon: "trash",
          danger: true,
          disabled: tag.id <= 7,
          run: () => removeTag(tag.id),
        },
      ],
      e.clientX,
      e.clientY,
    );
  }

  function openBinMenu(e: MouseEvent) {
    openMenu(
      [
        { label: `Open ${bin}`, icon: "folderOpen", run: () => showScreen(BIN_PATH) },
        {
          label: `Empty ${bin}…`,
          icon: "trash",
          danger: true,
          run: () => {
            emptyBinAsk = true;
            showScreen(BIN_PATH);
          },
        },
      ],
      e.clientX,
      e.clientY,
    );
  }

  function openListHeaderMenu(e: MouseEvent) {
    const toggle = (key: OptionalColumn) => {
      const cur = settings.listColumns;
      const hidden = cur.hidden.includes(key)
        ? cur.hidden.filter((c) => c !== key)
        : [...cur.hidden, key];
      updateSettings({ listColumns: { ...cur, hidden } });
    };
    const hidden = settings.listColumns.hidden;
    openMenu(
      [
        {
          label: "Kind",
          checked: !hidden.includes("kind"),
          run: () => toggle("kind"),
        },
        {
          label: "Date modified",
          checked: !hidden.includes("modified"),
          run: () => toggle("modified"),
        },
        {
          label: "Size",
          checked: !hidden.includes("size"),
          run: () => toggle("size"),
        },
        "separator",
        {
          label: "Reset column widths",
          icon: "refresh",
          run: () =>
            updateSettings({
              listColumns: { ...settings.listColumns, widths: { ...DEFAULT_COL_WIDTHS } },
            }),
        },
      ],
      e.clientX,
      e.clientY,
    );
  }

  function openCrumbMenu(crumbPath: string, e: MouseEvent) {
    const pinned = isPinned(settings.pinnedFolders, crumbPath);
    openMenu(
      [
        { label: "Open in new tab", icon: "plus", run: () => openTab(crumbPath, true) },
        pinned
          ? {
              label: "Remove from Favorites",
              icon: "star",
              run: () => {
                unpinFolder(crumbPath);
                notify(`Removed ${pinName(crumbPath)} from Favorites`);
              },
            }
          : {
              label: "Add to Favorites",
              icon: "star",
              run: () => {
                pinFolders([crumbPath]);
                notify(`Added ${pinName(crumbPath)} to Favorites`);
              },
            },
        { label: "Open in terminal", icon: "terminal", run: () => terminalIn(crumbPath) },
        { label: "Copy path", icon: "link", run: () => copyAsText([crumbPath], "path") },
      ],
      e.clientX,
      e.clientY,
    );
  }

  /** The OS menu for `paths`: everything the shell offers, e.g. "Open with". */
  function nativeMenu(paths: string[], extended = false) {
    showContextMenu(paths, extended).catch((err) => notify(String(err), true));
  }

  function itemContextMenu(index: number, e: MouseEvent) {
    if (!selection.has(visible[index].path)) selectOnly(index);
    // Shift+right-click goes straight to the OS menu, as in Explorer.
    if (e.shiftKey) nativeMenu([...selection], true);
    else {
      menuGen++;
      menu = { items: itemMenu(), x: e.clientX, y: e.clientY };
    }
  }

  /** Clones selected files/folders in-place via the operations queue (auto-numbered, undoable). */
  async function duplicateSelection() {
    const picked = selected();
    if (!picked.length) return;
    // Skip items whose ancestor folder is also selected (possible in Tag/Smart/Search views).
    const dirs = picked.filter((e) => e.isDir).map((e) => e.path);
    const top = picked.filter((e) => !dirs.some((d) => d !== e.path && isInside(e.path, d)));
    const byParent: Record<string, string[]> = Object.create(null);
    for (const item of top) {
      const parent = parentOf(item.path);
      if (!parent) continue;
      (byParent[parent] ??= []).push(item.path);
    }
    for (const [parent, paths] of Object.entries(byParent)) {
      await transfer(paths, parent, true);
    }
  }

  /** Opens an item's containing folder and selects/scrolls to it (used from search, tags, smart folders). */
  async function revealInFolder(itemPath: string) {
    const parent = parentOf(itemPath);
    if (!parent) return;
    const opened = parent !== path ? await navigate(parent) : await load(parent);
    if (!opened) return;
    await tick();
    const idx = visible.findIndex((e) => e.path === itemPath);
    if (idx >= 0) {
      selectOnly(idx);
      fileView?.scrollToIndex(idx);
      fileView?.focusList();
    }
  }

  /** Opens a folder in the second pane, showing the second pane if it is hidden. */
  function openInOtherPane(folderPath: string) {
    updateSettings({ dualPane: true, secondPath: folderPath });
  }

  /** Opens the folder background menu synchronously, then enables Paste if the OS clipboard has files. */
  function openBackgroundMenu(x: number, y: number) {
    const gen = ++menuGen;
    const target = path;
    const shelfReady = shelf.some((i) => i.exists);
    menu = { items: backgroundMenu(shelfReady), x, y };
    if (!shelfReady) {
      clipboardHasFiles()
        .then((hasFiles) => {
          if (gen === menuGen && menu && !noFolder && path === target && hasFiles) {
            menu = { items: backgroundMenu(true), x, y };
          }
        })
        .catch(() => {});
    }
  }

  function backgroundContextMenu(e: MouseEvent) {
    selection.clear();
    anchor = cursor = -1;
    // A tag's items are in many folders: there is no folder to act on.
    if (noFolder) return;
    if (e.shiftKey) {
      nativeMenu([path], true);
      return;
    }
    openBackgroundMenu(e.clientX, e.clientY);
  }

  function colorTagDots() {
    return tagDefs
      .filter((t) => t.id <= 7)
      .map((t) => ({
        id: t.id,
        name: t.name,
        color: tagColor(t.color),
        state: tagState[t.id] ?? ("none" as const),
        run: () => toggleTag(t.id),
      }));
  }

  function itemMenu(): MenuItem[] {
    const picked = selected();
    const one = picked.length === 1 ? picked[0] : null;
    const dots = colorTagDots();
    return [
      ...(one
        ? [
            {
              label: "Open",
              icon: "externalLink" as const,
              hint: hintFor("open"),
              run: () => open(one),
            },
            ...(one.isDir
              ? []
              : [
                  {
                    label: "Quick Look",
                    icon: "eye" as const,
                    hint: "Space",
                    run: () => (look = one.path),
                  },
                ]),
            ...(one.isDir
              ? [
                  {
                    label: "Open in new tab",
                    icon: "plus" as const,
                    run: () => openTab(one.path, true),
                  },
                  {
                    label: "Open in other pane",
                    icon: "dualPane" as const,
                    run: () => openInOtherPane(one.path),
                  },
                  {
                    label: "Open in terminal",
                    icon: "terminal" as const,
                    run: () => terminalIn(one.path),
                  },
                  isPinned(settings.pinnedFolders, one.path)
                    ? {
                        label: "Remove from Favorites",
                        icon: "star" as const,
                        run: () => {
                          unpinFolder(one.path);
                          notify(`Removed ${one.name} from Favorites`);
                        },
                      }
                    : {
                        label: "Add to Favorites",
                        icon: "star" as const,
                        run: () => {
                          pinFolders([one.path]);
                          notify(`Added ${one.name} to Favorites`);
                        },
                      },
                ]
              : []),
            ...(resultView || search
              ? [
                  {
                    label: "Reveal in folder",
                    icon: "folderOpen" as const,
                    run: () => revealInFolder(one.path),
                  },
                ]
              : []),
            "separator" as const,
          ]
        : []),
      { label: "Cut", icon: "scissors", hint: hintFor("cut"), run: cutSelection },
      { label: "Copy", icon: "copy", hint: hintFor("copy"), run: copySelection },
      {
        label: "Duplicate",
        icon: "copy",
        hint: hintFor("duplicate"),
        run: duplicateSelection,
      },
      {
        label: "Copy as…",
        icon: "link",
        submenu: [
          {
            label: "Copy path",
            hint: hintFor("copyPath"),
            run: () => copyAsText(activePaths(), "path"),
          },
          {
            label: "Copy name",
            run: () => copyAsText(activePaths(), "name"),
          },
          {
            label: "Copy parent path",
            run: () => copyAsText(activePaths(), "parent"),
          },
        ],
      },
      ...(one && !one.isDir
        ? [{ label: "Copy SHA-256", icon: "hash" as const, run: () => copySha256(one.path) }]
        : []),
      ...compareItems(picked),
      ...(one
        ? [{ label: "Rename", icon: "edit" as const, hint: "F2", run: () => (renaming = one.path) }]
        : []),
      ...(picked.length > 1
        ? [{ label: "Rename…", icon: "edit" as const, hint: "F2", run: () => (bulkOpen = true) }]
        : []),
      ...(dots.length ? ["separator" as const, { tags: dots, label: "Color tags" }] : []),
      { label: "Tags…", icon: "tag", run: () => (tagsOpen = true) },
      ...(noFolder
        ? []
        : [{ label: "Compress to ZIP", icon: "archive" as const, run: compressSelection }]),
      ...(picked.some(isArchive)
        ? [{ label: "Extract", icon: "archive" as const, run: extractSelection }]
        : []),
      ...(one && isTagsFile(one)
        ? [{ label: "Import tags", icon: "tag" as const, run: () => importTags(one) }]
        : []),
      ...(picked.some(isPdf)
        ? [
            {
              label: "PDF tools…",
              icon: "fileText" as const,
              run: () => openPdfTools(one ?? undefined),
            },
          ]
        : []),
      ...(one && isEditable(one)
        ? [{ label: "Image tools…", icon: "image" as const, run: () => (imageTools = one) }]
        : []),
      {
        label: "Inspect",
        icon: "panelRight",
        hint: hintFor("inspector"),
        run: () => updateSettings({ showInspector: true }),
      },
      {
        label: `Move to ${bin}`,
        icon: "trash",
        hint: hintFor("trash"),
        danger: true,
        run: trashSelected,
      },
      "separator",
      { label: "More options", icon: "moreHorizontal", run: () => nativeMenu([...selection]) },
      ...pluginItems(),
    ];
  }

  function backgroundMenu(canPaste = true): MenuItem[] {
    const sort = tabs[active]?.sort ?? DEFAULT_SORT;
    return [
      { label: "New folder", icon: "folderPlus", hint: hintFor("newFolder"), run: newFolder },
      { label: "New text file", icon: "filePlus", run: () => newFile() },
      { label: "New Markdown file", icon: "fileText", run: () => newFile("New file.md") },
      {
        label: "Paste",
        icon: "clipboard",
        hint: hintFor("paste"),
        disabled: !canPaste,
        run: paste,
      },
      "separator",
      {
        label: "Sort by",
        icon: "sort",
        submenu: [
          {
            label: "Name",
            checked: sort.key === "name",
            run: () => setSort("name", sort.key === "name" ? sort.desc : false),
          },
          {
            label: "Date modified",
            checked: sort.key === "modified",
            run: () => setSort("modified", sort.key === "modified" ? sort.desc : true),
          },
          {
            label: "Size",
            checked: sort.key === "size",
            run: () => setSort("size", sort.key === "size" ? sort.desc : true),
          },
          {
            label: "Kind",
            checked: sort.key === "kind",
            run: () => setSort("kind", sort.key === "kind" ? sort.desc : false),
          },
          "separator",
          {
            label: "Ascending",
            checked: !sort.desc,
            run: () => setSort(sort.key, false),
          },
          {
            label: "Descending",
            checked: sort.desc,
            run: () => setSort(sort.key, true),
          },
        ],
      },
      ...(view === "grid" || view === "list"
        ? [
            {
              label: "Group by",
              icon: "layers" as const,
              submenu: GROUP_OPTIONS.map(([key, label]) => ({
                label,
                checked: groupBy === key,
                run: () => setGroupBy(key),
              })),
            },
          ]
        : []),
      {
        label: "View",
        icon: "grid",
        submenu: [
          { label: "Grid", checked: view === "grid", run: () => setView("grid") },
          { label: "List", checked: view === "list", run: () => setView("list") },
          { label: "Columns", checked: view === "columns", run: () => setView("columns") },
          { label: "Gallery", checked: view === "gallery", run: () => setView("gallery") },
        ],
      },
      {
        label: "Show hidden files",
        checked: settings.showHidden,
        hint: hintFor("hidden"),
        run: () => updateSettings({ showHidden: !settings.showHidden }),
      },
      "separator",
      { label: "Refresh", icon: "refresh", run: () => refresh() },
      {
        label: "Select all",
        icon: "checkSquare",
        hint: hintFor("selectAll"),
        run: () => selectRange(0, visible.length - 1),
      },
      {
        label: "Copy folder path",
        icon: "link",
        run: () => copyAsText([path], "path"),
      },
      "separator",
      ...compareItems([]),
      { label: "Open in terminal", icon: "terminal", run: () => terminalIn(path) },
      { label: "More options", icon: "moreHorizontal", run: () => nativeMenu([path]) },
    ];
  }

  /** Suppress the webview's own menu everywhere except text fields. */
  function oncontextmenu(e: MouseEvent) {
    if ((e.target as HTMLElement).tagName !== "INPUT") e.preventDefault();
  }

  // ---- Benchmarks (opt-in, see docs/PERFORMANCE.md) ----

  async function runBench(dirs: string[]) {
    const viewBefore = tabs[active]?.view ?? null;
    for (const dir of dirs) {
      let t = performance.now();
      const count = (await listDir(dir)).length;
      const listMs = (performance.now() - t).toFixed(1);
      // A folder named photos-* is for the gallery: only the gallery is run on it, so the
      // shell has not drawn its pictures in another view first. Other folders hold no pictures.
      const pictures = /photos-/i.test(dir);
      for (const v of (pictures ? ["gallery"] : ["grid", "list"]) as View[]) {
        await navigate(home);
        setView(v);
        await nextPaint();
        t = performance.now();
        await navigate(dir);
        await nextPaint();
        const openMs = (performance.now() - t).toFixed(1);
        const el = fileView!.scrollElement();
        // The gallery's filmstrip scrolls sideways, and has its own checks: a held arrow key,
        // and whether any picture is left on the plain icon once the movement stops.
        const axis = v === "gallery" ? "x" : "y";
        const scroll = await measureScroll(el, 600, 60, axis);
        const afterScroll = v === "gallery" ? await settleTiles(el) : null;
        const jumpMs = await measureJumps(el, undefined, axis);
        let gallery = "";
        if (afterScroll) {
          // Dragging the scrollbar to the middle and to the end: once each stops, no tile may
          // be left without its picture.
          let afterJump = 0;
          for (const at of [0.5, 1]) {
            await jumpTo(el, at, axis);
            afterJump = Math.max(afterJump, (await settleTiles(el)).unpainted);
          }
          const held = await measureArrowHold();
          const afterHold = await settleTiles(el);
          gallery =
            `	arrowFps=${held.avgFps}	arrowP95Ms=${held.p95Ms}	arrowMaxMs=${held.maxMs}` +
            `	arrowSlow=${held.slow}/${held.frames}	unpaintedAfterScroll=${afterScroll.unpainted}` +
            `	scrollSettleMs=${afterScroll.waitedMs}	unpaintedAfterJump=${afterJump}` +
            `	unpaintedAfterHold=${afterHold.unpainted}/${afterHold.tiles}	settleMs=${afterHold.waitedMs}`;
        }
        await perfReport(
          `bench	items=${count}	view=${v}	listMs=${listMs}	openMs=${openMs}	avgFps=${scroll.avgFps}` +
            `	p95Ms=${scroll.p95Ms}	maxMs=${scroll.maxMs}	slow=${scroll.slow}/${scroll.frames}	jumpMaxMs=${jumpMs}${gallery}`,
        );
      }
    }
    if (tabs[active]) tabs[active].view = viewBefore;
    await navigate(home);
    await nextPaint();
    await perfReport("bench-done");
  }

  // ---- Keyboard ----

  type Action = () => unknown;
  const ignore: Action = () => {};

  function goUp() {
    if (resultView || search) {
      searchOpen = false;
      load(path);
      return;
    }
    const up = parentOf(path);
    if (up) navigate(up);
  }

  function copySelection() {
    shelfMark("copy");
  }

  function cutSelection() {
    shelfMark("cut");
  }

  let checksumCopy = $state<ChecksumCopy>();
  const copySha256 = (file: string) => checksumCopy?.start(file);

  /** The one selected file of whichever pane has the keyboard; null for anything else. */
  const activeFile = (picked: Entry[]) => {
    const list = sideActive ? (sidePane?.selectedEntries() ?? []) : picked;
    return list.length === 1 && !list[0].isDir ? list[0].path : null;
  };

  /** Puts the items' paths, names or parent folders on the system clipboard, as text. */
  async function copyAsText(paths: string[], kind: CopyKind) {
    if (!paths.length) return;
    const text = clipboardText(paths, kind, onWindows());
    try {
      await navigator.clipboard.writeText(text);
      notify(copiedMessage(text, kind));
    } catch {
      notify("Could not copy to the clipboard", true);
    }
  }

  /** The selected items' paths, from whichever pane has the keyboard. */
  const activePaths = (picked?: Entry[]) =>
    sideActive ? (sidePane?.selectedPaths() ?? []) : (picked ?? selected()).map((e) => e.path);

  /** Esc clears the selection; the shelf keeps its items. */
  function clearSelectionAndClipboard() {
    selection.clear();
  }

  /** The menu key and Shift+F10: opens at the selected item, else the folder background. */
  async function keyboardContextMenu(shift: boolean) {
    if (!selection.size) {
      if (noFolder) return;
      const pane = document.querySelector(".scroller")?.getBoundingClientRect();
      openBackgroundMenu((pane?.left ?? 0) + 16, (pane?.top ?? 0) + 16);
      return;
    }
    if (shift) {
      nativeMenu([...selection], true);
      return;
    }
    // Open at the cursor row; the list is virtualized, so bring it into view first.
    const row = cursor >= 0 && selection.has(visible[cursor]?.path) ? cursor : -1;
    if (row >= 0) {
      fileView?.scrollToIndex(row);
      await tick();
    }
    const at = document.querySelector<HTMLElement>("[role=option][aria-selected=true]");
    const box = at?.getBoundingClientRect();
    menu = { items: itemMenu(), x: (box?.left ?? 0) + 16, y: (box?.bottom ?? 0) - 8 };
  }

  /**
   * What each shortcut does. The registry in `$lib/shortcuts` says which key press is which
   * shortcut; the type insists on a handler for every one of them. A handler returns what to
   * run, or null when the shortcut doesn't apply right now (nothing selected, say).
   */
  const keyHandlers: Record<ScopeId<"tabs" | "files">, (e: KeyboardEvent) => Action | null> = {
    // Tabs: these work everywhere, including while a text field has focus.
    settings: () => () => showScreen(SETTINGS_PATH),
    // The toolbar draws the inspector button only where an inspector shows (folders, the bin).
    panes: (e) => (e.repeat || place ? ignore : togglePanes),
    paneSwitch: (e) => (e.repeat || !showSide ? ignore : switchPane),
    inspector: () =>
      inspectorAvailable
        ? () => updateSettings({ showInspector: !settings.showInspector })
        : ignore,
    palette: (e) =>
      renaming || (e.target as HTMLElement).tagName === "INPUT" ? ignore : openPalette,
    goTo: () => () => !noFolder && toolbar?.edit(),
    search: () => openSearch,
    shortcuts: () => () => (shortcutsOpen = true),
    help: () => () => (helpOpen = true),
    // Held-down Ctrl+T / Ctrl+W must not open or close tabs in a burst.
    tabNew: (e) => (!restored || e.repeat ? ignore : () => openTab(startPath(home))),
    tabReopen: (e) => (!restored || e.repeat || !closedTabs.length ? ignore : reopenTab),
    tabClose: (e) => (!restored || e.repeat ? ignore : () => closeTab(active)),
    tabCycle: (e) => () => cycleTab(e.shiftKey ? -1 : 1),
    tabPage: (e) => () => cycleTab(e.key === "PageDown" ? 1 : -1),
    tabGo: (e) => {
      // Ctrl+9 is always the last tab, as in browsers.
      const last = tabs.length - 1;
      return () => activate(e.key === "9" ? last : Math.min(Number(e.key) - 1, last));
    },

    // Files and moving around: on the file list.
    back: () => goBack,
    forward: () => goForward,
    up: () => goUp,
    upBackspace: () => goUp,
    newFolder: () => newFolder,
    // The size of the grid's tiles. In another view the keys do nothing, and the webview's own
    // page zoom, which would resize the whole window, stays off.
    gridBigger: () => () => fileView?.zoomGrid?.(1),
    gridSmaller: () => () => fileView?.zoomGrid?.(-1),
    gridReset: () => () => fileView?.zoomGrid?.(0),
    // Copy to the other pane; Shift moves. Nothing selected, nothing to send.
    toOther: (e) =>
      showSide && selection.size && !e.repeat
        ? () => sendToOther([...selection], !e.shiftKey, false)
        : ignore,
    // Paste a few of the shelf's items: open the panel to pick them.
    shelf: () => () => (shelfOpen = !shelfOpen),
    // Holding the key must not undo one operation after another.
    undo: (e) => (e.repeat ? null : () => stepHistory(false)),
    redo: (e) => (e.repeat ? null : () => stepHistory(true)),
    selectAll: () => () => selectRange(0, visible.length - 1),
    copy: () => (selection.size ? copySelection : null),
    duplicate: (e) => (selection.size && !e.repeat ? duplicateSelection : null),
    cut: () => (selection.size ? cutSelection : null),
    copyPath: () => (selection.size ? () => copyAsText(activePaths(), "path") : null),
    paste: () => paste,
    hidden: () => () => updateSettings({ showHidden: !settings.showHidden }),
    move: (e) => {
      const shift = e.shiftKey;
      const inColumns = view === "columns" && !resultView && !search && !place;
      // The gallery's strip runs left to right, so its keys move one item at a time. Where it is
      // not shown (a search, a tag view) the items are in a grid.
      const inGallery = view === "gallery" && !resultView && !search;
      const grid = view === "grid" || (view === "gallery" && !inGallery);
      const row = grid ? (fileView?.columns() ?? 1) : 1;
      switch (e.key) {
        case "ArrowDown":
          return () => moveCursor(row, shift);
        case "ArrowUp":
          return () => moveCursor(-row, shift);
        case "ArrowRight":
          if (treeEnabled && !shift) {
            const here = cursor >= 0 ? visible[cursor] : null;
            if (here?.isDir) {
              if (!expanded.has(here.path)) return () => void toggleExpand(here);
              const next = visible[cursor + 1];
              if (next && treeParents[next.path] === here.path) return () => moveCursor(1, false);
            }
            return null;
          }
          if (inColumns) {
            // Into the folder the cursor is on, as in Finder.
            const here = cursor >= 0 ? visible[cursor] : null;
            return here?.isDir && !shift ? () => goSelect(here.path, null) : null;
          }
          return grid || inGallery ? () => moveCursor(1, shift) : null;
        case "ArrowLeft":
          if (treeEnabled && !shift) {
            const here = cursor >= 0 ? visible[cursor] : null;
            if (here?.isDir && expanded.has(here.path)) return () => void toggleExpand(here);
            const parentPath = here ? treeParents[here.path] : undefined;
            if (parentPath) {
              const idx = visible.findIndex((item) => item.path === parentPath);
              if (idx >= 0) return () => selectOnly(idx);
            }
            return null;
          }
          if (inColumns) {
            const up = parentOf(path);
            return up && !shift ? () => goSelect(up, path) : null;
          }
          return grid || inGallery ? () => moveCursor(-1, shift) : null;
      }
      return null;
    },
    ends: (e) => () => moveCursor(e.key === "Home" ? -visible.length : visible.length, e.shiftKey),
    open: () => (cursor >= 0 ? () => open(visible[cursor]) : null),
    quickLook: () => (selection.size ? openQuickLook : null),
    // The colour tags, in the order of their keys. Held down, it must not flip the tag on and off.
    tag: (e) => {
      if (e.shiftKey || e.altKey || !selection.size) return null;
      return e.repeat ? ignore : () => toggleTag(Number(e.key));
    },
    rename: () => {
      if (selection.size > 1 && !noFolder) return () => (bulkOpen = true);
      return cursor >= 0 ? () => (renaming = visible[cursor].path) : null;
    },
    trash: () => trashSelected,
    menu: (e) => () => keyboardContextMenu(e.key === "F10" ? false : e.shiftKey),
    clear: () => clearSelectionAndClipboard,
  };

  /** The commands the macOS menu can run, each with no key press to read. */
  const MENU_IDS = new Set<string>([
    ...["settings", "palette", "goTo", "search", "shortcuts", "help", "inspector"],
    ...["panes", "paneSwitch", "tabNew", "tabClose", "newFolder", "open", "quickLook", "rename"],
    ...["trash", "back", "forward", "up", "hidden", "copy", "cut", "paste", "selectAll"],
    ...["undo", "redo"],
  ]);

  /**
   * A command picked in the macOS app menu. It runs the handler of the shortcut with that id
   * under the same rules as its keys: nothing behind a dialog or Quick Look, and the commands
   * for files not while renaming or on a screen that isn't a list of files. In a text field
   * the editing commands act on the text instead.
   */
  async function runMenuAction(id: string) {
    if (!MENU_IDS.has(id) || !(id in keyHandlers)) return;
    if (dialogOpen() || look) return;
    const field = document.activeElement;
    const typing = field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement;
    const everywhere = SHORTCUTS.some((s) => s.id === id && s.scope === "tabs");
    if (typing) {
      if (id === "paste") {
        const text = await navigator.clipboard.readText().catch(() => "");
        field.setRangeText(text, field.selectionStart ?? 0, field.selectionEnd ?? 0, "end");
        field.dispatchEvent(new Event("input", { bubbles: true }));
      } else if (["copy", "cut", "selectAll", "undo", "redo"].includes(id)) {
        document.execCommand(id);
      }
      if (!everywhere) return;
    } else if (!everywhere && (renaming || sideActive || (place && !inBin))) return;
    const stand = {
      key: "",
      shiftKey: false,
      altKey: false,
      repeat: false,
      target: field ?? document.body,
    };
    keyHandlers[id as keyof typeof keyHandlers](stand as unknown as KeyboardEvent)?.();
  }

  /** Tab shortcuts. They work everywhere, including while a text field has focus. */
  function tabShortcut(e: KeyboardEvent): Action | null {
    const found = matchShortcut(e, "tabs");
    return found ? keyHandlers[found.id](e) : null;
  }

  /** File list shortcuts. */
  function fileShortcut(e: KeyboardEvent): Action | null {
    const found = matchShortcut(e, "files");
    return found ? keyHandlers[found.id](e) : null;
  }

  /** Whether a dialog is open: it handles its own keys, and nothing behind it may act. */
  function dialogOpen(): boolean {
    return !!(
      asking ||
      menu ||
      askCrash ||
      tourOpen ||
      pdfTools ||
      imageTools ||
      tagsOpen ||
      smartDialog ||
      workspaceDialog ||
      comparing ||
      aboutOpen ||
      shortcutsOpen ||
      helpOpen ||
      !!notesVersion ||
      bulkOpen ||
      paletteOpen
    );
  }

  /** Opt-in Vim navigation (`j/k/h/l`, `gg`/`G`, `/`) when enabled in Settings. */
  let vimPendingG = false;
  let vimGTimer: ReturnType<typeof setTimeout> | undefined;

  function clearVimG() {
    vimPendingG = false;
    clearTimeout(vimGTimer);
  }

  function vimShortcut(e: KeyboardEvent): Action | null {
    if (!settings.vimNavigation || e.ctrlKey || e.metaKey || e.altKey) return null;
    const hit = matchVimKey(e.key, e.shiftKey, vimPendingG);
    if (!hit) {
      if (vimPendingG) clearVimG();
      return null;
    }
    if (hit.kind === "wait-g") {
      return () => {
        vimPendingG = true;
        clearTimeout(vimGTimer);
        vimGTimer = setTimeout(() => (vimPendingG = false), 600);
      };
    }
    clearVimG();
    const inColumns = view === "columns" && !resultView && !search && !place;
    const inGallery = view === "gallery" && !resultView && !search;
    const grid = view === "grid" || (view === "gallery" && !inGallery);
    const row = grid ? (fileView?.columns() ?? 1) : 1;
    switch (hit.kind) {
      case "down":
        return () => moveCursor(row, hit.extend);
      case "up":
        return () => moveCursor(-row, hit.extend);
      case "top":
        return () => moveCursor(-visible.length, hit.extend);
      case "bottom":
        return () => moveCursor(visible.length, hit.extend);
      case "filter":
        return !place && !resultView ? openSearch : null;
      case "left":
        if (treeEnabled) {
          const here = cursor >= 0 ? visible[cursor] : null;
          if (here?.isDir && expanded.has(here.path)) return () => void toggleExpand(here);
          const parentPath = here ? treeParents[here.path] : undefined;
          if (parentPath) {
            const idx = visible.findIndex((item) => item.path === parentPath);
            if (idx >= 0) return () => selectOnly(idx);
          }
        }
        if (inColumns) {
          const up = parentOf(path);
          return up ? () => goSelect(up, path) : null;
        }
        return grid || inGallery ? () => moveCursor(-1, false) : goUp;
      case "right":
        if (treeEnabled) {
          const here = cursor >= 0 ? visible[cursor] : null;
          if (here?.isDir) {
            if (!expanded.has(here.path)) return () => void toggleExpand(here);
            const next = visible[cursor + 1];
            if (next && treeParents[next.path] === here.path) return () => moveCursor(1, false);
          }
        }
        if (inColumns) {
          const here = cursor >= 0 ? visible[cursor] : null;
          return here?.isDir ? () => goSelect(here.path, null) : null;
        }
        if (grid || inGallery) return () => moveCursor(1, false);
        return cursor >= 0 ? () => open(visible[cursor]) : null;
    }
  }

  function onkeydown(e: KeyboardEvent) {
    // The webview would reload the page, losing every tab and its state.
    if (e.key === "F5") e.preventDefault();
    if (dialogOpen()) return;
    if (look) {
      // Quick Look owns the keyboard, but the audio and video controls keep Space and the
      // arrows (play, seek, volume).
      if (!(e.target as HTMLElement).closest?.("audio, video")) lookKey(e);
      else if (e.key === "Escape") lookKey(e);
      return;
    }
    const target = e.target as HTMLElement;
    const typing =
      target.tagName === "INPUT" ||
      target.tagName === "TEXTAREA" ||
      target.tagName === "SELECT" ||
      target.isContentEditable;
    // File shortcuts don't apply while renaming or typing, or on a keyboard-focused tab
    // (it handles its own keys).
    // On Storage, Cleanup and Settings only Alt+arrows, for history, still reach the list.
    const fileKeys =
      !renaming &&
      !sideActive &&
      (!place || inBin || (e.altKey && e.key.startsWith("Arrow"))) &&
      !typing &&
      !target.closest?.("[role=tablist]");
    const action = tabShortcut(e) ?? (fileKeys ? (fileShortcut(e) ?? vimShortcut(e)) : null);
    if (!action) return;
    e.preventDefault();
    action();
  }

  onMount(() => {
    // Another window changed the theme, palette, or accent: follow it.
    const stopTheme = onThemeChange((t) => {
      theme = t;
      applyTheme(t);
    });
    const stopPalette = onPaletteChange((p) => {
      palette = p;
      applyPalette(p);
    });
    const stopAccent = onAccentChange((a) => {
      accent = a;
      applyAccent(a);
    });
    const unlistenQueue = onQueueUpdate(onJobUpdate);
    const unlistenScan = onScanDone((d) => {
      scanning = false;
      loadFolderSizes(path);
      if (d.error) notify(`Scan failed: ${d.error}`, true);
      else if (d.cancelled) notify("Scan cancelled");
      else {
        const done = `Scanned ${plural(d.files, "file")}, ${formatSize(d.bytes)}${d.fast ? " (fast scan)" : ""}`;
        // A fast scan that fell back still scanned: say why it was the slow way.
        notify(d.note ? `${done}. Fast scan was not used: ${d.note}` : done);
      }
    });
    const unlistenMenu = onMenuAction(runMenuAction);
    // Folders the system hands to Folio (see Settings): each opens in a tab of its own.
    const unlistenFolders = onOpenFolders((folders) => {
      for (const folder of folders) openTab(folder);
    });
    const unlistenBlocked = onCloseBlocked(() =>
      notify("Operations are still running. Wait for them, or cancel them, before closing.", true),
    );
    // When a directory changes while the window is hidden/minimized, remember it and refresh
    // once the window returns to the front instead of doing background work while collapsed.
    let dirtyDir: string | null = null;
    const unlisten = onDirChanged((changed) => {
      if (changed !== path || renaming) return;
      if (document.hidden) {
        dirtyDir = changed;
        return;
      }
      refresh();
    });
    // Flush pending tab changes before any close (button, Ctrl+W, Alt+F4, taskbar).
    const unlistenClose = getCurrentWindow().onCloseRequested(() => persistTabs());
    const unlistenDrop = getCurrentWebview().onDragDropEvent(({ payload }) => {
      const at = {
        x: "position" in payload ? payload.position.x / devicePixelRatio : 0,
        y: "position" in payload ? payload.position.y / devicePixelRatio : 0,
      };
      if (payload.type === "enter") {
        dragStarted(payload.paths);
        hoverAt(at);
      } else if (payload.type === "over") {
        hoverAt(at);
      } else if (payload.type === "drop") {
        const onBin = overBin(document.elementFromPoint(at.x, at.y));
        const dest = folderAt(payload.position) ?? dropFallback(at);
        const shelf = nativeFromShelf;
        nativeFromShelf = false;
        // Settle the trip first: the drop's own transfer then lands in the folder shown.
        dragEnded();
        // The bin takes no shelf item, and it is not a place to copy one into either.
        if (onBin) {
          if (!shelf) dropOnBin(payload.paths);
        } else if (dest) dropPaths(payload.paths, dest);
      } else {
        nativeFromShelf = false;
        dragEnded();
      }
    });
    setPluginNotifier((text) => notify(text));
    reloadPlugins();
    loadTagDefs();
    loadSmart();
    refreshHistory();
    loadWorkspaces();
    loadShelf();
    scanRunning().then(
      (running) => (scanning = running),
      () => {},
    );
    if (getCurrentWindow().label === "main") {
      crashState().then(
        (s) => {
          askCrash = s.consent === null;
          crashKnown = true;
        },
        () => (crashKnown = true),
      );
      // Well after first paint, so the check never competes with showing the folder.
      setTimeout(() => checkForUpdate(false), 15_000);
    }
    const unlistenWorkspaces = onWorkspacesChanged(loadWorkspaces);
    const onFocus = () => loadShelf();
    window.addEventListener("focus", onFocus);
    driveSpaceChanged();
    const stopWindowFront = watchWindowFront(
      () => {
        driveSpaceChanged();
        if (dirtyDir === path && !renaming) {
          dirtyDir = null;
          refresh();
        }
      },
      {
        onNativeFocus: (handler) =>
          getCurrentWindow().onFocusChanged(({ payload }) => handler(payload)),
      },
    );
    homeDir().then(async (h) => {
      home = h;
      const saved = await windowTabs().catch(() => null);
      tabs = saved
        ? saved.tabs.map((p, i) =>
            newTab(
              p,
              asView(saved.views?.[i]),
              saved.collapsed?.[i]?.split(",").filter(Boolean),
              parseSort(saved.sorts?.[i]),
            ),
          )
        : [newTab(startPath(h))];
      await activate(saved?.active ?? 0);
      restored = true;
      // Only the first window is asked for them; the others are opened from inside the app.
      if (getCurrentWindow().label === "main") {
        for (const folder of await launchFolders().catch(() => [])) openTab(folder);
      }
      // Benchmarks are optional; never let them break startup.
      const perf = await perfConfig().catch(() => null);
      if (perf?.enabled) {
        await nextPaint();
        // webviewMs: time since the page started loading, to split host vs webview startup.
        await perfReport(`first-paint\twebviewMs=${performance.now().toFixed(0)}`);
        if (perf.benchDirs.length) await runBench(perf.benchDirs);
      }
    });
    return () => {
      stopTheme();
      stopPalette();
      stopAccent();
      stopWindowFront();
      window.removeEventListener("focus", onFocus);
      unlisten.then((u) => u());
      unlistenQueue.then((u) => u());
      unlistenScan.then((u) => u());
      unlistenBlocked.then((u) => u());
      unlistenMenu.then((u) => u());
      unlistenFolders.then((u) => u());
      unlistenDrop.then((u) => u());
      unlistenClose.then((u) => u());
      unlistenWorkspaces.then((u) => u());
    };
  });
</script>

<!-- What an empty list says, laid over the view so its menu, band and drops still work. -->
{#snippet blank()}
  {#if !visible.length && path}
    <div class="blank">
      {#if unreadable}
        <EmptyState icon="folder" text="This folder can't be opened. Go back or pick another." />
      {:else if search}
        {#if searchFailed}
          <EmptyState icon="search" text="The search stopped on an error." />
        {:else if !search.running}
          <EmptyState icon="search" text="Nothing matches this search." />
        {/if}
      {:else if isQuickActive(quick) && entries.length}
        <EmptyState
          icon="folder"
          text="Nothing here matches the quick filters."
          action="Clear filters"
          onaction={() => {
            tagFilter = [];
            changeQuick(NO_QUICK_FILTER);
          }}
        />
      {:else if tagFilter.length && entries.length}
        <EmptyState
          icon="tag"
          text="No item here has all the chosen tags."
          action="Clear tags"
          onaction={() => (tagFilter = [])}
        />
      {:else if entries.length}
        <EmptyState
          icon="folder"
          text="Everything here is hidden."
          action="Show hidden items"
          onaction={() => updateSettings({ showHidden: true })}
        />
      {:else if resultView && "tag" in resultView}
        <EmptyState
          icon="tag"
          text="Nothing has this tag yet. Select files and press {hintFor('tag')} to add it."
          hint
        />
      {:else if resultView}
        <EmptyState icon="search" text="Nothing matches this smart folder right now." />
      {:else}
        <EmptyState
          icon="folder"
          text="This folder is empty. Drop files here or make one."
          action="New file"
          onaction={() => newFile()}
          hint
        />
      {/if}
    </div>
  {/if}
{/snippet}

<svelte:window
  {onkeydown}
  {oncontextmenu}
  onpointerdowncapture={leavePane}
  onfocusincapture={leavePane}
/>

<div class="app">
  <Sidebar
    {home}
    current={resultView ? "" : path}
    onnavigate={navigate}
    onopentab={(p) => openTab(p, true)}
    {dropTarget}
    {springPath}
    {springMs}
    collapsed={tabs[active]?.collapsed ?? []}
    ontogglesection={toggleSection}
    tags={tagDefs}
    activeTag={resultView && "tag" in resultView ? resultView.tag.id : null}
    ontag={openTagView}
    onalltags={() => showScreen(TAGS_PATH)}
    {smartFolders}
    activeSmart={resultView && "smart" in resultView ? resultView.smart.id : null}
    onsmart={openSmart}
    onsmartnew={() => (smartDialog = { folder: null })}
    onsmartmenu={(folder, e) => {
      menu = {
        x: e.clientX,
        y: e.clientY,
        items: [
          { label: "Edit…", run: () => (smartDialog = { folder }) },
          "separator",
          { label: "Delete smart folder", run: () => removeSmart(folder) },
        ],
      };
    }}
    {workspaces}
    {activeWorkspace}
    onworkspace={switchWorkspace}
    onworkspacenew={() => (workspaceDialog = { workspace: null })}
    onworkspacemenu={(ws, e) => {
      menu = {
        x: e.clientX,
        y: e.clientY,
        items: [
          { label: "Switch to workspace", run: () => switchWorkspace(ws) },
          { label: "Update with current tabs", run: () => updateWorkspace(ws) },
          { label: "Rename…", run: () => (workspaceDialog = { workspace: ws }) },
          "separator",
          { label: "Delete workspace", run: () => removeWorkspace(ws) },
        ],
      };
    }}
    onbin={() => navigate(BIN_PATH)}
    binShown={inBin}
    folderTint={(p) => tintOf(sideTags[p])}
    {pinSlot}
    onpindrag={(p) => {
      favDrag = p;
      dragOut([p]);
    }}
    onpinmenu={(p, e) => {
      const list = settings.pinnedFolders;
      const i = list.indexOf(p);
      openMenu(
        [
          { label: "Open in new tab", icon: "plus", run: () => openTab(p, true) },
          { label: "Open in terminal", icon: "terminal", run: () => terminalIn(p) },
          { label: "Copy path", icon: "link", run: () => copyAsText([p], "path") },
          "separator",
          {
            label: "Move up",
            disabled: i <= 0,
            run: () => {
              movePinned(p, -1);
              notify(`Moved ${pinName(p)} up: ${i} of ${list.length}`);
            },
          },
          {
            label: "Move down",
            disabled: i < 0 || i >= list.length - 1,
            run: () => {
              movePinned(p, 1);
              notify(`Moved ${pinName(p)} down: ${i + 2} of ${list.length}`);
            },
          },
          "separator",
          {
            label: "Remove from Favorites",
            icon: "star",
            run: () => {
              unpinFolder(p);
              notify(`Removed ${pinName(p)} from Favorites`);
            },
          },
        ],
        e.clientX,
        e.clientY,
      );
    }}
    onfavmenu={openFavoriteMenu}
    ondrivemenu={openDriveMenu}
    oneject={ejectVolume}
    ontagmenu={openTagMenu}
    onbinmenu={openBinMenu}
  />
  <main class="main">
    <TabBar
      tabs={tabList}
      {active}
      onselect={activate}
      onclose={closeTab}
      onnew={() => openTab(startPath(home))}
      {springPath}
      {springMs}
      onmove={moveTab}
      ondetach={detachTab}
      onmenu={openTabBarMenu}
      ontabmenu={openTabMenu}
      reserve={!settings.nativeFrame && !settings.showInspector}
    />
    <Toolbar
      bind:this={toolbar}
      {path}
      {view}
      onview={setView}
      canBack={back.length > 0}
      canForward={forward.length > 0}
      onback={goBack}
      onforward={goForward}
      onnavigate={navigate}
      {dropTarget}
      {springPath}
      {springMs}
      onsettings={() => showScreen(SETTINGS_PATH)}
      onsearch={openSearch}
      {searchOpen}
      resultLabel={resultView ? { name: resultView.name, smart: "smart" in resultView } : null}
      placeTitle={placeTitle(path)}
      {place}
      inspectorOpen={settings.showInspector}
      oninspector={() => updateSettings({ showInspector: !settings.showInspector })}
      panesOpen={showSide}
      onpanes={togglePanes}
      oncrumbmenu={openCrumbMenu}
    />
    <TagStoreWarning />
    {#if !noFolder && (chipTags.length || tagFilter.length)}
      <TagChips
        tags={chipTags}
        active={tagFilter}
        ontoggle={toggleFilter}
        onclear={() => (tagFilter = [])}
      />
    {/if}
    {#if !noFolder && (quickOpen || isQuickActive(quick))}
      <QuickFilters
        filter={quick}
        shown={visible.length}
        total={entries.length}
        anyActive={isQuickActive(quick) || tagFilter.length > 0}
        ontoggleKind={(k) => changeQuick(toggleKind(quick, k))}
        ondate={(r: DateRange) => changeQuick({ ...quick, date: quick.date === r ? null : r })}
        onlarge={() => changeQuick({ ...quick, large: !quick.large })}
        onclear={() => {
          tagFilter = [];
          changeQuick(NO_QUICK_FILTER);
        }}
        onclose={resetQuick}
      />
    {/if}
    {#if searchOpen && !place && !resultView}
      <SearchBar
        bind:this={searchBar}
        folder={path.split(/[\\/]/).filter(Boolean).pop() ?? path}
        status={search}
        onquery={runSearch}
        onstop={() => searchCancel(searchId).catch(() => {})}
        onclose={closeSearch}
      />
    {/if}
    <div class="panes">
      <div class="primary" class:active={!sideActive}>
        {#if place === "bin"}
          <BinView
            onrestored={() => refresh()}
            dropping={dropTarget === BIN_PATH}
            askEmpty={emptyBinAsk}
            onemptyhandled={() => (emptyBinAsk = false)}
          />
        {:else if place === "storage"}
          {#key storageRun}
            <StorageView
              start={storageStart || lastFolder || startPath(home)}
              onopen={(p) => navigate(p)}
            />
          {/key}
        {:else if place === "cleanup"}
          {#key cleanupRun}
            <CleanupView start={cleanupStart} onopen={(p) => navigate(p)} />
          {/key}
        {:else if place === "settings"}
          <SettingsView
            {theme}
            ontheme={chooseTheme}
            {palette}
            onpalette={choosePalette}
            {accent}
            onaccent={chooseAccent}
            onabout={() => (aboutOpen = true)}
            onshortcuts={() => (shortcutsOpen = true)}
            onhelp={() => (helpOpen = true)}
            onplugins={() => showScreen(PLUGINS_PATH)}
            onclearhistory={() => (visitHistory = [])}
          />
        {:else if place === "tags"}
          <TagsView
            tags={tagDefs}
            onopen={openTagView}
            oncreate={createTag}
            onrename={(id, name) => changeTag(() => tagRename(id, name))}
            onrecolor={(id, color) => changeTag(() => tagRecolor(id, color))}
            ondelete={(id) => changeTag(() => tagDelete(id))}
            {editTagId}
            oneditconsumed={() => (editTagId = null)}
          />
        {:else if place === "plugins"}
          <PluginsView
            onopen={(p) => {
              // The folder's own tab, if it already has one.
              const open = tabs.findIndex((t) => t.path === p);
              if (open >= 0) activate(open);
              else openTab(p);
            }}
          />
        {:else if view === "columns" && !resultView && !search}
          <ColumnView
            bind:this={fileView}
            {path}
            entries={visible}
            {selection}
            cursorIndex={cursor}
            cut={cutSet}
            {renaming}
            showHidden={settings.showHidden}
            folderTint={tintFor}
            onitemclick={itemClick}
            onopen={open}
            onitemcontextmenu={itemContextMenu}
            onbackgroundclick={() => selectOnly(-1)}
            onrename={commitRename}
            oncancelrename={() => (renaming = null)}
            ondragout={dragOut}
            onselectin={goSelect}
          />
        {:else if view === "gallery" && !resultView && !search}
          <div class="stage">
            <GalleryView
              bind:this={fileView}
              entries={visible}
              {selection}
              cursorIndex={cursor}
              cut={cutSet}
              {renaming}
              folderTint={tintFor}
              onitemclick={itemClick}
              onopen={open}
              onitemcontextmenu={itemContextMenu}
              onbackgroundclick={() => selectOnly(-1)}
              onbackgroundcontextmenu={backgroundContextMenu}
              onrename={commitRename}
              oncancelrename={() => (renaming = null)}
              ondragout={dragOut}
            />
            {@render blank()}
          </div>
        {:else}
          <div class="stage">
            <FileView
              bind:this={fileView}
              entries={visible}
              view={view === "columns" ? "list" : view === "gallery" ? "grid" : view}
              {selection}
              cut={cutSet}
              {renaming}
              onitemclick={itemClick}
              onbackgroundclick={() => selectOnly(-1)}
              onopen={open}
              onrename={commitRename}
              oncancelrename={() => (renaming = null)}
              ondragout={dragOut}
              onitemcontextmenu={itemContextMenu}
              onbackgroundcontextmenu={backgroundContextMenu}
              onopentab={(p) => openTab(p, true)}
              {dropTarget}
              {springPath}
              {springMs}
              {tagColors}
              folderTint={(p) => tintOf(tagMap[p])}
              onband={bandSelect}
              {sort}
              onsort={sortBy}
              folderSize={(p) => folderSizes[sizeKey(p)]}
              cursorIndex={cursor}
              onheadercontextmenu={openListHeaderMenu}
              {groupBy}
              onstartrename={(e) => (renaming = e.path)}
              gitStatus={gitInfo?.entries}
              {treeEnabled}
              {expanded}
              depths={treeDepths}
              ontoggleexpand={toggleExpand}
              {flashed}
            />
            {@render blank()}
          </div>
        {/if}
      </div>
      {#if settings.dualPane}
        <div class="side motion-slide-right" hidden={!showSide}>
          <SidePane
            bind:this={sidePane}
            path={settings.secondPath}
            fallback={path}
            showHidden={settings.showHidden}
            active={sideActive}
            refreshKey={sideRefresh}
            otherPath={noFolder ? settings.secondPath : path}
            {dropTarget}
            {springPath}
            {springMs}
            onpath={(p) => updateSettings({ secondPath: p })}
            onfocuspane={() => (activePane = "side")}
            ondragout={dragOut}
            ontoother={(paths, copy) => sendToOther(paths, copy, true)}
            ontrash={trashPaneItems}
            oncopypath={(paths) => copyAsText(paths, "path")}
            onmenu={sideMenu}
            onerror={(text) => notify(text, true)}
            onclose={togglePanes}
          />
        </div>
      {/if}
    </div>
    <footer class="status">
      <div class="status-left">
        {#if !place}
          <span role="status">
            {plural(visible.length, "item")}{#if selection.size}
              · {selection.size} selected{#if selectionStats.files > 0}
                ({formatSize(selectionStats.bytes)}){/if}{/if}
          </span>
          {#if !noFolder && settings.showGitStatus && gitInfo?.branch}
            <span class="status-git" title="Git branch: {gitInfo.branch}">
              <Icon name="gitBranch" size={12} />
              <span class="status-git-branch">{gitInfo.branch}</span>
            </span>
          {/if}
          {#if settings.showHidden}
            <button
              type="button"
              class="status-badge"
              aria-label="Showing hidden files — click to hide"
              title="Showing hidden files — click to hide"
              onclick={() => updateSettings({ showHidden: false })}
            >
              Hidden
            </button>
          {/if}
          {#if !noFolder && (isQuickActive(quick) || tagFilter.length > 0)}
            <button
              type="button"
              class="status-badge active"
              aria-label="Filters active — click to clear"
              title="Filters active — click to clear"
              onclick={() => {
                tagFilter = [];
                changeQuick(NO_QUICK_FILTER);
              }}
            >
              Filtered
            </button>
          {/if}
        {/if}
      </div>
      <div class="status-right">
        <OpsPill
          {jobs}
          onpause={queuePause}
          onresume={queueResume}
          oncancel={queueCancel}
          ondismiss={dismissJob}
        />
        {#if currentDrive}
          <span class="status-free" title="{currentDrive.path} free space">
            {formatSize(currentDrive.free)} free
          </span>
        {/if}
        {#if !place && view === "grid"}
          <input
            type="range"
            class="grid-slider"
            min="0"
            max={SCALE_STOPS.length - 1}
            step="1"
            aria-label="Grid tile size"
            title="Grid tile size"
            value={nearestStop(settings.gridScale)}
            oninput={(e) =>
              updateSettings({ gridScale: SCALE_STOPS[Number(e.currentTarget.value)] })}
          />
        {/if}
      </div>
    </footer>
  </main>

  {#if settings.showInspector && inspectorAvailable}
    <Inspector
      folder={noFolder ? null : path}
      entries={visible}
      picked={selected()}
      tags={tagDefs}
      have={tagState}
      ontoggle={toggleTag}
      clearControls={!settings.nativeFrame}
      checksums={!inBin}
      ongototarget={(target, isDir) => {
        if (isDir) navigate(target);
        else {
          const parent = parentOf(target);
          if (parent) goSelect(parent, target);
          else navigate(target);
        }
      }}
    />
  {/if}

  <ChecksumCopy bind:this={checksumCopy} {notify} />

  {#if !settings.nativeFrame}<WindowControls />{/if}

  {#each runningPlugins as p (p.id)}
    <PluginFrame bind:this={pluginFrames[p.id]} plugin={p} hidden />
  {/each}

  <ShelfPanel
    items={shelf}
    open={shelfOpen}
    ontoggle={() => (shelfOpen = !shelfOpen)}
    onpaste={pasteItems}
    onremove={shelfRemoveItems}
    onmode={async (item, mode) => {
      await run(() => shelfSetMode(item.path, mode));
      await loadShelf();
    }}
    onclear={async () => {
      await run(() => shelfClear());
      await loadShelf();
    }}
    ondrag={dragShelfItem}
  />

  {#if paletteOpen}
    <Palette items={paletteItems} onclose={() => (paletteOpen = false)} />
  {/if}

  {#if tagsOpen}
    <TagDialog
      tags={tagDefs}
      have={tagState}
      count={selected().length}
      ontoggle={toggleTag}
      oncreate={createTag}
      ondelete={removeTag}
      onclose={() => (tagsOpen = false)}
    />
  {/if}

  {#if notesVersion}
    <WhatsNewDialog
      version={notesVersion}
      onclose={() => {
        updateSettings({ lastSeenVersion: notesVersion });
        notesVersion = "";
      }}
    />
  {/if}

  {#if helpOpen}
    <HelpDialog
      onclose={() => (helpOpen = false)}
      onshortcuts={() => {
        helpOpen = false;
        shortcutsOpen = true;
      }}
      onwhatsnew={() => {
        helpOpen = false;
        showNotes();
      }}
    />
  {/if}

  {#if shortcutsOpen}
    <ShortcutsDialog onclose={() => (shortcutsOpen = false)} />
  {/if}

  {#if aboutOpen}
    <AboutDialog
      onclose={() => (aboutOpen = false)}
      onwhatsnew={() => {
        aboutOpen = false;
        showNotes();
      }}
    />
  {/if}

  {#if smartDialog}
    <SmartFolderDialog
      tags={tagDefs}
      folder={smartDialog.folder}
      here={place ? "" : path}
      onsave={saveSmart}
      ondelete={removeSmart}
      onclose={() => (smartDialog = null)}
    />
  {/if}

  {#if workspaceDialog}
    <WorkspaceDialog
      workspace={workspaceDialog.workspace}
      summary={workspaceSummary(currentLayout())}
      onsave={submitWorkspace}
      onclose={() => (workspaceDialog = null)}
    />
  {/if}

  {#if bulkOpen}
    <BulkRenameDialog items={selected()} onapply={renameBatch} onclose={() => (bulkOpen = false)} />
  {/if}
  <UpdateBanner />

  {#if tourOpen}
    <OnboardingTour onclose={() => updateSettings({ onboarded: true })} />
  {/if}

  {#if pdfTools}
    <PdfToolsDialog pdfs={pdfTools} onclose={() => (pdfTools = null)} />
  {/if}

  {#if imageTools}
    <ImageToolsDialog
      entry={imageTools}
      onclose={() => {
        imageTools = null;
        // Quick Look, if it is open, still needs the access; otherwise nothing does.
        if (!look) releasePreview().catch(() => {});
      }}
    />
  {/if}

  {#if askCrash}
    <CrashPrompt
      ondismiss={() => (askCrash = false)}
      onanswer={(on) => {
        askCrash = false;
        crashSet(on).catch(() => {});
      }}
    />
  {/if}

  {#if look && lookIndex >= 0}
    <QuickLook
      entry={visible[lookIndex]}
      position={lookIndex + 1}
      total={visible.length}
      onopen={() => open(visible[lookIndex])}
      ontools={isPdf(visible[lookIndex])
        ? () => openPdfTools(visible[lookIndex])
        : isEditable(visible[lookIndex])
          ? () => (imageTools = visible[lookIndex])
          : undefined}
      toolsLabel={isEditable(visible[lookIndex]) ? "Image tools…" : "PDF tools…"}
      onclose={() => (look = null)}
    />
  {/if}

  {#if inAppDrag}
    <div
      class="ghost"
      class:trash={dropTarget === BIN_PATH}
      style:left="{inAppDrag.x + 14}px"
      style:top="{inAppDrag.y + 14}px"
    >
      {dropTarget === BIN_PATH
        ? `Move ${plural(trashable(inAppDrag.paths).length, "item")} to ${bin}`
        : plural(inAppDrag.paths.length, "item")}
    </div>
  {/if}

  {#if menu}
    <ContextMenu items={menu.items} x={menu.x} y={menu.y} onclose={closeMenu} />
  {/if}

  {#if comparing}
    <CompareView
      left={comparing.left}
      right={comparing.right}
      hidden={settings.showHidden}
      oncopy={copyAcross}
      onclose={() => (comparing = null)}
    />
  {/if}

  {#if asking}
    <!-- Keyed, so each conflict gets a fresh dialog with focus on Keep both. -->
    {#key asking.conflict.source}
      <ConflictDialog
        conflict={asking.conflict}
        remaining={asking.remaining}
        verb={asking.verb}
        ondecide={(choice, all) => answer?.(choice, all)}
        oncancel={() => answer?.("cancel", false)}
      />
    {/key}
  {/if}

  {#if toast}
    {#key toast.id}
      <div
        class="toast motion-pop"
        class:error={toast.error}
        style:--toast-ms="{toast.ms}ms"
        role={toast.error ? "alert" : "status"}
      >
        <span class="toast-icon" aria-hidden="true">
          <Icon name={toast.error ? "alert" : "check"} size={14} stroke={2.2} />
        </span>
        <span class="toast-text">{toast.text}</span>
        <span class="toast-bar" aria-hidden="true"></span>
      </div>
    {/key}
  {/if}
</div>

<style>
  .app {
    position: relative;
    display: flex;
    height: 100vh;
  }

  .main {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    background: var(--bg-window);
  }

  /* The view and the note over it share the space the view alone would fill. */
  .stage {
    position: relative;
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
  }

  /* The folder and, when shown, the second pane beside it. */
  .panes {
    display: flex;
    flex: 1;
    min-height: 0;
  }

  .primary {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }

  /* Kept mounted while a screen covers it, so its place and history survive. */
  .side {
    display: flex;
    flex: 1;
    min-width: 0;
    min-height: 0;
  }

  .side[hidden] {
    display: none;
  }

  .blank {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    /* Clicks reach the empty list underneath; only the note's own button takes them. */
    pointer-events: none;
  }

  .status {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-md);
    height: 30px;
    flex-shrink: 0;
    padding: 0 16px;
    border-top: 1px solid var(--border-default);
    font-size: 11.5px;
    font-weight: var(--font-weight-medium);
    color: var(--text-secondary);
  }

  .status-left,
  .status-right {
    display: flex;
    align-items: center;
    gap: var(--space-sm);
    min-width: 0;
  }

  .status-badge {
    padding: 1px var(--space-xs);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-full);
    background: var(--bg-subtle);
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
    line-height: 1.25;
  }

  .status-badge:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .status-badge.active {
    border-color: var(--accent-default);
    background: var(--accent-subtle);
    color: var(--text-primary);
  }

  .status-git {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2xs);
    max-width: 180px;
    padding: 1px var(--space-xs);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-full);
    background: var(--bg-subtle);
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
    line-height: 1.25;
  }

  .status-git-branch {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .status-free {
    color: var(--text-tertiary);
    white-space: nowrap;
  }

  .grid-slider {
    width: 76px;
    height: 14px;
    margin: 0;
    accent-color: var(--accent-default);
    cursor: default;
  }

  .ghost {
    position: fixed;
    z-index: 70;
    padding: var(--space-2xs) var(--space-sm);
    border-radius: var(--radius-md);
    background: var(--accent-default);
    color: var(--text-on-accent);
    box-shadow: var(--shadow-popover);
    font-weight: var(--font-weight-medium);
    pointer-events: none;
  }

  .ghost.trash {
    background: var(--bg-danger);
    color: var(--text-on-danger);
  }

  .toast {
    position: fixed;
    left: 50%;
    bottom: 44px;
    /* Over the comparison, so what went wrong with it is seen. */
    z-index: 60;
    display: inline-flex;
    align-items: center;
    gap: var(--space-sm);
    transform: translateX(-50%);
    max-width: 560px;
    padding: 9px 14px 11px;
    border-radius: var(--radius-lg);
    background: var(--text-primary);
    color: var(--bg-window);
    box-shadow: var(--shadow-popover);
    font-weight: var(--font-weight-medium);
    overflow: hidden;
  }

  .toast-icon {
    display: inline-flex;
    flex: none;
    color: var(--status-success);
    animation: motion-pop-spring var(--duration-base) var(--ease-spring);
  }

  .toast.error .toast-icon {
    color: inherit;
  }

  .toast-bar {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 2px;
    background: color-mix(in srgb, var(--bg-window) 45%, transparent);
    transform-origin: left;
    animation: motion-toast-bar var(--toast-ms, 2500ms) linear forwards;
  }

  .toast.error {
    background: var(--bg-danger);
    color: var(--text-on-danger);
  }

  .toast.error .toast-bar {
    background: color-mix(in srgb, var(--text-on-danger) 50%, transparent);
  }
</style>
