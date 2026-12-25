<script lang="ts" module>
  import type { IconName } from "./Icon.svelte";

  export interface MenuEntry {
    label: string;
    /** Optional 16px leading icon for faster visual scanning. */
    icon?: IconName;
    /** Marks a toggleable option as currently active (shows a checkmark in the icon column). */
    checked?: boolean;
    /** The keyboard shortcut that does the same, shown at the right. */
    hint?: string;
    /** Who the entry comes from (a plugin's name), shown at the right as plain text. */
    source?: string;
    disabled?: boolean;
    danger?: boolean;
    run: () => void;
  }

  export interface SubmenuEntry {
    label: string;
    icon?: IconName;
    disabled?: boolean;
    submenu: ("separator" | MenuEntry)[];
  }

  export interface TagDot {
    id: number;
    name: string;
    color: string;
    state: "all" | "some" | "none";
    run: () => void;
  }

  export type MenuItem =
    | "separator"
    | MenuEntry
    | SubmenuEntry
    /** Inline row of colour tag dots (see docs/DESIGN.md). */
    | { tags: TagDot[]; label?: string }
    /**
     * Entries from one source under a heading Folio draws, so they can't pass for its own. The
     * heading labels the group for screen readers; keyboard movement runs through it as usual.
     */
    | { group: string; entries: MenuEntry[] };

  export function isSubmenu(item: MenuItem): item is SubmenuEntry {
    return typeof item === "object" && "submenu" in item;
  }

  export function isTagRow(item: MenuItem): item is { tags: TagDot[]; label?: string } {
    return typeof item === "object" && "tags" in item;
  }

  /** Whether any direct entry in `items` needs the leading icon/check gutter. */
  export function hasIcons(items: MenuItem[]): boolean {
    for (const item of items) {
      if (item === "separator" || isTagRow(item)) continue;
      if ("group" in item) {
        if (item.entries.some((e) => e.icon || e.checked)) return true;
      } else if (isSubmenu(item)) {
        if (item.icon) return true;
      } else if (item.icon || item.checked) {
        return true;
      }
    }
    return false;
  }
</script>

<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import Icon from "./Icon.svelte";

  let {
    items,
    x,
    y,
    onclose,
  }: {
    items: MenuItem[];
    x: number;
    y: number;
    onclose: () => void;
  } = $props();

  let el: HTMLElement;
  let left = $state(0);
  let top = $state(0);
  let placed = $state(false);
  /** Where focus was, so closing the menu gives it back. */
  const opener = document.activeElement as HTMLElement | null;

  /** Currently open submenu (index in `items`), its element, and placed coordinates. */
  let openSub = $state<{
    index: number;
    label: string;
    items: ("separator" | MenuEntry)[];
    x: number;
    y: number;
    placed: boolean;
    trigger: HTMLElement;
  } | null>(null);
  let subEl = $state<HTMLElement>();
  let subTimer: ReturnType<typeof setTimeout> | null = null;

  const mainIcons = $derived(hasIcons(items));
  const subIcons = $derived(openSub ? hasIcons(openSub.items) : false);

  /** Navigable rows inside a menu panel (each tag-row counts as one stop, entering its first dot). */
  function navStops(panel: HTMLElement): HTMLElement[] {
    const stops: HTMLElement[] = [];
    for (const node of panel.querySelectorAll<HTMLElement>(
      ":scope > button:not(:disabled), :scope > .group > button:not(:disabled), :scope > .tag-row",
    )) {
      if (node.classList.contains("tag-row")) {
        const first = node.querySelector<HTMLElement>("button:not(:disabled)");
        if (first) stops.push(first);
      } else {
        stops.push(node);
      }
    }
    return stops;
  }

  onMount(async () => {
    left = x;
    top = y;
    await tick();
    if (!el) return;
    // Keep the whole menu on screen: open up or to the left when there is no room.
    // Measured without transforms: the pop-in animation has it slightly scaled down.
    const box = { width: el.offsetWidth, height: el.offsetHeight };
    left = Math.max(0, Math.min(x, window.innerWidth - box.width));
    top = Math.max(0, y + box.height > window.innerHeight ? y - box.height : y);
    placed = true;
    // A hidden element can't take focus: let it show first.
    await tick();
    if (!el) return;
    navStops(el)[0]?.focus();
  });

  onDestroy(clearSubTimer);

  function clearSubTimer() {
    if (subTimer) {
      clearTimeout(subTimer);
      subTimer = null;
    }
  }

  async function showSubmenu(
    index: number,
    label: string,
    subItems: ("separator" | MenuEntry)[],
    trigger: HTMLElement,
    focusFirst: boolean,
  ) {
    clearSubTimer();
    const rect = trigger.getBoundingClientRect();
    openSub = {
      index,
      label,
      items: subItems,
      x: rect.right - 2,
      y: rect.top - 4,
      placed: false,
      trigger,
    };
    await tick();
    if (!subEl || openSub?.index !== index) return;
    const w = subEl.offsetWidth;
    const h = subEl.offsetHeight;
    const sx =
      rect.right - 2 + w <= window.innerWidth ? rect.right - 2 : Math.max(0, rect.left - w + 2);
    const sy = Math.max(4, Math.min(rect.top - 4, window.innerHeight - h - 4));
    openSub = { ...openSub, x: sx, y: sy, placed: true };
    if (focusFirst) {
      await tick();
      if (subEl) navStops(subEl)[0]?.focus();
    }
  }

  function closeSubmenu(restoreFocus = false) {
    clearSubTimer();
    const trigger = openSub?.trigger;
    openSub = null;
    if (restoreFocus) trigger?.focus();
  }

  function scheduleSubmenu(
    index: number,
    label: string,
    subItems: ("separator" | MenuEntry)[],
    trigger: HTMLElement,
  ) {
    clearSubTimer();
    if (openSub?.index === index) return;
    subTimer = setTimeout(() => showSubmenu(index, label, subItems, trigger, false), 90);
  }

  function scheduleCloseSub() {
    if (!openSub) return;
    clearSubTimer();
    subTimer = setTimeout(() => {
      openSub = null;
    }, 120);
  }

  function onkeydown(e: KeyboardEvent, inSub = false) {
    // Nothing behind the menu may act on these keys.
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      if (inSub) closeSubmenu(true);
      else dismiss();
      return;
    }
    if (e.key === "Tab") {
      e.preventDefault();
      dismiss();
      return;
    }
    const active = document.activeElement as HTMLElement | null;
    // Left/Right inside the inline colour tag row steps between dots.
    const tagRow = active?.closest<HTMLElement>(".tag-row");
    if (tagRow && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
      const dots = [...tagRow.querySelectorAll<HTMLElement>("button:not(:disabled)")];
      const at = dots.indexOf(active!);
      if (at >= 0) {
        e.preventDefault();
        const step = e.key === "ArrowRight" ? 1 : -1;
        dots[(at + step + dots.length) % dots.length]?.focus();
        return;
      }
    }
    if (inSub && e.key === "ArrowLeft") {
      e.preventDefault();
      closeSubmenu(true);
      return;
    }
    if (!inSub && e.key === "ArrowRight" && active?.dataset.submenuIndex !== undefined) {
      const idx = Number(active.dataset.submenuIndex);
      const entry = items[idx];
      if (entry && isSubmenu(entry) && !entry.disabled) {
        e.preventDefault();
        showSubmenu(idx, entry.label, entry.submenu, active, true);
      }
      return;
    }
    const panel = inSub ? subEl : el;
    if (!panel) return;
    const all = navStops(panel);
    if (!all.length) return;
    const currentStop = tagRow
      ? tagRow.querySelector<HTMLElement>("button:not(:disabled)")
      : active;
    const at = currentStop ? all.indexOf(currentStop) : -1;
    let next: HTMLElement | undefined;
    if (e.key === "ArrowDown") next = all[(at + 1) % all.length];
    else if (e.key === "ArrowUp")
      next = all[at < 0 ? all.length - 1 : (at - 1 + all.length) % all.length];
    else if (e.key === "Home") next = all[0];
    else if (e.key === "End") next = all[all.length - 1];
    else return;
    e.preventDefault();
    if (!inSub && openSub && next !== openSub.trigger) closeSubmenu(false);
    next?.focus();
  }

  function choose(run: () => void) {
    clearSubTimer();
    onclose();
    // An action that moves focus itself (renaming) does so after this.
    opener?.focus?.();
    run();
  }

  /** Escape or Tab: back to where the user was. */
  function dismiss() {
    clearSubTimer();
    onclose();
    opener?.focus?.();
  }
</script>

<svelte:window
  onpointerdown={onclose}
  onblur={onclose}
  onresize={onclose}
  oncontextmenu={(e) => e.preventDefault()}
/>

<!-- Pointer events inside the menu must not reach the window handler that closes it. -->
<div
  bind:this={el}
  class="menu"
  role="menu"
  aria-label="Actions"
  aria-orientation="vertical"
  tabindex="-1"
  style:visibility={placed ? "visible" : "hidden"}
  style:left="{left}px"
  style:top="{top}px"
  onpointerdown={(e) => e.stopPropagation()}
  onkeydown={(e) => onkeydown(e, false)}
>
  {#each items as item, i (i)}
    {#if item === "separator"}
      <div class="sep" role="separator"></div>
    {:else if isTagRow(item)}
      <div
        class="tag-row"
        role="group"
        aria-label={item.label ?? "Color tags"}
        onpointerenter={scheduleCloseSub}
      >
        {#each item.tags as dot (dot.id)}
          <button
            class="tag-dot"
            class:all={dot.state === "all"}
            class:some={dot.state === "some"}
            role="menuitemcheckbox"
            aria-checked={dot.state === "all" ? "true" : dot.state === "some" ? "mixed" : "false"}
            aria-label="Tag: {dot.name}"
            title="{dot.name} ({dot.id})"
            onclick={() => choose(dot.run)}
          >
            <span class="swatch" style:background={dot.color}>
              {#if dot.state === "all"}
                <span class="mark" aria-hidden="true"></span>
              {:else if dot.state === "some"}
                <span class="partial" aria-hidden="true"></span>
              {/if}
            </span>
          </button>
        {/each}
      </div>
    {:else if "group" in item}
      <div class="group" role="group" aria-label={item.group}>
        <div class="heading" aria-hidden="true">{item.group}</div>
        {#each item.entries as entry, j (j)}
          {@render row(entry, mainIcons, false)}
        {/each}
      </div>
    {:else if isSubmenu(item)}
      <button
        role="menuitem"
        class:sub-open={openSub?.index === i}
        aria-haspopup="menu"
        aria-expanded={openSub?.index === i}
        data-submenu-index={i}
        disabled={item.disabled}
        onpointerenter={(e) =>
          !item.disabled && scheduleSubmenu(i, item.label, item.submenu, e.currentTarget)}
        onclick={(e) =>
          !item.disabled && showSubmenu(i, item.label, item.submenu, e.currentTarget, true)}
      >
        <span class="label">
          {#if mainIcons}
            <span class="lead" aria-hidden="true">
              {#if item.icon}<Icon name={item.icon} size={15} />{/if}
            </span>
          {/if}
          <span>{item.label}</span>
        </span>
        <span class="chevron" aria-hidden="true"><Icon name="chevronRight" size={13} /></span>
      </button>
    {:else}
      {@render row(item, mainIcons, false)}
    {/if}
  {/each}
</div>

{#if openSub}
  <div
    bind:this={subEl}
    class="menu submenu"
    role="menu"
    aria-label={openSub.label}
    aria-orientation="vertical"
    tabindex="-1"
    style:visibility={openSub.placed ? "visible" : "hidden"}
    style:left="{openSub.x}px"
    style:top="{openSub.y}px"
    onpointerdown={(e) => e.stopPropagation()}
    onpointerenter={clearSubTimer}
    onkeydown={(e) => onkeydown(e, true)}
  >
    {#each openSub.items as subItem, j (j)}
      {#if subItem === "separator"}
        <div class="sep" role="separator"></div>
      {:else}
        {@render row(subItem, subIcons, true)}
      {/if}
    {/each}
  </div>
{/if}

{#snippet row(item: MenuEntry, showLead: boolean, inSub: boolean)}
  <button
    role={item.checked !== undefined ? "menuitemcheckbox" : "menuitem"}
    aria-checked={item.checked !== undefined ? (item.checked ? "true" : "false") : undefined}
    class:danger={item.danger}
    disabled={item.disabled}
    aria-label={item.source ? `${item.label}, from ${item.source}` : undefined}
    onpointerenter={inSub ? undefined : scheduleCloseSub}
    onclick={() => choose(item.run)}
  >
    <span class="label">
      {#if showLead}
        <span class="lead" aria-hidden="true">
          {#if item.checked}
            <Icon name="check" size={14} stroke={2.2} />
          {:else if item.icon}
            <Icon name={item.icon} size={15} />
          {/if}
        </span>
      {/if}
      <span>{item.label}</span>
    </span>
    {#if item.hint}<kbd>{item.hint}</kbd>{/if}
    {#if item.source}<span class="source">{item.source}</span>{/if}
  </button>
{/snippet}

<style>
  .menu {
    position: fixed;
    z-index: 60;
    min-width: 220px;
    max-height: calc(100vh - 2 * var(--space-md));
    overflow-y: auto;
    padding: var(--space-2xs);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-lg);
    background: var(--bg-window);
    box-shadow: var(--shadow-popover);
    outline: none;
  }

  .submenu {
    z-index: 61;
    min-width: 190px;
  }

  button {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-xl);
    width: 100%;
    padding: var(--space-xs) var(--space-sm);
    border-radius: var(--radius-sm);
    color: var(--text-primary);
    text-align: left;
  }

  button:hover:not(:disabled),
  button:focus,
  button.sub-open {
    background: var(--bg-hover);
    outline: none;
  }

  button:active:not(:disabled) {
    background: var(--bg-pressed);
  }

  button:focus-visible {
    outline: 2px solid var(--accent-default);
    outline-offset: -2px;
  }

  button:disabled {
    color: var(--text-tertiary);
  }

  button.danger {
    color: var(--status-danger);
  }

  .label {
    display: inline-flex;
    align-items: center;
    gap: var(--space-sm);
    min-width: 0;
  }

  .lead {
    display: inline-grid;
    place-items: center;
    width: 16px;
    height: 16px;
    flex-shrink: 0;
    color: var(--text-secondary);
  }

  button.danger .lead {
    color: var(--status-danger);
  }

  .chevron {
    display: inline-grid;
    place-items: center;
    color: var(--text-tertiary);
    flex-shrink: 0;
  }

  kbd {
    color: var(--text-tertiary);
    font: inherit;
    font-size: var(--font-size-caption);
  }

  .heading {
    padding: var(--space-xs) var(--space-sm) var(--space-2xs);
    color: var(--text-tertiary);
    font-size: var(--font-size-caption);
    font-weight: var(--font-weight-semibold);
    text-transform: uppercase;
  }

  .source {
    min-width: 0;
    max-width: 14em;
    overflow: hidden;
    color: var(--text-tertiary);
    font-size: var(--font-size-caption);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .sep {
    height: 1px;
    margin: var(--space-2xs) var(--space-xs);
    background: var(--border-default);
  }

  .tag-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2xs);
    padding: var(--space-xs) var(--space-sm);
  }

  .tag-dot {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: var(--radius-full);
    justify-content: center;
  }

  .tag-dot:hover .swatch {
    transform: scale(1.15);
  }

  .tag-dot:active .swatch {
    transform: scale(0.95);
  }

  .swatch {
    display: grid;
    place-items: center;
    width: 14px;
    height: 14px;
    border-radius: var(--radius-full);
    transition: transform var(--duration-fast) var(--ease-standard);
  }

  .tag-dot.all .swatch,
  .tag-dot.some .swatch {
    outline: 2px solid var(--bg-window);
    box-shadow: 0 0 0 3.5px var(--accent-default);
  }

  .mark {
    width: 5px;
    height: 5px;
    border-radius: var(--radius-full);
    background: var(--bg-window);
  }

  .partial {
    width: 6px;
    height: 2px;
    border-radius: var(--radius-full);
    background: var(--bg-window);
  }
</style>
