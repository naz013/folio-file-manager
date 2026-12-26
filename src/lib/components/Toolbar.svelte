<script lang="ts">
  import { tick } from "svelte";
  import Icon from "./Icon.svelte";
  import { joinPath, listDir, pathSegments, separatorOf } from "$lib/api/fs";

  export type View = "grid" | "list" | "columns" | "gallery";

  let {
    path,
    view,
    onview,
    dropTarget,
    springPath,
    springMs,
    canBack,
    canForward,
    onback,
    onforward,
    onnavigate,
    onsettings,
    onsearch,
    searchOpen = false,
    resultLabel,
    placeTitle = null,
    place = null,
    inspectorOpen,
    oninspector,
    panesOpen = false,
    onpanes,
    oncrumbmenu,
  }: {
    path: string;
    view: View;
    onview: (view: View) => void;
    /** Folder under a native drag, and the one whose spring-loading countdown is running. */
    dropTarget: string | null;
    springPath: string | null;
    springMs: number;
    canBack: boolean;
    canForward: boolean;
    onback: () => void;
    onforward: () => void;
    /** Resolves to whether the folder was opened (null if superseded); `quiet` leaves the error to the caller. */
    onnavigate: (path: string, quiet?: boolean) => Promise<boolean | null>;
    onsettings: () => void;
    /** Opens the search bar for the folder. */
    onsearch: () => void;
    searchOpen?: boolean;
    /** Set while the list shows the items of a tag or a smart folder instead of a folder. */
    resultLabel: { name: string; smart: boolean } | null;
    /** The name of the screen the tab shows instead of a folder, if it does. */
    placeTitle?: string | null;
    /** Which screen the tab shows (`"bin"`, `"settings"`...), null for a folder. */
    place?: string | null;
    inspectorOpen: boolean;
    oninspector: () => void;
    /** Whether the second pane is shown, and the button that shows or hides it. */
    panesOpen?: boolean;
    onpanes?: () => void;
    /** Right-click on a breadcrumb segment. */
    oncrumbmenu?: (path: string, e: MouseEvent) => void;
  } = $props();

  let segments = $derived(pathSegments(path));
  const VIEWS: readonly View[] = ["grid", "list", "columns", "gallery"];
  let viewIndex = $derived(Math.max(0, VIEWS.indexOf(view)));

  // A screen has no folder to view, search or inspect, so those controls are not drawn there:
  // a disabled button looks broken. The Recycle Bin has an inspector for the item picked in it.
  const folderControls = $derived(!place);
  const inspectorControl = $derived(!place || place === "bin");

  // ---- Sibling menus ----

  const MENU_LIMIT = 300;
  /** The subfolders of `dir`, listed under the chevron that follows it in the path. */
  let menu = $state<{ dir: string; x: number; y: number; names: string[]; more: number } | null>(
    null,
  );
  let menuEl = $state<HTMLElement>();

  async function subfolders(dir: string): Promise<{ name: string; hidden: boolean }[]> {
    const entries = await listDir(dir);
    return entries
      .filter((e) => e.isDir)
      .map((e) => ({ name: e.name, hidden: e.hidden }))
      .sort((a, b) =>
        a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" }),
      );
  }

  let menuGen = 0;

  // The menu belongs to the path it was opened on.
  $effect(() => {
    void path;
    menu = null;
  });

  async function openMenu(dir: string, anchor: HTMLElement) {
    if (menu?.dir === dir) {
      menu = null;
      return;
    }
    const gen = ++menuGen;
    const box = anchor.getBoundingClientRect();
    let names: string[] = [];
    try {
      names = (await subfolders(dir)).filter((f) => !f.hidden).map((f) => f.name);
    } catch {
      // Unreadable folder: the menu just shows as empty.
    }
    // Another menu, or the path editor, took over while this one was listing.
    if (gen !== menuGen) return;
    menu = {
      dir,
      x: box.left,
      y: box.bottom + 4,
      names: names.slice(0, MENU_LIMIT),
      more: Math.max(0, names.length - MENU_LIMIT),
    };
    await tick();
    // Land on the folder you are in, else the first; an empty menu takes focus itself so
    // Escape still reaches it.
    const first =
      menuEl?.querySelector<HTMLElement>("[aria-current=true]") ??
      menuEl?.querySelector<HTMLElement>("button") ??
      menuEl;
    first?.focus();
    first?.scrollIntoView?.({ block: "nearest" });
  }

  function pick(name: string) {
    if (!menu) return;
    const target = joinPath(menu.dir, name);
    menu = null;
    onnavigate(target);
  }

  function menuKeys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      menu = null;
      return;
    }
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (!step || !menuEl) return;
    e.preventDefault();
    const items = [...menuEl.querySelectorAll<HTMLElement>("button")];
    const at = items.indexOf(document.activeElement as HTMLElement);
    items[(at + step + items.length) % items.length]?.focus();
  }

  // ---- Editable path ----

  let editing = $state(false);
  let draft = $state("");
  let error = $state("");
  let input = $state<HTMLInputElement>();
  let suggestions = $state<string[]>([]);
  let chosen = $state(-1);
  let suggestGen = 0;
  /** The folders of the directory being completed in, listed once while it stays the same. */
  let listed: { dir: string; folders: { name: string; hidden: boolean }[] } | null = null;

  /** Starts typing a path (Ctrl+L, or double-click on the path). */
  export async function edit() {
    menuGen++;
    menu = null;
    listed = null;
    draft = path;
    error = "";
    suggestions = [];
    editing = true;
    await tick();
    input?.focus();
    input?.select();
  }

  /** Folders that continue what has been typed: "C:\Us" gives "C:\Users". */
  async function suggest() {
    const gen = ++suggestGen;
    const cut = draft.lastIndexOf(separatorOf(draft));
    if (cut < 0) {
      suggestions = [];
      return;
    }
    const dir = draft.slice(0, cut + 1);
    const prefix = draft.slice(cut + 1).toLowerCase();
    if (listed?.dir !== dir) {
      let folders: { name: string; hidden: boolean }[] = [];
      try {
        folders = await subfolders(dir);
      } catch {
        // Not a folder (yet): nothing to suggest.
      }
      if (gen !== suggestGen) return;
      listed = { dir, folders };
    }
    // Hidden folders only once a leading dot says they are wanted.
    suggestions = listed.folders
      .filter(
        (f) => (prefix.startsWith(".") || !f.hidden) && f.name.toLowerCase().startsWith(prefix),
      )
      .slice(0, 8)
      .map((f) => dir + f.name);
    chosen = -1;
  }

  function stopEditing() {
    editing = false;
    error = "";
    suggestions = [];
    suggestGen++;
  }

  async function commit() {
    const target = (chosen >= 0 ? suggestions[chosen] : draft).trim();
    if (!target) return;
    const opened = await onnavigate(target, true);
    // null: a newer navigation took over, so there is nothing to report.
    if (opened) stopEditing();
    else if (opened === false) error = `"${target}" isn't a folder that can be opened.`;
  }

  function inputKeys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      stopEditing();
    } else if (e.key === "Enter") {
      e.preventDefault();
      commit();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (!suggestions.length) return;
      e.preventDefault();
      const n = suggestions.length;
      chosen = e.key === "ArrowDown" ? (chosen + 1) % n : (chosen - 1 + n) % n;
    } else if (e.key === "Tab" && !e.shiftKey && suggestions.length) {
      e.preventDefault();
      draft = suggestions[Math.max(chosen, 0)] + separatorOf(draft);
      error = "";
      chosen = -1;
      suggestions = [];
      suggest();
    }
  }
</script>

<svelte:window onpointerdown={() => (menu = null)} />

<header class="toolbar">
  <button class="icon-btn" disabled={!canBack} onclick={onback} aria-label="Back">
    <Icon name="chevronLeft" />
  </button>
  <button class="icon-btn" disabled={!canForward} onclick={onforward} aria-label="Forward">
    <Icon name="chevronRight" />
  </button>

  {#if placeTitle}
    <div class="tagview">
      <strong>{placeTitle}</strong>
    </div>
  {:else if resultLabel}
    <div class="tagview">
      <span class="label">{resultLabel.smart ? "Smart folder" : "Tagged"}</span>
      <strong>{resultLabel.name}</strong>
      <span class="hint">{resultLabel.smart ? "updates as files change" : "in all folders"}</span>
    </div>
  {:else if editing}
    <div class="editor">
      <input
        bind:this={input}
        bind:value={draft}
        class:invalid={!!error}
        spellcheck="false"
        autocomplete="off"
        aria-label="Path"
        aria-invalid={!!error}
        oninput={() => {
          error = "";
          // What was highlighted belongs to the old text.
          chosen = -1;
          suggestions = [];
          suggest();
        }}
        onkeydown={inputKeys}
        onblur={stopEditing}
      />
      {#if error}
        <p class="error" role="alert">{error}</p>
      {:else if suggestions.length}
        <ul class="suggest" role="listbox">
          {#each suggestions as s, i (s)}
            <li role="option" aria-selected={i === chosen} class:chosen={i === chosen}>
              <!-- mousedown, not click: the input's blur would close the list first -->
              <button
                tabindex="-1"
                onmousedown={(e) => {
                  e.preventDefault();
                  chosen = i;
                  commit();
                }}
              >
                {s}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {:else}
    <nav
      class="crumbs"
      ondblclick={(e) => {
        // Only the empty space: a crumb or chevron has already acted on its clicks.
        if (!(e.target as HTMLElement).closest("button")) edit();
      }}
      aria-label="Path"
    >
      {#each segments as seg, i (seg.path)}
        <button
          class="crumb"
          class:last={i === segments.length - 1}
          class:drop={dropTarget === seg.path}
          class:springing={springPath === seg.path}
          style:--spring-ms="{springMs}ms"
          data-drop-path={seg.path}
          onclick={() => onnavigate(seg.path)}
          oncontextmenu={(e) => {
            if (!oncrumbmenu) return;
            e.preventDefault();
            e.stopPropagation();
            oncrumbmenu(seg.path, e);
          }}
        >
          {seg.name}
        </button>
        <button
          class="sep"
          class:open={menu?.dir === seg.path}
          aria-label="Folders in {seg.name}"
          aria-haspopup="menu"
          aria-expanded={menu?.dir === seg.path}
          onpointerdown={(e) => e.stopPropagation()}
          onclick={(e) => openMenu(seg.path, e.currentTarget)}
        >
          <Icon name="chevronRight" size={12} stroke={2} />
        </button>
      {/each}
    </nav>
  {/if}

  {#if folderControls}
    <div class="switcher" role="group" aria-label="View">
      <span class="switcher-thumb" aria-hidden="true" style:--idx={viewIndex}></span>
      <button
        class:active={view === "grid"}
        aria-pressed={view === "grid"}
        onclick={() => onview("grid")}
        aria-label="Grid view"
      >
        <Icon name="grid" size={15} />
      </button>
      <button
        class:active={view === "list"}
        aria-pressed={view === "list"}
        onclick={() => onview("list")}
        aria-label="List view"
      >
        <Icon name="list" size={15} />
      </button>
      <button
        class:active={view === "columns"}
        aria-pressed={view === "columns"}
        onclick={() => onview("columns")}
        aria-label="Column view"
      >
        <Icon name="columns" size={15} />
      </button>
      <button
        class:active={view === "gallery"}
        aria-pressed={view === "gallery"}
        onclick={() => onview("gallery")}
        aria-label="Gallery view"
      >
        <Icon name="gallery" size={15} />
      </button>
    </div>

    <button
      class="icon-btn"
      class:on={searchOpen}
      aria-pressed={searchOpen}
      disabled={!!resultLabel}
      onclick={onsearch}
      aria-label="Search (Ctrl+F)"
      title="Search (Ctrl+F)"
    >
      <Icon name="search" size={16} />
    </button>
  {/if}
  {#if folderControls && onpanes}
    <button
      class="icon-btn"
      class:on={panesOpen}
      aria-pressed={panesOpen}
      onclick={onpanes}
      aria-label="Second pane (F8)"
      title="Second pane (F8)"
    >
      <Icon name="dualPane" size={16} />
    </button>
  {/if}
  {#if inspectorControl}
    <button
      class="icon-btn"
      class:on={inspectorOpen}
      aria-pressed={inspectorOpen}
      onclick={oninspector}
      aria-label="Inspector (Ctrl+I)"
      title="Inspector (Ctrl+I)"
    >
      <Icon name="panelRight" size={16} />
    </button>
  {/if}
  <button
    class="icon-btn"
    onclick={onsettings}
    aria-label="Settings (Ctrl+,)"
    title="Settings (Ctrl+,)"
  >
    <Icon name="settings" size={16} />
  </button>
</header>

{#if menu}
  <div
    class="menu"
    role="menu"
    tabindex="-1"
    bind:this={menuEl}
    style:left="{menu.x}px"
    style:top="{menu.y}px"
    onpointerdown={(e) => e.stopPropagation()}
    onkeydown={menuKeys}
  >
    {#each menu.names as name (name)}
      <button
        role="menuitem"
        aria-current={segments.some((s) => s.path === joinPath(menu!.dir, name))}
        onclick={() => pick(name)}
      >
        {name}
      </button>
    {:else}
      <span class="none">No folders</span>
    {/each}
    {#if menu.more}<span class="none">and {menu.more} more</span>{/if}
  </div>
{/if}

<style>
  .toolbar {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 52px;
    padding: 0 12px;
    border-bottom: 1px solid var(--border-default);
  }

  .icon-btn {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-md);
    color: var(--text-secondary);
  }

  .icon-btn:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .icon-btn:active:not(:disabled) {
    background: var(--bg-pressed);
    transform: scale(var(--press-scale));
  }

  .icon-btn.on {
    background: var(--bg-selected);
    color: var(--text-primary);
  }

  .icon-btn:disabled {
    color: var(--text-tertiary);
  }

  .crumbs {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    padding-left: 6px;
    overflow: hidden;
  }

  .sep {
    display: flex;
    align-items: center;
    padding: 4px 2px;
    border-radius: var(--radius-sm);
    color: var(--text-tertiary);
  }

  .sep:hover,
  .sep.open {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .sep:active {
    background: var(--bg-pressed);
  }

  .tagview {
    display: flex;
    flex: 1;
    align-items: baseline;
    gap: var(--space-sm);
    min-width: 0;
    padding-left: var(--space-sm);
  }

  .tagview .label,
  .tagview .hint {
    color: var(--text-secondary);
  }

  .editor {
    position: relative;
    flex: 1;
    min-width: 0;
  }

  .editor input {
    width: 100%;
    padding: 5px var(--space-sm);
    border: 1px solid var(--accent-default);
    border-radius: var(--radius-md);
    background: var(--bg-window);
    color: var(--text-primary);
    font: inherit;
    outline: none;
  }

  .editor input.invalid {
    border-color: var(--status-danger);
  }

  .error {
    position: absolute;
    top: 100%;
    left: 0;
    margin: 4px 0 0;
    color: var(--status-danger);
    font-size: var(--font-size-caption);
  }

  .suggest,
  .menu {
    z-index: 40;
    border: 1px solid var(--border-default);
    border-radius: var(--radius-lg);
    background: var(--bg-window);
    box-shadow: var(--shadow-popover);
  }

  .suggest {
    position: absolute;
    top: 100%;
    left: 0;
    right: 0;
    margin: 4px 0 0;
    padding: var(--space-2xs);
    list-style: none;
  }

  .menu {
    position: fixed;
    min-width: 200px;
    max-width: 360px;
    max-height: 320px;
    padding: var(--space-2xs);
    overflow-y: auto;
  }

  .suggest button,
  .menu button {
    display: block;
    width: 100%;
    padding: var(--space-xs) var(--space-sm);
    border-radius: var(--radius-sm);
    color: var(--text-primary);
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .suggest .chosen button,
  .menu button:hover,
  .menu button:focus-visible {
    background: var(--bg-hover);
  }

  .menu button[aria-current="true"] {
    font-weight: var(--font-weight-semibold);
  }

  .none {
    display: block;
    padding: var(--space-xs) var(--space-sm);
    color: var(--text-tertiary);
    font-size: var(--font-size-caption);
  }

  .crumb {
    padding: 4px 6px;
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
    white-space: nowrap;
    transition:
      background-color var(--duration-fast) var(--ease-standard),
      box-shadow var(--duration-fast) var(--ease-standard);
  }

  .crumb:hover {
    background: var(--bg-hover);
  }

  .crumb:active {
    background: var(--bg-pressed);
  }

  .crumb.drop {
    background: var(--accent-subtle);
    outline: 2px solid var(--accent-default);
    outline-offset: -2px;
    box-shadow: inset 0 0 0 2px color-mix(in srgb, var(--accent-default) 18%, transparent);
  }

  .crumb.last {
    color: var(--text-primary);
    font-weight: var(--font-weight-semibold);
  }

  .switcher {
    position: relative;
    display: flex;
    gap: 2px;
    padding: 2px;
    border-radius: 9px;
    background: var(--bg-control);
  }

  .switcher-thumb {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 32px;
    height: 26px;
    border-radius: 7px;
    background: var(--bg-window);
    box-shadow: var(--shadow-raised);
    transform: translateX(calc(var(--idx, 0) * 34px));
    transition: transform var(--duration-base) var(--ease-emphasized);
    pointer-events: none;
  }

  .switcher button {
    position: relative;
    z-index: 1;
    display: grid;
    place-items: center;
    width: 32px;
    height: 26px;
    border-radius: 7px;
    color: var(--text-secondary);
    transition: color var(--duration-fast) var(--ease-standard);
  }

  .switcher button:active:not(.active) {
    background: var(--bg-pressed);
  }

  .switcher button.active {
    color: var(--text-primary);
  }
</style>
