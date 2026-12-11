<script lang="ts">
  import { CLOUD_ONLY, startChecksum, type ChecksumJob } from "$lib/api/fs";
  import {
    ALGORITHM_NAMES,
    matches,
    pastedHash,
    type Algorithm,
    type Digests,
  } from "$lib/checksum";
  import Icon from "./Icon.svelte";

  /** Checksums of one file, computed only when asked. The caller keys this by the file's path,
   *  size and time, so a changed file never keeps an old answer. */
  let { path }: { path: string } = $props();

  let digests = $state<Digests | null>(null);
  let busy = $state(false);
  let error = $state("");
  let expected = $state("");
  let copied = $state<Algorithm | null>(null);

  const pasted = $derived(pastedHash(expected));
  const verdict = $derived(pasted && digests ? matches(pasted, digests) : null);
  const rows = $derived.by(() => {
    if (!digests) return [];
    return (["sha256", "sha1", "md5"] as const).flatMap((kind) => {
      const hex = digests?.[kind];
      return hex ? [{ kind, hex }] : [];
    });
  });

  let job: ChecksumJob | null = null;
  // Going to another file stops the read, and an answer that still arrives is dropped.
  $effect(() => () => cancel());

  async function compute(older: boolean) {
    job?.cancel();
    const mine = startChecksum(path, older);
    job = mine;
    busy = true;
    error = "";
    try {
      const found = await mine.result;
      if (job !== mine) return;
      if (found) digests = found;
    } catch (e) {
      if (job !== mine) return;
      error =
        String(e) === CLOUD_ONLY
          ? "Only in the cloud. Folio won't download it to compute a checksum."
          : String(e);
    }
    job = null;
    busy = false;
    // A hash of another kind may have been pasted while this one was being computed.
    if (!error && digests) computeForPasted();
  }

  /** Computes what is needed to compare with the pasted hash. */
  function computeForPasted() {
    if (busy || !pasted || (digests && matches(pasted, digests) !== null)) return;
    compute(pasted.algorithm !== "sha256");
  }

  function cancel() {
    job?.cancel();
    job = null;
    busy = false;
  }

  async function copy(kind: Algorithm, hex: string) {
    try {
      await navigator.clipboard.writeText(hex);
      copied = kind;
    } catch {
      error = "Could not copy to the clipboard";
    }
  }
</script>

<section>
  <h3>Checksums</h3>

  {#each rows as row (row.kind)}
    <div class="digest">
      <span class="label">{ALGORITHM_NAMES[row.kind]}</span>
      <button
        class="action"
        onclick={() => copy(row.kind, row.hex)}
        aria-label="Copy {ALGORITHM_NAMES[row.kind]}"
      >
        {copied === row.kind ? "Copied" : "Copy"}
      </button>
      <code>{row.hex}</code>
    </div>
  {/each}

  {#if busy}
    <div class="line" role="status">
      <span class="note">Calculating…</span>
      <button class="action" onclick={cancel}>Cancel</button>
    </div>
  {:else if !digests}
    <button class="action" onclick={() => compute(false)}>Calculate SHA-256</button>
  {:else if !digests.sha1}
    <button class="action" onclick={() => compute(true)}>Also SHA-1 and MD5</button>
  {/if}

  <input
    type="text"
    placeholder="Compare with hash…"
    aria-label="Compare with hash"
    spellcheck="false"
    autocomplete="off"
    bind:value={expected}
    oninput={computeForPasted}
  />

  <div aria-live="polite">
    {#if expected.trim() && !pasted}
      <p class="note">That is not a SHA-256, SHA-1 or MD5 hash.</p>
    {:else if pasted && verdict !== null}
      <p class="verdict" class:match={verdict}>
        <Icon name={verdict ? "check" : "x"} />
        {verdict ? "Match" : "Mismatch"} ({ALGORITHM_NAMES[pasted.algorithm]})
      </p>
    {/if}
  </div>

  {#if error}<p class="note error" role="alert">{error}</p>{/if}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-xs);
    font-size: var(--font-size-caption);
  }

  h3 {
    margin: 0;
    color: var(--text-tertiary);
    font-size: var(--font-size-caption);
    font-weight: var(--font-weight-semibold);
    letter-spacing: 0.4px;
    text-transform: uppercase;
  }

  .digest {
    display: grid;
    grid-template-columns: 1fr auto;
    align-items: center;
    gap: var(--space-2xs) var(--space-sm);
  }

  .label {
    color: var(--text-secondary);
  }

  code {
    grid-column: 1 / -1;
    overflow-wrap: anywhere;
    user-select: text;
  }

  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .action {
    align-self: flex-start;
    padding: var(--space-2xs) var(--space-sm);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
  }

  .action:hover {
    background: var(--bg-hover);
  }

  input {
    width: 100%;
    box-sizing: border-box;
    padding: var(--space-2xs) var(--space-sm);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-sm);
    background: var(--bg-window);
    color: var(--text-primary);
    font: inherit;
  }

  p {
    margin: 0;
  }

  .note {
    color: var(--text-secondary);
  }

  .verdict {
    display: flex;
    align-items: center;
    gap: var(--space-xs);
    color: var(--status-danger);
    font-weight: var(--font-weight-semibold);
  }

  .verdict.match {
    color: var(--status-success);
  }

  .error {
    color: var(--text-primary);
  }
</style>
