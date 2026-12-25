<script lang="ts">
  import {
    DATE_CHIPS,
    KIND_CHIPS,
    type DateRange,
    type FileKind,
    type QuickFilter,
  } from "$lib/quickFilter";

  let {
    filter,
    shown,
    total,
    anyActive,
    ontoggleKind,
    ondate,
    onlarge,
    onclear,
    onclose,
  }: {
    filter: QuickFilter;
    /** How many items pass every filter, and how many the folder has. */
    shown: number;
    total: number;
    /** Whether anything filters the list, tags included. */
    anyActive: boolean;
    ontoggleKind: (kind: FileKind) => void;
    ondate: (range: DateRange) => void;
    onlarge: () => void;
    onclear: () => void;
    onclose: () => void;
  } = $props();

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }
</script>

<div class="bar" role="toolbar" aria-label="Quick filters" tabindex="-1" {onkeydown}>
  <div class="group" role="group" aria-label="Kind">
    {#each KIND_CHIPS as chip (chip.id)}
      <button
        class="chip"
        class:on={filter.kinds.includes(chip.id)}
        aria-pressed={filter.kinds.includes(chip.id)}
        onclick={() => ontoggleKind(chip.id)}>{chip.label}</button
      >
    {/each}
  </div>
  <div class="group" role="group" aria-label="Date modified">
    {#each DATE_CHIPS as chip (chip.id)}
      <button
        class="chip"
        class:on={filter.date === chip.id}
        aria-pressed={filter.date === chip.id}
        onclick={() => ondate(chip.id)}>{chip.label}</button
      >
    {/each}
  </div>
  <div class="group" role="group" aria-label="Size">
    <button class="chip" class:on={filter.large} aria-pressed={filter.large} onclick={onlarge}
      >Large &gt; 100 MB</button
    >
  </div>
  {#if anyActive}
    <button class="clear" onclick={onclear}>Clear filters</button>
  {/if}
  <span class="status" role="status" aria-live="polite">
    {#if anyActive}{shown.toLocaleString()} of {total.toLocaleString()} shown{/if}
  </span>
  <button class="close" onclick={onclose} aria-label="Hide quick filters" title="Hide quick filters"
    >Hide</button
  >
</div>

<style>
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-xs) var(--space-md);
    padding: var(--space-xs) var(--space-md);
    border-bottom: 1px solid var(--border-default);
    font-size: var(--font-size-caption);
  }

  .group {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-xs);
  }

  .chip {
    padding: var(--space-2xs) var(--space-sm);
    border: 1px solid var(--border-default);
    border-radius: 999px;
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
  }

  .chip:hover {
    background: var(--bg-hover);
  }

  .chip:active {
    background: var(--bg-pressed);
    transform: scale(var(--press-scale));
  }

  .chip.on {
    border-color: var(--accent-default);
    background: var(--accent-subtle);
    color: var(--text-primary);
  }

  .chip:focus-visible,
  .clear:focus-visible,
  .close:focus-visible {
    outline: 2px solid var(--accent-default);
    outline-offset: 1px;
  }

  .clear,
  .close {
    padding: var(--space-2xs) var(--space-sm);
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
  }

  .clear {
    text-decoration: underline;
  }

  .close {
    border-radius: var(--radius-md);
  }

  .close:hover {
    background: var(--bg-hover);
  }

  .close:active {
    background: var(--bg-pressed);
  }

  .status {
    margin-left: auto;
    color: var(--text-tertiary);
  }
</style>
