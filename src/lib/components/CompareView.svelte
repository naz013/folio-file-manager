<script lang="ts" module>
  const ROW_H = 40;
  const OVERSCAN = 4;
  /** Rows that arrive are put on screen this often. */
  const STEP_MS = 250;
</script>

<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { startCompare, type CompareOutcome } from "$lib/api/fs";
  import {
    countByStatus,
    noteText,
    STATUSES,
    toCopy,
    type CompareRow,
    type CompareSide,
    type CompareStatus,
  } from "$lib/compare";
  import { formatDate, formatSize } from "$lib/format";

  let {
    left,
    right,
    hidden,
    oncopy,
    onclose,
  }: {
    left: string;
    right: string;
    /** Whether hidden items are compared, as the folder views show them. */
    hidden: boolean;
    /** Asks about name clashes and starts copying these paths from `from`'s folder. */
    oncopy: (from: CompareSide, items: string[]) => Promise<void>;
    onclose: () => void;
  } = $props();

  let contents = $state(false);
  let rows = $state.raw<CompareRow[]>([]);
  let outcome = $state<CompareOutcome | null>(null);
  let failed = $state("");
  let running = $state(false);
  let busy = $state(false);
  const shownStatuses = new SvelteSet<CompareStatus>(["added", "removed", "modified", "skipped"]);

  let stop = () => {};
  /** Tells a comparison's answers from those of an older one. */
  let generation = 0;

  function compare(checkContents: boolean) {
    stop();
    const mine = ++generation;
    const all: CompareRow[] = [];
    let timer: ReturnType<typeof setTimeout> | undefined;
    const publish = () => {
      clearTimeout(timer);
      timer = undefined;
      if (mine === generation) rows = all.slice();
    };
    rows = [];
    outcome = null;
    failed = "";
    running = true;
    const job = startCompare(left, right, { contents: checkContents, hidden }, (event) => {
      if (mine !== generation) return;
      if (event.kind === "rows") {
        all.push(...event.rows);
        timer ??= setTimeout(publish, STEP_MS);
      } else {
        publish();
        outcome = event;
        running = false;
      }
    });
    stop = () => {
      job.cancel();
      clearTimeout(timer);
    };
    job.done.catch((e) => {
      if (mine !== generation) return;
      failed = String(e);
      running = false;
    });
  }

  // Again whenever the folders or what is checked change.
  $effect(() => {
    void [left, right, hidden];
    const checkContents = contents;
    untrack(() => compare(checkContents));
  });

  let dialog: HTMLElement;
  /** Where focus was, so closing the dialog gives it back. */
  const opener = document.activeElement as HTMLElement | null;
  onMount(() => {
    dialog.focus();
    return () => {
      generation++;
      stop();
      opener?.focus?.();
    };
  });

  const counts = $derived(countByStatus(rows));
  const visible = $derived(rows.filter((row) => shownStatuses.has(row.status)));
  // Worked out once the rows have stopped arriving: the buttons wait for that anyway.
  const toRight = $derived(running ? [] : toCopy(rows, "left"));
  const toLeft = $derived(running ? [] : toCopy(rows, "right"));

  let top = $state(0);
  let height = $state(0);
  const first = $derived(Math.max(0, Math.floor(top / ROW_H) - OVERSCAN));
  const last = $derived(Math.min(visible.length, Math.ceil((top + height) / ROW_H) + OVERSCAN));

  const label = (status: CompareStatus) => STATUSES.find((s) => s.status === status)?.label;
  const sizeOf = (size: number | null, row: CompareRow, side: CompareSide) => {
    if (row.status === (side === "left" ? "added" : "removed")) return "—";
    if (size != null) return formatSize(size);
    return row.isDir ? "Folder" : "";
  };

  function toggle(status: CompareStatus) {
    if (shownStatuses.has(status)) shownStatuses.delete(status);
    else shownStatuses.add(status);
  }

  async function copy(from: CompareSide, items: string[]) {
    if (busy) return;
    busy = true;
    // The button is disabled from here: keep Escape working meanwhile.
    dialog.focus();
    try {
      await oncopy(from, items);
    } finally {
      busy = false;
      // The button was disabled and a question may have closed: take the keyboard back.
      await tick();
      dialog?.focus();
    }
  }

  function stopComparing() {
    stop();
    running = false;
    outcome = {
      scanned: rows.length,
      identical: counts.identical,
      cancelled: true,
      truncated: false,
    };
    dialog.focus();
  }

  function onkeydown(e: KeyboardEvent) {
    // Nothing behind the dialog may act on keys while it is open.
    e.stopPropagation();
    // The webview would reload the page.
    if (e.key === "F5") e.preventDefault();
    if (e.key === "Escape") {
      e.preventDefault();
      onclose();
    }
  }
</script>

<div class="backdrop" role="presentation">
  <div
    bind:this={dialog}
    class="dialog"
    role="dialog"
    aria-modal="true"
    aria-labelledby="compare-title"
    tabindex="-1"
    {onkeydown}
  >
    <header>
      <h2 id="compare-title">Compare folders</h2>
      <label>
        <input type="checkbox" bind:checked={contents} />
        Check file contents
      </label>
    </header>

    <dl class="folders">
      <dt>Left</dt>
      <dd title={left}>{left}</dd>
      <dt>Right</dt>
      <dd title={right}>{right}</dd>
    </dl>

    <div class="filters" role="group" aria-label="Show">
      {#each STATUSES as { status, label: name } (status)}
        <button aria-pressed={shownStatuses.has(status)} onclick={() => toggle(status)}>
          {name}
          <span class="count">
            {(status === "identical" && outcome
              ? outcome.identical
              : counts[status]
            ).toLocaleString()}
          </span>
        </button>
      {/each}
    </div>
    <p class="legend">
      Removed: only on the left. Added: only on the right.{#if !hidden}
        Hidden items are not compared.{/if}
    </p>

    {#if outcome?.truncated}
      <p class="banner" role="status">
        There are more items than can be listed. Compare smaller folders to see them all.
      </p>
    {/if}
    {#if outcome?.cancelled}
      <p class="banner" role="status">Stopped: the list is not complete.</p>
    {/if}

    <!-- The list takes the keyboard so the arrow keys scroll it. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div
      class="list"
      role="list"
      tabindex="0"
      aria-label="Differences"
      bind:clientHeight={height}
      onscroll={(e) => (top = e.currentTarget.scrollTop)}
    >
      {#if failed}
        <p class="empty" role="alert">{failed}</p>
      {:else if !visible.length}
        <p class="empty">
          {#if running}
            Comparing…
          {:else if rows.length || outcome?.identical}
            Nothing to show with these filters
          {:else}
            Both folders are empty
          {/if}
        </p>
      {:else}
        <div class="space" style:height="{visible.length * ROW_H}px">
          {#each visible.slice(first, last) as row, i (row)}
            <div
              class="row"
              role="listitem"
              aria-posinset={first + i + 1}
              aria-setsize={visible.length}
              style:top="{(first + i) * ROW_H}px"
              style:height="{ROW_H}px"
            >
              <span class="status {row.status}">{label(row.status)}</span>
              <span class="what">
                <span class="path" title={row.path}>{row.path}</span>
                <span class="note">{noteText(row)}</span>
              </span>
              {#each ["left", "right"] as const as side (side)}
                <span class="facts">
                  <span>{sizeOf(side === "left" ? row.leftSize : row.rightSize, row, side)}</span>
                  <span class="note">
                    {formatDate(side === "left" ? row.leftModified : row.rightModified)}
                  </span>
                </span>
              {/each}
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <footer>
      <span class="progress" role="status">
        {#if busy}
          Checking names…
        {:else if running}
          Comparing… {rows.length.toLocaleString()} listed
          <button class="link" onclick={stopComparing}>Stop</button>
        {:else if outcome}
          {outcome.scanned.toLocaleString()} compared
        {/if}
      </span>
      <button disabled={running || busy || !toLeft.length} onclick={() => copy("right", toLeft)}>
        ← Copy {running ? "" : toLeft.length.toLocaleString()} to left
      </button>
      <button disabled={running || busy || !toRight.length} onclick={() => copy("left", toRight)}>
        Copy {running ? "" : toRight.length.toLocaleString()} to right →
      </button>
      <button class="primary" onclick={onclose}>Close</button>
    </footer>
    <p class="legend end">
      Copies what is missing or newer on the other side. A replaced file goes to the Recycle Bin,
      and the copy can be undone.
    </p>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: grid;
    place-items: center;
    background: var(--scrim);
  }

  .dialog {
    display: flex;
    flex-direction: column;
    width: min(880px, calc(100vw - 2 * var(--space-lg)));
    height: min(640px, calc(100vh - 2 * var(--space-lg)));
    padding: var(--space-lg);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-xl);
    background: var(--bg-window);
    box-shadow: var(--shadow-popover);
    outline: none;
  }

  header,
  footer {
    display: flex;
    align-items: center;
    gap: var(--space-sm);
  }

  header {
    justify-content: space-between;
  }

  header label {
    display: flex;
    align-items: center;
    gap: var(--space-xs);
  }

  h2 {
    margin: 0;
    font-size: var(--font-size-title);
    font-weight: var(--font-weight-semibold);
  }

  .folders {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--space-2xs) var(--space-sm);
    margin: var(--space-sm) 0;
    font-size: var(--font-size-caption);
  }

  dt {
    color: var(--text-tertiary);
    font-weight: var(--font-weight-semibold);
  }

  dd {
    overflow: hidden;
    margin: 0;
    color: var(--text-secondary);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-xs);
  }

  button {
    padding: var(--space-xs) var(--space-md);
    border-radius: var(--radius-md);
    background: var(--bg-control);
    color: var(--text-primary);
    font-weight: var(--font-weight-medium);
  }

  button:disabled {
    opacity: 0.5;
  }

  .filters button[aria-pressed="true"],
  button.primary {
    background: var(--accent-default);
    color: var(--text-on-accent);
  }

  .count {
    font-variant-numeric: tabular-nums;
  }

  .legend,
  .banner {
    margin: var(--space-xs) 0 0;
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
  }

  .legend.end {
    text-align: right;
  }

  .banner {
    padding: var(--space-xs) var(--space-sm);
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--status-warning) 14%, transparent);
  }

  .list {
    flex: 1;
    min-height: 0;
    margin: var(--space-sm) 0;
    overflow: auto;
    border: 1px solid var(--border-default);
    border-radius: var(--radius-md);
    outline: none;
  }

  .list:focus-visible {
    outline: 2px solid var(--accent-default);
    outline-offset: -2px;
  }

  .empty {
    margin: 0;
    padding: var(--space-xl);
    color: var(--text-secondary);
    text-align: center;
  }

  .space {
    position: relative;
  }

  .row {
    position: absolute;
    left: 0;
    right: 0;
    display: grid;
    grid-template-columns: 80px minmax(0, 1fr) 130px 130px;
    align-items: center;
    gap: var(--space-sm);
    padding: 0 var(--space-sm);
  }

  .status {
    font-size: var(--font-size-caption);
    font-weight: var(--font-weight-semibold);
    color: var(--text-secondary);
  }

  .status.added {
    color: var(--status-success);
  }

  .status.removed {
    color: var(--status-danger);
  }

  .status.modified {
    color: var(--status-warning);
  }

  .what,
  .facts {
    display: flex;
    flex-direction: column;
    min-width: 0;
    line-height: 1.3;
  }

  .facts {
    align-items: flex-end;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .note {
    overflow: hidden;
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  footer .progress {
    flex: 1;
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
  }

  .link {
    padding: 0;
    background: none;
    color: var(--text-secondary);
    text-decoration: underline;
  }
</style>
