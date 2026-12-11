<script lang="ts">
  import { onMount } from "svelte";
  import { tagStoreError } from "$lib/api/fs";

  /** Why tags won't be saved; null while they are, or once the warning is dismissed. */
  let why = $state<string | null>(null);

  onMount(() => {
    tagStoreError().then(
      (error) => (why = error),
      () => {},
    );
  });
</script>

{#if why}
  <div class="warning" role="alert">
    <span>
      <strong>Tags aren't being saved.</strong> Folio can't open its tag database, so changes to
      tags and smart folders will be lost when you close it.
      <span class="why">{why}</span>
    </span>
    <button onclick={() => (why = null)}>Dismiss</button>
  </div>
{/if}

<style>
  .warning {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-md);
    padding: var(--space-sm) var(--space-lg);
    border-bottom: 1px solid var(--status-warning);
  }

  strong {
    font-weight: var(--font-weight-semibold);
  }

  .why {
    color: var(--text-secondary);
  }

  button {
    padding: var(--space-xs) var(--space-md);
    border-radius: var(--radius-md);
    background: var(--bg-control);
    white-space: nowrap;
  }
</style>
