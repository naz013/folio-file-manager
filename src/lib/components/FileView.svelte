<script lang="ts" module>
  // Grid geometry (matches the Penpot "File Tile" component at scale 1; `$lib/gridScale` has
  // the tile's size).
  const GAP_X = 6;
  const GAP_Y = 8;
  const GRID_PAD_X = 24;
  const GRID_PAD_Y = 20;
  // List geometry (matches "File Row").
  const ROW_H = 32;
  /** How close to the top or bottom edge (px) a rubber band scrolls the list, and how fast. */
  const EDGE_ZONE = 24;
  const EDGE_STEP = 24;
  const LIST_PAD_X = 16;
  const LIST_PAD_Y = 4;
  /** Extra rows rendered above and below the viewport. */
  const OVERSCAN = 3;
  /** Pointer travel (px) before a press turns into a native drag. */
  const DRAG_THRESHOLD = 6;
</script>

<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import type { Entry, GitFileStatus } from "$lib/api/fs";
  import { fadeIn, slideFade, type FlashKind, type NavDirection } from "$lib/animate";
  import { formatDate, formatSize } from "$lib/format";
  import {
    GROUP_HEADER_H,
    groupItemTop,
    layoutGroups,
    partitionGroups,
    type GroupBy,
    type GroupSection,
  } from "$lib/grouping";
  import {
    DEFAULT_SCALE,
    MAX_SCALE,
    MIN_SCALE,
    STEP,
    clampScale,
    fetchSize,
    scrollToKeep,
    stepScale,
    tileSize,
    type Geometry,
  } from "$lib/gridScale";
  import { animatesList } from "$lib/motion";
  import {
    DEFAULT_COL_WIDTHS,
    MAX_COL_WIDTH,
    MIN_COL_WIDTH,
    clampColWidth,
    entryKindLabel,
    listGridTemplate,
    type OptionalColumn,
  } from "$lib/listColumns";
  import { reducedMotion, settings, updateSettings } from "$lib/settings.svelte";
  import { createZoomEase, wheelFactor } from "$lib/zoom";
  import type { SortKey, SortState } from "$lib/sort";
  import { SORT_HEADERS as headers } from "$lib/sort";
  import FolderIcon from "./FolderIcon.svelte";
  import Icon from "./Icon.svelte";
  import Thumbnail from "./Thumbnail.svelte";
  import type { View } from "./Toolbar.svelte";

  let {
    entries,
    view,
    selection,
    cut,
    renaming,
    onitemclick,
    onbackgroundclick,
    onopen,
    onrename,
    oncancelrename,
    ondragout,
    onitemcontextmenu,
    onbackgroundcontextmenu,
    onopentab,
    dropTarget,
    springPath,
    springMs,
    tagColors,
    folderTint,
    onband,
    sort,
    onsort,
    folderSize,
    cursorIndex = -1,
    onheadercontextmenu,
    groupBy = "none",
    onstartrename,
    gitStatus,
    treeEnabled = false,
    expanded,
    depths,
    ontoggleexpand,
    flashed,
  }: {
    /** The item the keyboard is on (an index into `entries`), for screen readers; -1 for none. */
    cursorIndex?: number;
    /** Right-click on the list column header row (show/hide columns, reset widths). */
    onheadercontextmenu?: (e: MouseEvent) => void;
    /** Optional grouping mode for sections inside the virtualized scroller. */
    groupBy?: GroupBy;
    /** Slow-click on an already-single-selected item's name enters inline rename. */
    onstartrename?: (entry: Entry) => void;
    /** Optional per-filename Git status map for the open folder. */
    gitStatus?: Record<string, GitFileStatus>;
    /** Enables inline disclosure chevrons and indentation in List view. */
    treeEnabled?: boolean;
    /** Expanded folder paths when `treeEnabled` is true. */
    expanded?: ReadonlySet<string>;
    /** Nesting depth (1+) per expanded child path. */
    depths?: Record<string, number>;
    /** Toggles inline expansion of a folder in List view. */
    ontoggleexpand?: (entry: Entry) => void;
    /** Paths currently showing a transient action confirmation (create, paste, rename, copy, tag). */
    flashed?: ReadonlyMap<string, FlashKind>;
    /** The selection a rubber band drawn over the empty space gives: these paths. */
    onband: (paths: string[]) => void;
    /** What the list is ordered by, shown on the column headers. */
    sort: SortState;
    onsort: (key: SortKey) => void;
    /** A folder's size from the scan cache, or undefined if it hasn't been scanned. */
    folderSize: (path: string) => number | undefined;
    entries: Entry[];
    view: View;
    selection: Set<string>;
    /** Paths currently cut to the clipboard (rendered dimmed). */
    cut: Set<string>;
    renaming: string | null;
    onitemclick: (index: number, e: MouseEvent) => void;
    onbackgroundclick: () => void;
    onopen: (entry: Entry) => void;
    onrename: (entry: Entry, newName: string) => void;
    oncancelrename: () => void;
    /** Called once a press on an item moves far enough to become a drag. */
    ondragout: (paths: string[]) => void;
    onitemcontextmenu: (index: number, e: MouseEvent) => void;
    /** Right-click on the empty space around the items. */
    onbackgroundcontextmenu: (e: MouseEvent) => void;
    /** Middle-click on a folder: open it in a new background tab. */
    onopentab: (path: string) => void;
    /** Folder path currently under a native drag, highlighted as drop target. */
    dropTarget: string | null;
    /** Folder whose spring-loading countdown is running, and its length. */
    springPath: string | null;
    springMs: number;
    /** The tags on the item at this path: each tag's name and CSS colour. */
    tagColors: (path: string) => { name: string; color: string }[];
    /** The CSS colour a folder's icon takes from its first colour tag, if it has one. */
    folderTint: (path: string) => string | null;
  } = $props();

  /** Folio builds a copy under this name and only renames it once it is complete. */
  const isPartial = (name: string) => name.toLowerCase().endsWith(".folio-partial");

  let scroller: HTMLDivElement;
  let scrollTop = $state(0);
  let width = $state(0);
  let height = $state(0);
  let press: { x: number; y: number; entry: Entry } | null = null;
  let canvas: HTMLDivElement;

  /** A rubber band being drawn, in canvas coordinates (scrolling included). */
  let band = $state<{ x0: number; y0: number; x1: number; y1: number } | null>(null);
  /** Where a press on the empty space began, until it has moved far enough to be a band. */
  let bandStart: { x: number; y: number; base: string[] } | null = null;
  /** The click that ends a band must not clear what the band selected. */
  let banded = false;

  let grid = $derived(view === "grid");

  // Grid and list cross-fade when switched. Items are placed by the virtual scroller, so only
  // the canvas fades, once; a folder too big to animate switches instantly.
  let shownGrid: boolean | null = null;
  $effect(() => {
    const was = shownGrid;
    shownGrid = grid;
    if (was === null || was === grid) return;
    if (canvas && animatesList(entries.length, reducedMotion())) fadeIn(canvas);
  });

  /** Plays a brief directional slide-fade on the canvas after a folder navigation. */
  export function animateNav(direction: NavDirection) {
    if (canvas && animatesList(entries.length, reducedMotion())) {
      slideFade(canvas, direction);
    }
  }
  // ---- The size of the grid's tiles ----
  //
  // `live` follows a pinch or a key as it happens; the pictures are asked for at the size it had
  // when it last held still (`settled`), so a gesture scales the ones on screen and asks for
  // none, and a sharper size is loaded once it stops. The setting is saved at that point too.
  let live = $state(settings.gridScale);
  let settled = $state(settings.gridScale);
  let tile = $derived(tileSize(live));
  let ask = $derived(fetchSize(tileSize(settled).picture));

  // The setting changed somewhere else (Settings, the other pane): follow it. What this view
  // saves itself comes back equal and changes nothing.
  $effect(() => {
    const v = settings.gridScale;
    untrack(() => {
      if (v === live) return;
      ease.stop();
      // Around the middle of the window, so what is being looked at stays about where it was.
      const before = geometry();
      const point = { x: width / 2, y: scroller.scrollTop + height / 2 };
      live = v;
      // A list has no tiles to keep in place. The grid's are re-placed first (flushSync is
      // not for an effect); `settled` follows after the 200 ms debounce so dragging a slider
      // doesn't fire thumbnail IPCs on every intermediate stop.
      if (!grid) {
        settled = v;
        return;
      }
      tick().then(() => {
        scroller.scrollTop = scrollToKeep(
          before,
          geometry(),
          point,
          height / 2,
          entries.length,
          scroller.scrollHeight,
          scroller.clientHeight,
        );
        scrollTop = scroller.scrollTop;
      });
    });
  });

  $effect(() => {
    const scale = live;
    const timer = setTimeout(() => {
      settled = scale;
      if (settings.gridScale !== scale) updateSettings({ gridScale: scale });
    }, 200);
    return () => clearTimeout(timer);
  });

  let padX = $derived(grid ? GRID_PAD_X : LIST_PAD_X);
  let padY = $derived(grid ? GRID_PAD_Y : LIST_PAD_Y);
  let rowH = $derived(grid ? tile.h + GAP_Y : ROW_H);
  let cols = $derived(
    grid ? Math.max(1, Math.floor((width - padX * 2 + GAP_X) / (tile.w + GAP_X))) : 1,
  );
  const geometry = (): Geometry => ({
    padX,
    padY,
    tileW: tile.w,
    gapX: GAP_X,
    rowH,
    cols,
  });

  /** Sets the scale, keeping the item under (x, y), measured from the list's corner. */
  function setScale(z: number, x: number, y: number) {
    const next = clampScale(z);
    const before = geometry();
    // Where the list will be, worked out from the numbers: the tiles then render once, in the
    // right window, instead of once for the new size and again for the new scroll.
    const t = tileSize(next);
    const after: Geometry = {
      ...before,
      tileW: t.w,
      rowH: t.h + GAP_Y,
      cols: Math.max(1, Math.floor((width - padX * 2 + GAP_X) / (t.w + GAP_X))),
    };
    const contentH = padY * 2 + Math.ceil(entries.length / after.cols) * after.rowH;
    const top = scrollToKeep(
      before,
      after,
      { x, y: scroller.scrollTop + y },
      y,
      entries.length,
      contentH,
      height,
    );
    live = next;
    scrollTop = top;
    // The list is as tall as it will be once it has rendered: only then can it scroll there.
    tick().then(() => (scroller.scrollTop = top));
  }

  /** Pinch and Ctrl+wheel ask for a scale; it eases there over a few frames. */
  const ease = createZoomEase({
    get: () => live,
    min: MIN_SCALE,
    max: MAX_SCALE,
    apply: setScale,
  });

  /** Bigger (1), smaller (-1) or the usual size (0), for the keys. False when the list is not a grid. */
  export function zoomGrid(dir: number): boolean {
    if (!grid) return false;
    const [x, y] = [width / 2, height / 2];
    const still = reducedMotion();
    if (dir === 0) ease.to(DEFAULT_SCALE, x, y, still);
    else if (still) ease.to(stepScale(live, dir), x, y, true);
    else ease.by(dir > 0 ? STEP : 1 / STEP, x, y);
    return true;
  }

  /** Pinch on a trackpad arrives as Ctrl+wheel; a touch screen pinches with two fingers. Only
   *  the grid takes either: in a list the gestures are left alone. */
  function pinch(node: HTMLElement) {
    let spread = 0;
    // Measured when a pinch starts, not at every touch move, which would force a layout each
    // time the tiles have just been changed.
    let box = node.getBoundingClientRect();
    const at = (x: number, y: number): [number, number] => [x - box.left, y - box.top];
    const onwheel = (e: WheelEvent) => {
      if (!e.ctrlKey || !grid) return;
      e.preventDefault();
      // Fingers on the screen are pinching; a wheel event then must not pull against them.
      if (spread) return;
      box = node.getBoundingClientRect();
      const [x, y] = at(e.clientX, e.clientY);
      ease.by(wheelFactor(e, height), x, y);
    };
    const apart = (e: TouchEvent) =>
      Math.hypot(
        e.touches[0].clientX - e.touches[1].clientX,
        e.touches[0].clientY - e.touches[1].clientY,
      );
    const ontouchstart = (e: TouchEvent) => {
      spread = grid && e.touches.length === 2 ? apart(e) : 0;
      if (spread) {
        ease.stop();
        box = node.getBoundingClientRect();
      }
    };
    const ontouchmove = (e: TouchEvent) => {
      if (!grid || e.touches.length !== 2 || !spread) return;
      e.preventDefault();
      const d = apart(e);
      const [x, y] = at(
        (e.touches[0].clientX + e.touches[1].clientX) / 2,
        (e.touches[0].clientY + e.touches[1].clientY) / 2,
      );
      setScale(live * (d / spread), x, y);
      spread = d;
    };
    const onend = (e: TouchEvent) => {
      if (e.touches.length < 2) spread = 0;
    };
    node.addEventListener("wheel", onwheel, { passive: false });
    node.addEventListener("touchstart", ontouchstart, { passive: true });
    node.addEventListener("touchmove", ontouchmove, { passive: false });
    node.addEventListener("touchend", onend);
    node.addEventListener("touchcancel", onend);
    return {
      destroy() {
        ease.stop();
        node.removeEventListener("wheel", onwheel);
        node.removeEventListener("touchstart", ontouchstart);
        node.removeEventListener("touchmove", ontouchmove);
        node.removeEventListener("touchend", onend);
        node.removeEventListener("touchcancel", onend);
      },
    };
  }
  /** Collapsed section labels when `groupBy !== "none"`. */
  let collapsedGroups = $state<string[]>([]);

  $effect(() => {
    void groupBy;
    untrack(() => {
      collapsedGroups = [];
    });
  });

  function toggleGroup(sec: GroupSection) {
    clearRenameTimer();
    const collapsing = !collapsedGroups.includes(sec.label);
    if (collapsing && renaming && sec.indices.some((i) => entries[i]?.path === renaming)) {
      oncancelrename();
    }
    collapsedGroups = collapsing
      ? [...collapsedGroups, sec.label]
      : collapsedGroups.filter((g) => g !== sec.label);
  }

  // Stage 1: O(N) partition runs only when `entries` or `groupBy` changes; guarded on `none`
  // so ungrouped folders subscribe to zero layout/entry signals here.
  let groupPartition = $derived(groupBy === "none" ? null : partitionGroups(entries, groupBy));
  // Stage 2: O(<= 8) layout updates cheaply on zoom, resize, or collapse.
  let groupLayout = $derived(
    groupPartition
      ? layoutGroups(groupPartition, new Set(collapsedGroups), cols, rowH, padY)
      : null,
  );

  let rows = $derived(Math.ceil(entries.length / cols));
  let canvasHeight = $derived(groupLayout ? groupLayout.totalHeight : padY * 2 + rows * rowH);
  let firstRow = $derived(Math.max(0, Math.floor((scrollTop - padY) / rowH) - OVERSCAN));
  let lastRow = $derived(Math.min(rows, Math.ceil((scrollTop + height - padY) / rowH) + OVERSCAN));

  let visibleGroups = $derived.by<GroupSection[]>(() => {
    if (!groupLayout) return [];
    const minY = scrollTop - rowH * OVERSCAN;
    const maxY = scrollTop + height + rowH * OVERSCAN;
    return groupLayout.sections.filter((s) => s.headerY + s.height >= minY && s.headerY <= maxY);
  });

  let visible = $derived.by<
    { entry: Entry; index: number; top: number; col: number; zebra: boolean }[]
  >(() => {
    if (!groupLayout) {
      return entries.slice(firstRow * cols, lastRow * cols).map((entry, i) => {
        const index = firstRow * cols + i;
        return {
          entry,
          index,
          top: padY + Math.floor(index / cols) * rowH,
          col: index % cols,
          zebra: index % 2 === 1,
        };
      });
    }
    const minY = scrollTop - rowH * OVERSCAN;
    const maxY = scrollTop + height + rowH * OVERSCAN;
    const out: { entry: Entry; index: number; top: number; col: number; zebra: boolean }[] = [];
    for (const sec of visibleGroups) {
      if (sec.collapsed) continue;
      const totalRows = Math.ceil(sec.indices.length / cols);
      const r0 = Math.max(0, Math.floor((minY - sec.itemsY) / rowH));
      const r1 = Math.min(totalRows, Math.ceil((maxY - sec.itemsY) / rowH));
      const start = r0 * cols;
      const end = Math.min(sec.indices.length, r1 * cols);
      for (let k = start; k < end; k++) {
        const index = sec.indices[k];
        out.push({
          entry: entries[index],
          index,
          top: sec.itemsY + Math.floor(k / cols) * rowH,
          col: k % cols,
          zebra: k % 2 === 1,
        });
      }
    }
    return out;
  });

  /** The cursor's item exists in the page right now (the list shows only a window of it). */
  const cursorShown = $derived(
    cursorIndex >= 0 &&
      cursorIndex < entries.length &&
      (groupLayout
        ? visible.some((v) => v.index === cursorIndex)
        : cursorIndex >= firstRow * cols && cursorIndex < lastRow * cols),
  );

  /** Timer for slow-click inline rename (cancelled on double-click, drag, or unmount). */
  let renameTimer: ReturnType<typeof setTimeout> | null = null;

  function clearRenameTimer() {
    if (renameTimer) {
      clearTimeout(renameTimer);
      renameTimer = null;
    }
  }

  onDestroy(clearRenameTimer);

  function scheduleSlowRename(entry: Entry, e: MouseEvent) {
    clearRenameTimer();
    if (
      !onstartrename ||
      e.button !== 0 ||
      e.detail !== 1 ||
      e.ctrlKey ||
      e.metaKey ||
      e.shiftKey ||
      renaming === entry.path
    ) {
      return;
    }
    if (selection.size === 1 && selection.has(entry.path)) {
      const targetPath = entry.path;
      renameTimer = setTimeout(() => {
        renameTimer = null;
        if (selection.size === 1 && selection.has(targetPath) && renaming !== targetPath) {
          onstartrename(entry);
        }
      }, 450);
    }
  }

  export function columns(): number {
    return cols;
  }

  /**
   * Puts keyboard focus on the list, which is what lets a screen reader follow the cursor
   * (`aria-activedescendant`). Focus on something else that takes keys is left alone.
   */
  export function focusList() {
    const at = document.activeElement;
    if (!at || at === document.body || scroller.contains(at))
      scroller.focus({ preventScroll: true });
  }

  export function scrollToIndex(index: number) {
    const top = groupLayout
      ? groupItemTop(groupLayout, index, cols, rowH)
      : padY + Math.floor(index / cols) * rowH;
    if (top < scroller.scrollTop) scroller.scrollTop = Math.max(0, top - padY);
    else if (top + rowH > scroller.scrollTop + height)
      scroller.scrollTop = top + rowH - height + padY;
  }

  export function scrollElement(): HTMLElement {
    return scroller;
  }

  export function scrollToTop() {
    scroller.scrollTop = 0;
  }

  function backgroundClick(e: MouseEvent) {
    clearRenameTimer();
    if (banded) {
      banded = false;
      return;
    }
    if (!(e.target as HTMLElement).closest(".tile, .row, .group-head")) onbackgroundclick();
  }

  /** The point under the pointer in canvas coordinates. */
  function canvasPoint(e: PointerEvent) {
    const box = canvas.getBoundingClientRect();
    return { x: e.clientX - box.left, y: e.clientY - box.top };
  }

  function bandDown(e: PointerEvent) {
    clearRenameTimer();
    // Only the empty space starts a band, and not the scrollbar.
    const bare = e.target === scroller || e.target === canvas;
    if (e.button !== 0 || !bare || e.offsetX > scroller.clientWidth) return;
    // Starting a band takes focus off a rename field or the path bar.
    (document.activeElement as HTMLElement | null)?.blur?.();
    const { x, y } = canvasPoint(e);
    // With Ctrl or Shift the band adds to what is selected.
    bandStart = { x, y, base: e.ctrlKey || e.shiftKey || e.metaKey ? [...selection] : [] };
    scroller.setPointerCapture(e.pointerId);
  }

  /** The items a rectangle touches, from the layout alone, so no item needs to be on screen. */
  function indicesIn(left: number, top: number, right: number, bottom: number): number[] {
    const found: number[] = [];
    const itemH = grid ? tile.h : ROW_H;
    if (groupLayout) {
      for (const sec of groupLayout.sections) {
        if (sec.collapsed) continue;
        if (bottom < sec.itemsY || top > sec.headerY + sec.height) continue;
        const secRows = Math.ceil(sec.indices.length / cols);
        const first = Math.max(0, Math.floor((top - sec.itemsY) / rowH));
        const last = Math.min(secRows - 1, Math.floor((bottom - sec.itemsY) / rowH));
        for (let r = first; r <= last; r++) {
          const itemTop = sec.itemsY + r * rowH;
          if (bottom < itemTop || top > itemTop + itemH) continue;
          for (let c = 0; c < cols; c++) {
            if (grid) {
              const itemLeft = padX + c * (tile.w + GAP_X);
              if (right < itemLeft || left > itemLeft + tile.w) continue;
            }
            const k = r * cols + c;
            if (k < sec.indices.length) found.push(sec.indices[k]);
          }
        }
      }
      return found;
    }
    const first = Math.max(0, Math.floor((top - padY) / rowH));
    const last = Math.min(rows - 1, Math.floor((bottom - padY) / rowH));
    for (let r = first; r <= last; r++) {
      const itemTop = padY + r * rowH;
      if (bottom < itemTop || top > itemTop + itemH) continue;
      for (let c = 0; c < cols; c++) {
        if (grid) {
          const itemLeft = padX + c * (tile.w + GAP_X);
          if (right < itemLeft || left > itemLeft + tile.w) continue;
        }
        const index = r * cols + c;
        if (index < entries.length) found.push(index);
      }
    }
    return found;
  }

  /** Where the pointer was last seen, in client coordinates, while a band is being drawn. */
  let lastPointer = { x: 0, y: 0 };
  let bandFrame = 0;

  /** Redraws the band and the selection from the last pointer position. */
  function updateBand() {
    if (!bandStart) return;
    const box = canvas.getBoundingClientRect();
    const x = lastPointer.x - box.left;
    const y = lastPointer.y - box.top;
    if (!band && Math.hypot(x - bandStart.x, y - bandStart.y) < DRAG_THRESHOLD) return;
    band = { x0: bandStart.x, y0: bandStart.y, x1: x, y1: y };
    const hit = indicesIn(
      Math.min(band.x0, band.x1),
      Math.min(band.y0, band.y1),
      Math.max(band.x0, band.x1),
      Math.max(band.y0, band.y1),
    ).map((i) => entries[i].path);
    onband([...new Set([...bandStart.base, ...hit])]);
  }

  /** While a band is drawn the list scrolls when the pointer rests near an edge, and the band
   * follows the list however it scrolled (the wheel included). */
  function bandLoop() {
    bandFrame = 0;
    if (!bandStart) return;
    if (band) {
      const box = scroller.getBoundingClientRect();
      if (lastPointer.y < box.top + EDGE_ZONE) scroller.scrollTop -= EDGE_STEP;
      else if (lastPointer.y > box.bottom - EDGE_ZONE) scroller.scrollTop += EDGE_STEP;
      updateBand();
    }
    bandFrame = requestAnimationFrame(bandLoop);
  }

  function bandMove(e: PointerEvent) {
    if (!bandStart) return;
    if (!(e.buttons & 1)) {
      bandUp();
      return;
    }
    lastPointer = { x: e.clientX, y: e.clientY };
    updateBand();
    if (!bandFrame) bandFrame = requestAnimationFrame(bandLoop);
  }

  function bandUp() {
    cancelAnimationFrame(bandFrame);
    bandFrame = 0;
    if (band) {
      // The click that ends the drag comes right after; it must not clear the selection.
      banded = true;
      setTimeout(() => (banded = false), 0);
    }
    band = null;
    bandStart = null;
  }

  function positionAt(top: number, col: number) {
    return grid
      ? `top:${top}px;left:${padX + col * (tile.w + GAP_X)}px;width:${tile.w}px;height:${tile.h}px`
      : `top:${top}px;left:${padX}px;right:${padX}px;height:${ROW_H}px`;
  }

  function pointerDown(e: PointerEvent, entry: Entry) {
    if (e.button === 0 && renaming !== entry.path) press = { x: e.clientX, y: e.clientY, entry };
  }

  function pointerMove(e: PointerEvent) {
    if (!press) return;
    if (!(e.buttons & 1)) {
      press = null;
      return;
    }
    if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < DRAG_THRESHOLD) return;
    clearRenameTimer();
    const { entry } = press;
    press = null;
    ondragout(selection.has(entry.path) ? [...selection] : [entry.path]);
  }

  function renameInput(node: HTMLInputElement, entry: Entry) {
    node.focus();
    // Select the name without its extension, like Explorer and Finder.
    const dot = entry.isDir ? -1 : entry.name.lastIndexOf(".");
    node.setSelectionRange(0, dot > 0 ? dot : entry.name.length);
  }

  /** Live column width overrides while a resize handle is being dragged (committed on pointerup). */
  let resizing = $state<{
    key: OptionalColumn;
    startX: number;
    startW: number;
    width: number;
  } | null>(null);

  let effectiveColumns = $derived(
    resizing
      ? {
          ...settings.listColumns,
          widths: { ...settings.listColumns.widths, [resizing.key]: resizing.width },
        }
      : settings.listColumns,
  );
  let showKind = $derived(!effectiveColumns.hidden.includes("kind"));
  let showModified = $derived(!effectiveColumns.hidden.includes("modified"));
  let showSize = $derived(!effectiveColumns.hidden.includes("size"));
  let visibleHeaders = $derived(
    headers.filter(([k]) => k === "name" || !effectiveColumns.hidden.includes(k as OptionalColumn)),
  );
  let headTemplate = $derived(listGridTemplate(effectiveColumns, false));
  let rowTemplate = $derived(listGridTemplate(effectiveColumns, true, treeEnabled ? 40 : 26));

  function startResize(e: PointerEvent, key: OptionalColumn) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const startW = settings.listColumns.widths[key];
    resizing = { key, startX: e.clientX, startW, width: startW };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function moveResize(e: PointerEvent) {
    if (!resizing) return;
    // Pulling left widens the column (shrinking Name's 1fr track); pulling right narrows it.
    resizing.width = clampColWidth(resizing.startW + (resizing.startX - e.clientX));
  }

  function endResize() {
    if (!resizing) return;
    const { key, width: w } = resizing;
    resizing = null;
    if (w !== settings.listColumns.widths[key]) {
      updateSettings({
        listColumns: {
          ...settings.listColumns,
          widths: { ...settings.listColumns.widths, [key]: w },
        },
      });
    }
  }

  function resetColumn(key: OptionalColumn) {
    updateSettings({
      listColumns: {
        ...settings.listColumns,
        widths: { ...settings.listColumns.widths, [key]: DEFAULT_COL_WIDTHS[key] },
      },
    });
  }

  function resizeKey(e: KeyboardEvent, key: OptionalColumn) {
    const step = e.shiftKey ? 32 : 16;
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      e.stopPropagation();
      const delta = e.key === "ArrowLeft" ? step : -step;
      const next = clampColWidth(settings.listColumns.widths[key] + delta);
      updateSettings({
        listColumns: {
          ...settings.listColumns,
          widths: { ...settings.listColumns.widths, [key]: next },
        },
      });
    } else if (e.key === "Enter" || e.key === "0") {
      e.preventDefault();
      e.stopPropagation();
      resetColumn(key);
    }
  }

  function renameKey(e: KeyboardEvent, entry: Entry) {
    e.stopPropagation();
    const input = e.currentTarget as HTMLInputElement;
    if (e.key === "Enter") onrename(entry, input.value);
    else if (e.key === "Escape") oncancelrename();
  }
</script>

{#if !grid}
  <div
    class="list-head"
    role="row"
    tabindex="-1"
    style:padding="0 {LIST_PAD_X + 10}px"
    style:grid-template-columns={headTemplate}
    oncontextmenu={(e) => {
      if (!onheadercontextmenu) return;
      e.preventDefault();
      e.stopPropagation();
      onheadercontextmenu(e);
    }}
  >
    {#each visibleHeaders as [key, label] (key)}
      <span
        class="col-head"
        role="columnheader"
        aria-sort={sort.key === key ? (sort.desc ? "descending" : "ascending") : "none"}
      >
        {#if key !== "name"}
          <button
            type="button"
            class="col-resize"
            role="slider"
            aria-orientation="horizontal"
            aria-label="Resize {label} column"
            aria-valuenow={effectiveColumns.widths[key]}
            aria-valuemin={MIN_COL_WIDTH}
            aria-valuemax={MAX_COL_WIDTH}
            title="Drag to resize; double-click to reset"
            onpointerdown={(e) => startResize(e, key)}
            onpointermove={moveResize}
            onpointerup={endResize}
            onpointercancel={() => (resizing = null)}
            onkeydown={(e) => resizeKey(e, key)}
            ondblclick={(e) => {
              e.stopPropagation();
              resetColumn(key);
            }}
          ></button>
        {/if}
        <button
          class:num={key === "size"}
          class:active={sort.key === key}
          onclick={() => onsort(key)}
        >
          {label}{sort.key === key ? (sort.desc ? " ↓" : " ↑") : ""}
        </button>
      </span>
    {/each}
  </div>
{/if}

<svelte:window onpointermove={pointerMove} onpointerup={() => (press = null)} />

<!-- Keys are handled at window level in +page.svelte, whichever element has focus. -->
<!-- svelte-ignore a11y_click_events_have_key_events -->
<div
  class="scroller"
  class:grid
  style={grid
    ? `--thumb-w:${tile.thumbW}px;--thumb-h:${tile.thumbH}px;--tile-name:${tile.thumbW + 8}px`
    : `--list-row-cols:${rowTemplate}`}
  use:pinch
  role="listbox"
  aria-label="Files"
  aria-multiselectable="true"
  aria-activedescendant={cursorShown ? `file-${cursorIndex}` : undefined}
  tabindex="0"
  bind:this={scroller}
  bind:clientWidth={width}
  bind:clientHeight={height}
  onpointerdown={bandDown}
  onmousedown={(e) => {
    // No text selection while a band is drawn over the empty space.
    if (e.target === scroller || e.target === canvas) e.preventDefault();
  }}
  onpointermove={bandMove}
  onpointerup={bandUp}
  onpointercancel={bandUp}
  onscroll={() => (scrollTop = scroller.scrollTop)}
  onclick={backgroundClick}
  oncontextmenu={(e) => {
    e.preventDefault();
    onbackgroundcontextmenu(e);
  }}
>
  <div class="canvas" bind:this={canvas} style:height="{canvasHeight}px">
    {#if band}
      <div
        class="band"
        style:left="{Math.min(band.x0, band.x1)}px"
        style:top="{Math.min(band.y0, band.y1)}px"
        style:width="{Math.abs(band.x1 - band.x0)}px"
        style:height="{Math.abs(band.y1 - band.y0)}px"
      ></div>
    {/if}
    {#each visibleGroups as sec (sec.label)}
      <button
        type="button"
        class="group-head"
        aria-expanded={!sec.collapsed}
        style="top:{sec.headerY}px;left:{padX}px;width:calc(100% - {padX *
          2}px);height:{GROUP_HEADER_H}px"
        onkeydown={(e) => {
          if (e.key === "Enter" || e.key === " ") e.stopPropagation();
        }}
        onclick={(e) => {
          e.stopPropagation();
          toggleGroup(sec);
        }}
      >
        <span class="group-chevron" class:folded={sec.collapsed}>
          <Icon name="chevronDown" size={12} />
        </span>
        <span class="group-title">{sec.label}</span>
        <span class="group-count">{sec.indices.length}</span>
      </button>
    {/each}
    {#each visible as { entry, index, top, col, zebra } (entry.path)}
      {@const selected = selection.has(entry.path)}
      {@const git = gitStatus?.[entry.name]}
      {@const depth = !grid && treeEnabled ? (depths?.[entry.path] ?? 0) : 0}
      {@const flashKind = flashed?.get(entry.path)}
      <!-- Keyboard navigation for items is handled at window level in +page.svelte. -->
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <div
        class={grid ? "tile" : "row"}
        class:zebra={!grid && zebra}
        class:selected
        class:cut={cut.has(entry.path)}
        class:git-ignored={git === "ignored"}
        class:broken-link={entry.isBroken}
        class:drop={dropTarget === entry.path}
        class:springing={springPath === entry.path}
        class:flash-accent={flashKind === "accent"}
        class:flash-copy={flashKind === "copy"}
        class:flash-tag={flashKind === "tag"}
        style="{positionAt(top, col)};--spring-ms:{springMs}ms{depth
          ? `;--tree-depth:${depth}`
          : ''}"
        data-drop-path={entry.isDir ? entry.path : undefined}
        id="file-{index}"
        role="option"
        tabindex="-1"
        aria-selected={selected}
        onclick={(e) => {
          const wasSingle = selection.size === 1 && selection.has(entry.path);
          onitemclick(index, e);
          if (wasSingle && (e.target as HTMLElement).closest(".name")) {
            scheduleSlowRename(entry, e);
          } else {
            clearRenameTimer();
          }
        }}
        ondblclick={() => {
          clearRenameTimer();
          onopen(entry);
        }}
        onpointerdown={(e) => pointerDown(e, entry)}
        onmousedown={(e) => e.button === 1 && e.preventDefault()}
        onauxclick={(e) => e.button === 1 && entry.isDir && onopentab(entry.path)}
        oncontextmenu={(e) => {
          clearRenameTimer();
          e.preventDefault();
          e.stopPropagation();
          onitemcontextmenu(index, e);
        }}
      >
        {#if grid}
          <span class="thumb">
            {#if entry.isDir}<FolderIcon
                size={tile.folder}
                tint={folderTint(entry.path)}
              />{:else}<Thumbnail
                path={entry.path}
                name={entry.name}
                size={tile.picture}
                {ask}
              />{/if}
            {#if entry.isSymlink}
              <span
                class="link-badge"
                class:broken={entry.isBroken}
                title={entry.isBroken ? "Broken link" : "Symbolic link"}
                aria-label={entry.isBroken ? "Broken link" : "Symbolic link"}
              >
                <Icon name={entry.isBroken ? "alert" : "link"} size={12} />
              </span>
            {/if}
          </span>
        {:else}
          <span class="icon">
            {#if treeEnabled}
              {#if entry.isDir}
                {@const isOpen = expanded?.has(entry.path) ?? false}
                <button
                  type="button"
                  class="tree-chevron"
                  class:open={isOpen}
                  aria-label="{isOpen ? 'Collapse' : 'Expand'} {entry.name}"
                  aria-expanded={isOpen}
                  onclick={(e) => {
                    e.stopPropagation();
                    ontoggleexpand?.(entry);
                  }}
                  ondblclick={(e) => e.stopPropagation()}
                >
                  <Icon name="chevronRight" size={11} />
                </button>
              {:else}
                <span class="tree-spacer" aria-hidden="true"></span>
              {/if}
            {/if}
            {#if entry.isDir}<FolderIcon size={18} tint={folderTint(entry.path)} />{:else}<Thumbnail
                path={entry.path}
                name=""
                size={18}
              />{/if}
            {#if entry.isSymlink}
              <span
                class="link-badge small"
                class:broken={entry.isBroken}
                title={entry.isBroken ? "Broken link" : "Symbolic link"}
                aria-label={entry.isBroken ? "Broken link" : "Symbolic link"}
              >
                <Icon name={entry.isBroken ? "alert" : "link"} size={9} />
              </span>
            {/if}
          </span>
        {/if}

        {#if renaming === entry.path}
          <input
            class="rename"
            aria-label="New name"
            value={entry.name}
            use:renameInput={entry}
            onkeydown={(e) => renameKey(e, entry)}
            onblur={(e) => onrename(entry, e.currentTarget.value)}
            onclick={(e) => e.stopPropagation()}
            ondblclick={(e) => e.stopPropagation()}
          />
        {:else}
          {@const dots = tagColors(entry.path)}
          <span class="name" title={entry.name}
            >{entry.name}{#if isPartial(entry.name)}<span
                class="partial"
                title="An unfinished copy made by Folio. It is left behind when a copy is stopped, and can be cleaned up from Cleanup."
                >incomplete copy</span
              >{/if}{#if dots.length}<span class="dots" title={dots.map((d) => d.name).join(", ")}
                >{#each dots as d (d.name)}<i style:background={d.color}></i>{/each}</span
              >{/if}{#if git && git !== "ignored"}<span
                class="git-dot git-{git}"
                title="Git: {git}"
                aria-label="Git: {git}"
              ></span>{/if}{#if !grid && entry.snippet}<span
                class="snippet"
                title="Line {entry.line}: {entry.snippet}">L{entry.line}: {entry.snippet}</span
              >{/if}</span
          >
        {/if}

        {#if !grid}
          {#if showKind}
            <span class="muted kind">{entryKindLabel(entry)}</span>
          {/if}
          {#if showModified}
            <span class="muted">{formatDate(entry.modified)}</span>
          {/if}
          {#if showSize}
            {@const folder = entry.isDir ? folderSize(entry.path) : undefined}
            <span class="muted num"
              >{entry.isDir
                ? folder === undefined
                  ? "—"
                  : formatSize(folder)
                : formatSize(entry.size)}</span
            >
          {/if}
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .scroller:focus-visible {
    outline-offset: -2px;
  }

  .scroller {
    flex: 1;
    overflow-y: auto;
    overflow-x: hidden;
  }

  /* One finger scrolls; the two-finger pinch is the grid's. */
  .scroller.grid {
    touch-action: pan-y;
  }

  .band {
    position: absolute;
    z-index: 2;
    border: 1px solid var(--accent-default);
    border-radius: var(--radius-xs);
    background: var(--accent-subtle);
    opacity: 0.6;
    pointer-events: none;
  }

  .canvas {
    position: relative;
  }

  .tile,
  .row {
    position: absolute;
    transition: opacity var(--duration-fast) var(--ease-standard);
  }

  .group-head {
    position: absolute;
    display: flex;
    align-items: center;
    gap: var(--space-xs);
    padding: 0 var(--space-xs);
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
    font-weight: var(--font-weight-semibold);
    text-align: left;
  }

  .group-head:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .group-chevron {
    display: flex;
    transition: transform var(--duration-fast) var(--ease-standard);
  }

  .group-chevron.folded {
    transform: rotate(-90deg);
  }

  .group-count {
    color: var(--text-tertiary);
    font-weight: var(--font-weight-medium);
  }

  .partial {
    margin-left: var(--space-xs);
    padding: 0 var(--space-xs);
    border-radius: var(--radius-xs);
    background: var(--bg-control);
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
    vertical-align: middle;
    white-space: nowrap;
  }

  .snippet {
    margin-left: var(--space-sm);
    color: var(--text-tertiary);
    font-family: var(--font-mono);
    font-size: var(--font-size-caption);
    white-space: nowrap;
  }

  .row.selected .snippet {
    color: inherit;
  }

  .dots {
    display: inline-flex;
    gap: var(--space-2xs);
    margin-left: var(--space-xs);
    vertical-align: middle;
  }

  .dots i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }

  .flash-tag .dots i {
    animation: motion-pop-spring var(--duration-base) var(--ease-spring);
  }

  .git-ignored:not(.selected) {
    opacity: 0.55;
  }

  .git-dot {
    display: inline-block;
    width: 6px;
    height: 6px;
    margin-left: var(--space-xs);
    border-radius: 50%;
    vertical-align: middle;
    flex-shrink: 0;
  }

  .git-dot.git-modified {
    background: var(--tag-orange);
  }

  .git-dot.git-staged {
    background: var(--tag-green);
  }

  .git-dot.git-untracked {
    background: var(--tag-blue);
  }

  .git-dot.git-conflict {
    background: var(--tag-red);
  }

  .row.selected .git-dot,
  .tile.selected .git-dot {
    outline: 1px solid var(--text-on-accent);
  }

  /* Grid */
  .tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 6px;
    border-radius: var(--radius-lg);
  }

  .thumb {
    position: relative;
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: var(--thumb-w, 112px);
    height: var(--thumb-h, 88px);
    border-radius: 10px;
    transition:
      transform var(--duration-fast) var(--ease-standard),
      background-color var(--duration-fast) var(--ease-standard),
      box-shadow var(--duration-fast) var(--ease-standard);
  }

  .tile:hover:not(.selected) .thumb {
    background: var(--bg-hover);
  }

  .tile:active .thumb {
    background: var(--bg-pressed);
    transform: scale(var(--tile-press-scale));
  }

  .tile.selected .thumb {
    background: var(--bg-hover);
  }

  .tile.drop .thumb {
    background: var(--accent-subtle);
    outline: 2px solid var(--accent-default);
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--accent-default) 20%, transparent);
    transform: scale(1.03);
  }

  .tile.flash-accent .thumb {
    animation: motion-flash var(--duration-flash) var(--ease-standard);
  }

  .tile.flash-copy .thumb {
    animation: motion-flash-copy var(--duration-base) var(--ease-spring);
  }

  .tile .name {
    max-width: var(--tile-name, 120px);
    padding: 2px 6px;
    border-radius: var(--radius-sm);
    font-size: 12px;
    font-weight: var(--font-weight-medium);
    text-align: center;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .tile.selected .name {
    background: var(--accent-default);
    color: var(--text-on-accent);
  }

  .cut {
    opacity: 0.45;
  }

  .rename {
    width: var(--tile-name, 120px);
    padding: 2px 4px;
    border: 1px solid var(--accent-default);
    border-radius: var(--radius-sm);
    outline: 3px solid var(--accent-subtle);
    font: inherit;
    font-size: 12px;
    color: var(--text-primary);
    background: var(--bg-window);
    user-select: text;
  }

  .tile .rename {
    text-align: center;
  }

  /* List */
  .list-head,
  .row {
    display: grid;
    grid-template-columns: var(--list-row-cols, 26px minmax(140px, 1fr) 110px 180px 90px);
    align-items: center;
    column-gap: 10px;
  }

  .col-head {
    position: relative;
    display: flex;
    align-items: center;
    min-width: 0;
    height: 100%;
  }

  .col-resize {
    position: absolute;
    left: -8px;
    top: var(--space-xs);
    bottom: var(--space-xs);
    width: 6px;
    cursor: col-resize;
    border-radius: var(--radius-xs);
  }

  .col-resize:hover,
  .col-resize:active {
    background: var(--accent-default);
    opacity: 0.6;
  }

  .list-head button {
    width: 100%;
    padding: 0;
    text-align: left;
    font: inherit;
    color: inherit;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .list-head button.num {
    text-align: right;
  }

  .list-head button:hover,
  .list-head button.active {
    color: var(--text-primary);
  }

  .list-head {
    height: 30px;
    flex-shrink: 0;
    border-bottom: 1px solid var(--border-default);
    font-size: var(--font-size-caption);
    font-weight: var(--font-weight-semibold);
    color: var(--text-tertiary);
  }

  .kind {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .row {
    padding: 0 10px 0 calc(10px + var(--tree-depth, 0) * 18px);
    border-radius: 7px;
  }

  .row .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .row .rename {
    width: 100%;
    font-size: var(--font-size-body);
  }

  .row.zebra {
    background: var(--bg-subtle);
  }

  .row:hover:not(.selected) {
    background: var(--bg-hover);
  }

  .row:active:not(.selected) {
    background: var(--bg-pressed);
  }

  .row.drop {
    background: var(--accent-subtle);
    outline: 2px solid var(--accent-default);
    outline-offset: -2px;
    box-shadow: inset 0 0 0 2px color-mix(in srgb, var(--accent-default) 18%, transparent);
  }

  .row.flash-accent {
    animation: motion-flash var(--duration-flash) var(--ease-standard);
  }

  .row.flash-copy {
    animation: motion-flash-copy var(--duration-base) var(--ease-spring);
  }

  .row.selected {
    /* A faint line along the bottom edge keeps neighbouring selected rows apart. */
    background:
      linear-gradient(
        to top,
        color-mix(in srgb, var(--text-on-accent) 30%, transparent) 1px,
        transparent 1px
      ),
      var(--accent-default);
    color: var(--text-on-accent);
  }

  .row.selected .muted {
    color: inherit;
  }

  .icon {
    position: relative;
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .tree-chevron {
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    padding: 0;
    border-radius: var(--radius-xs);
    color: var(--text-tertiary);
    flex-shrink: 0;
    transition: transform var(--duration-fast) var(--ease-standard);
  }

  .tree-chevron:hover {
    background: var(--bg-control);
    color: var(--text-primary);
  }

  .tree-chevron.open {
    transform: rotate(90deg);
  }

  .row.selected .tree-chevron {
    color: inherit;
  }

  .tree-spacer {
    width: 16px;
    flex-shrink: 0;
  }

  .link-badge {
    position: absolute;
    right: 4px;
    bottom: 4px;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border: 1px solid var(--border-default);
    border-radius: var(--radius-xs);
    background: var(--bg-window);
    color: var(--text-secondary);
  }

  .link-badge.small {
    right: -3px;
    bottom: -2px;
    width: 13px;
    height: 13px;
  }

  .link-badge.broken {
    border-color: var(--bg-danger);
    color: var(--bg-danger);
  }

  .broken-link:not(.selected) {
    opacity: 0.6;
  }

  .muted {
    color: var(--text-secondary);
    font-size: 12.5px;
  }

  .num {
    text-align: right;
  }
</style>
