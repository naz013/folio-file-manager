<script lang="ts">
  import { onMount } from "svelte";
  import type { Workspace } from "$lib/api/fs";

  let {
    workspace = null,
    summary = "",
    onsave,
    onclose,
  }: {
    /** When set, renames this workspace; when null, saves the current window as a new workspace. */
    workspace?: Workspace | null;
    /** Brief description of what will be saved (e.g. "3 tabs · dual pane"). */
    summary?: string;
    /** Resolves to an error message if saving fails, or null once saved. */
    onsave: (name: string) => Promise<string | null>;
    onclose: () => void;
  } = $props();

  let input: HTMLInputElement;
  /** Where focus was, so closing the dialog gives it back. */
  const opener = document.activeElement as HTMLElement | null;

  onMount(() => {
    input.focus();
    input.select();
    return () => opener?.focus?.();
  });

  // Start from the existing name when renaming; from then on the field belongs to the user.
  // svelte-ignore state_referenced_locally
  let name = $state(workspace?.name ?? "");
  let error = $state("");
  let saving = $state(false);

  async function submit() {
    if (saving) return;
    saving = true;
    error = (await onsave(name)) ?? "";
    saving = false;
  }

  function onkeydown(e: KeyboardEvent) {
    // Nothing behind the dialog may act on keys while it is open.
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      onclose();
    }
  }
</script>

<div class="backdrop" role="presentation" onpointerdown={onclose}>
  <div
    class="dialog"
    role="dialog"
    aria-modal="true"
    aria-labelledby="workspace-title"
    tabindex="-1"
    onpointerdown={(e) => e.stopPropagation()}
    {onkeydown}
  >
    <h2 id="workspace-title">{workspace ? "Rename workspace" : "Save workspace"}</h2>
    <p class="lead">
      {#if workspace}
        Change the name of this saved workspace. Its tabs and layout stay the same.
      {:else}
        Save this window's open tabs and dual-pane layout to switch back anytime.
        {#if summary}
          <span class="summary">({summary})</span>
        {/if}
      {/if}
    </p>

    <form
      onsubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <label class="field">
        <span>Name</span>
        <input
          bind:this={input}
          maxlength="60"
          spellcheck="false"
          placeholder="Work, Taxes, Photo Import…"
          bind:value={name}
          oninput={() => (error = "")}
        />
      </label>

      {#if error}
        <p class="error" role="alert">{error}</p>
      {/if}

      <footer>
        <span class="spacer"></span>
        <button type="button" class="plain" onclick={onclose}>Cancel</button>
        <button type="submit" class="primary" disabled={saving || !name.trim()}>
          {workspace ? "Rename" : "Save"}
        </button>
      </footer>
    </form>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 55;
    display: grid;
    place-items: center;
    background: var(--scrim);
  }

  .dialog {
    width: min(420px, calc(100vw - 2 * var(--space-xl)));
    max-height: calc(100vh - 2 * var(--space-xl));
    padding: var(--space-xl);
    overflow-y: auto;
    border: 1px solid var(--border-default);
    border-radius: var(--radius-xl);
    background: var(--bg-window);
    box-shadow: var(--shadow-popover);
    outline: none;
  }

  h2 {
    margin: 0;
    font-size: var(--font-size-title);
    font-weight: var(--font-weight-semibold);
  }

  .lead {
    margin: var(--space-xs) 0 var(--space-md);
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
  }

  .summary {
    color: var(--text-tertiary);
  }

  form {
    display: grid;
    gap: var(--space-md);
  }

  .field {
    display: grid;
    gap: var(--space-xs);
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  .field > span {
    color: var(--text-secondary);
    font-size: var(--font-size-caption);
  }

  input {
    min-width: 0;
    padding: var(--space-xs) var(--space-sm);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-md);
    background: var(--bg-control);
    color: var(--text-primary);
    font: inherit;
  }

  .error {
    margin: 0;
    color: var(--status-danger);
    font-size: var(--font-size-caption);
  }

  footer {
    display: flex;
    align-items: center;
    gap: var(--space-sm);
    padding-top: var(--space-md);
    border-top: 1px solid var(--border-default);
  }

  .spacer {
    flex: 1;
  }

  .primary,
  .plain {
    padding: var(--space-xs) var(--space-md);
    border-radius: var(--radius-md);
    font-weight: var(--font-weight-medium);
  }

  .primary {
    background: var(--accent-default);
    color: var(--text-on-accent);
  }

  .primary:disabled {
    background: var(--bg-control);
    color: var(--text-tertiary);
  }

  .plain {
    background: var(--bg-control);
  }
</style>
