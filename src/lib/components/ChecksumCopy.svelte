<script lang="ts">
  import { onDestroy } from "svelte";
  import { CLOUD_ONLY, startChecksum, type ChecksumJob } from "$lib/api/fs";

  /** "Copy SHA-256" from a menu or the palette: reads in the background, with a note that can
   *  stop it, and puts the hash on the clipboard when it is ready. */
  let { notify }: { notify: (text: string, error?: boolean) => void } = $props();

  // Raw: a deep `$state` would wrap the job in a proxy that is never equal to the job itself.
  let reading = $state.raw<{ name: string; job: ChecksumJob } | null>(null);
  /** A hash that could not be put on the clipboard by itself: the window was not in front. */
  let waiting = $state<{ name: string; hex: string } | null>(null);

  onDestroy(() => reading?.job.cancel());

  export async function start(path: string) {
    const name = path.split(/[\\/]/).pop() ?? path;
    reading?.job.cancel();
    waiting = null;
    const job = startChecksum(path, false);
    reading = { name, job };
    try {
      const found = await job.result;
      if (reading?.job !== job) return;
      reading = null;
      if (found) await put(name, found.sha256);
    } catch (e) {
      if (reading?.job !== job) return;
      reading = null;
      notify(
        String(e) === CLOUD_ONLY
          ? `${name} is only in the cloud, so Folio did not read it`
          : String(e),
        true,
      );
    }
  }

  async function put(name: string, hex: string) {
    try {
      await navigator.clipboard.writeText(hex);
      waiting = null;
      notify(`Copied SHA-256 of ${name}`);
    } catch {
      waiting = { name, hex };
    }
  }

  function stop() {
    reading?.job.cancel();
    reading = null;
    waiting = null;
  }
</script>

{#if reading || waiting}
  <div class="note motion-pop" role="status">
    {#if reading}
      <span>Calculating SHA-256 of {reading.name}…</span>
      <button onclick={stop}>Cancel</button>
    {:else if waiting}
      <span>SHA-256 of {waiting.name} is ready</span>
      <button onclick={() => waiting && put(waiting.name, waiting.hex)}>Copy</button>
      <button onclick={stop}>Dismiss</button>
    {/if}
  </div>
{/if}

<style>
  .note {
    position: fixed;
    left: 50%;
    bottom: 88px;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: var(--space-md);
    max-width: 560px;
    padding: var(--space-sm) var(--space-md);
    border-radius: var(--radius-lg);
    background: var(--text-primary);
    color: var(--bg-window);
    box-shadow: var(--shadow-popover);
    font-weight: var(--font-weight-medium);
  }

  span {
    overflow-wrap: anywhere;
  }

  button {
    flex-shrink: 0;
    color: inherit;
    font-weight: var(--font-weight-semibold);
    text-decoration: underline;
  }
</style>
