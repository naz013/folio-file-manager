<script lang="ts">
  import { getVersion } from "@tauri-apps/api/app";
  import { onMount, tick } from "svelte";
  import {
    crashClear,
    crashSet,
    crashState,
    defaultManagerSet,
    defaultManagerState,
    historyClear,
    listDir,
    openPath,
    tagsExport,
    type CrashState,
  } from "$lib/api/fs";
  import { SCALE_STOPS, nearestStop } from "$lib/gridScale";
  import type { Motion } from "$lib/motion";
  import { clearRecent } from "$lib/palette";
  import { plugins } from "$lib/plugins.svelte";
  import { SPRING_DELAYS_MS, settings, updateSettings } from "$lib/settings.svelte";
  import { ACCENTS, PALETTES, themes, type Accent, type Palette, type Theme } from "$lib/theme";
  import { checkForUpdate, updateStatusText, updates } from "$lib/updates.svelte";

  /** Fast scan reads the NTFS file table, so only Windows offers it. */
  const onWindows = navigator.userAgent.includes("Windows");

  const enabledPlugins = $derived(plugins.list.filter((p) => p.enabled).length);

  let {
    theme,
    ontheme,
    palette,
    onpalette,
    accent,
    onaccent,
    onabout,
    onshortcuts,
    onhelp,
    onplugins,
    onclearhistory,
  }: {
    theme: Theme;
    ontheme: (theme: Theme) => void;
    palette: Palette;
    onpalette: (palette: Palette) => void;
    accent: Accent;
    onaccent: (accent: Accent) => void;
    /** Open the About dialog. */
    onabout: () => void;
    /** Open the list of keyboard shortcuts. */
    onshortcuts: () => void;
    /** Open the help topics. */
    onhelp: () => void;
    /** Open the Plugins screen. */
    onplugins: () => void;
    /** Called after navigation history is cleared so open palettes refresh. */
    onclearhistory?: () => void;
  } = $props();

  const onMac = navigator.userAgent.includes("Mac");
  let systemDark = $state(
    typeof window !== "undefined" && window.matchMedia("(prefers-color-scheme: dark)").matches,
  );
  const isDark = $derived(theme === "dark" || (theme === "system" && systemDark));

  onMount(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (e: MediaQueryListEvent) => (systemDark = e.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  });

  /** Whether folders open with Folio; null until the system has been asked. */
  let opensFolders = $state<boolean | null>(null);
  /** Why the last change was refused, in words. */
  let opensFoldersError = $state("");
  let changingOpens = $state(false);

  async function setOpensFolders(on: boolean) {
    if (changingOpens) return;
    changingOpens = true;
    opensFoldersError = "";
    try {
      opensFolders = await defaultManagerSet(on);
    } catch (e) {
      opensFoldersError = String(e);
      // The switch shows what the system says, not what was asked.
      opensFolders = await defaultManagerState().catch(() => opensFolders);
    } finally {
      changingOpens = false;
    }
  }

  let dialog: HTMLElement;
  onMount(() => {
    dialog.focus();
    if (isCustom) custom = settings.startLocation;
    defaultManagerState().then(
      (on) => (opensFolders = on),
      () => (opensFolders = null),
    );
  });

  /** What the last tags export did, in words. */
  let tagsNote = $state(
    "Saves a Folio tags.json file in Documents. It lists the paths of your tagged files, so keep it private. On the other computer, open it in Folio and choose Import tags from its right-click menu.",
  );

  let exporting = $state(false);

  async function exportTags() {
    if (exporting) return;
    exporting = true;
    try {
      const done = await tagsExport();
      const left = done.leftOut ? ` ${done.leftOut} could not be found and were left out.` : "";
      tagsNote = `Saved ${done.path}: ${done.tags} tags, ${done.files} tagged files.${left}`;
    } catch (e) {
      tagsNote = String(e);
    } finally {
      exporting = false;
    }
  }

  let historyNote = $state("");
  let clearingHistory = $state(false);

  async function clearNavHistory() {
    if (clearingHistory) return;
    clearingHistory = true;
    try {
      await historyClear();
      clearRecent();
      historyNote = "Navigation history cleared.";
      onclearhistory?.();
    } catch (e) {
      historyNote = String(e);
    } finally {
      clearingHistory = false;
    }
  }

  let version = $state("");
  onMount(() => {
    getVersion().then(
      (v) => (version = v),
      () => {},
    );
  });

  /** What the manual check found, in words. */
  const updateStatus = $derived(updateStatusText());

  let crash = $state<CrashState | null>(null);
  onMount(() => {
    crashState().then(
      (s) => (crash = s),
      () => {},
    );
  });

  /** "12 of 13 sessions ended cleanly (92%)", or a note while there is nothing to count. */
  const crashFree = $derived.by(() => {
    if (!crash?.sessions) return "No sessions counted yet.";
    const clean = crash.sessions - crash.crashed;
    const pct = Math.floor((clean / crash.sessions) * 100);
    return `${clean} of ${crash.sessions} sessions ended cleanly (${pct}%).`;
  });

  const places = [
    ["home", "Home"],
    ["desktop", "Desktop"],
    ["documents", "Documents"],
    ["downloads", "Downloads"],
  ] as const;

  /** "Other folder…" was picked, before a path has been saved. */
  let pickingCustom = $state(false);
  const isCustom = $derived(!places.some(([value]) => value === settings.startLocation));
  const showCustom = $derived(isCustom || pickingCustom);
  // What is typed in the custom field; saved when it loses focus or on Enter.
  let custom = $state("");
  let customError = $state("");
  let customInput = $state<HTMLInputElement>();

  async function pickCustom() {
    pickingCustom = true;
    await tick();
    customInput?.focus();
  }

  /** Saves the typed folder if it can be opened; otherwise says so and keeps the old one. */
  async function commitCustom() {
    const path = custom.trim();
    if (!path) return;
    try {
      await listDir(path);
    } catch {
      customError = "This folder can't be opened.";
      return;
    }
    customError = "";
    updateSettings({ startLocation: path });
  }

  const label: Record<Theme, string> = { system: "System", light: "Light", dark: "Dark" };
</script>

<section bind:this={dialog} class="settings" aria-labelledby="settings-title" tabindex="-1">
  <div class="page">
    <header>
      <h2 id="settings-title">Settings</h2>
    </header>

    <section>
      <h3>General</h3>

      <div class="row">
        <label for="start">Start location</label>
        <div class="field">
          <select
            id="start"
            value={showCustom ? "custom" : settings.startLocation}
            onchange={(e) => {
              const value = e.currentTarget.value;
              if (value === "custom") pickCustom();
              else {
                pickingCustom = false;
                customError = "";
                updateSettings({ startLocation: value });
              }
            }}
          >
            {#each places as [value, name] (value)}
              <option {value}>{name}</option>
            {/each}
            <option value="custom">Other folder…</option>
          </select>
          {#if showCustom}
            <input
              bind:this={customInput}
              aria-label="Start folder path"
              aria-invalid={!!customError}
              placeholder="Path of the folder"
              spellcheck="false"
              bind:value={custom}
              onblur={commitCustom}
              onkeydown={(e) => e.key === "Enter" && commitCustom()}
            />
            {#if customError}<span class="error" role="alert">{customError}</span>{/if}
          {/if}
        </div>
      </div>

      <div class="row">
        <span id="hidden-label">Show hidden files</span>
        <input
          type="checkbox"
          class="switch"
          role="switch"
          aria-labelledby="hidden-label"
          checked={settings.showHidden}
          onchange={(e) => updateSettings({ showHidden: e.currentTarget.checked })}
        />
      </div>

      <div class="row">
        <span id="frame-label">Use the system window buttons</span>
        <input
          type="checkbox"
          class="switch"
          role="switch"
          aria-labelledby="frame-label"
          checked={settings.nativeFrame}
          onchange={(e) => updateSettings({ nativeFrame: e.currentTarget.checked })}
        />
      </div>

      <div class="row">
        <span id="tiles-label">Size of the tiles in the grid</span>
        <input
          type="range"
          class="size"
          min="0"
          max={SCALE_STOPS.length - 1}
          step="1"
          aria-labelledby="tiles-label"
          value={nearestStop(settings.gridScale)}
          oninput={(e) => updateSettings({ gridScale: SCALE_STOPS[Number(e.currentTarget.value)] })}
        />
      </div>

      <div class="row">
        <span id="view-label">Default view</span>
        <div class="segments" role="group" aria-labelledby="view-label">
          {#each ["grid", "list", "columns", "gallery"] as const as mode (mode)}
            <button
              class:active={settings.defaultView === mode}
              aria-pressed={settings.defaultView === mode}
              onclick={() => updateSettings({ defaultView: mode })}
            >
              {mode === "grid"
                ? "Grid"
                : mode === "list"
                  ? "List"
                  : mode === "columns"
                    ? "Columns"
                    : "Gallery"}
            </button>
          {/each}
        </div>
      </div>

      <div class="row">
        <span id="theme-label">Theme</span>
        <div class="segments" role="group" aria-labelledby="theme-label">
          {#each themes as t (t)}
            <button
              class:active={theme === t}
              aria-pressed={theme === t}
              onclick={() => ontheme(t)}
            >
              {label[t]}
            </button>
          {/each}
        </div>
      </div>

      <div class="row stack">
        <span id="palette-label">Color palette</span>
        <div class="palettes" role="group" aria-labelledby="palette-label">
          {#each PALETTES as p (p.id)}
            {@const preview = isDark ? p.swatches.dark : p.swatches.light}
            <button
              class="palette-card"
              class:active={palette === p.id}
              aria-pressed={palette === p.id}
              onclick={() => onpalette(p.id)}
            >
              <span class="swatch-pair" aria-hidden="true">
                <span class="swatch-win" style:background={preview[0]}>
                  <span class="swatch-side" style:background={preview[1]}></span>
                  <span class="swatch-accent" style:background={preview[2]}></span>
                </span>
              </span>
              <span class="palette-name">{p.name}</span>
            </button>
          {/each}
        </div>
      </div>

      <div class="row">
        <span id="accent-label">Accent color</span>
        <div class="accents" role="group" aria-labelledby="accent-label">
          {#each ACCENTS as a (a.id)}
            <button
              class="accent-dot"
              class:active={accent === a.id}
              class:auto={a.swatch === null}
              aria-pressed={accent === a.id}
              aria-label={a.name}
              title={a.name}
              onclick={() => onaccent(a.id)}
            >
              {#if a.swatch}
                <span class="dot-fill" style:background={a.swatch}></span>
              {:else}
                <span class="dot-auto">Auto</span>
              {/if}
            </button>
          {/each}
        </div>
      </div>

      <div class="row">
        <span>Navigation history</span>
        <div class="buttons">
          <button type="button" disabled={clearingHistory} onclick={clearNavHistory}>
            Clear navigation history
          </button>
        </div>
      </div>
      {#if historyNote}
        <p class="note" role="status">{historyNote}</p>
      {/if}
    </section>

    <section>
      <h3>Dragging</h3>

      <div class="row">
        <label for="spring">Open folders and tabs while dragging after</label>
        <select
          id="spring"
          value={settings.springDelayMs === null ? "off" : String(settings.springDelayMs)}
          onchange={(e) => {
            const v = e.currentTarget.value;
            updateSettings({ springDelayMs: v === "off" ? null : Number(v) });
          }}
        >
          <option value="off">Never</option>
          {#each SPRING_DELAYS_MS as ms (ms)}
            <option value={String(ms)}>{ms / 1000} s</option>
          {/each}
        </select>
      </div>

      <div class="row">
        <span id="return-label">Return to the start folder after dropping</span>
        <input
          type="checkbox"
          class="switch"
          role="switch"
          aria-labelledby="return-label"
          checked={settings.returnAfterDrop}
          onchange={(e) => updateSettings({ returnAfterDrop: e.currentTarget.checked })}
        />
      </div>
    </section>

    <section>
      <h3>Folders</h3>

      <div class="row">
        <span id="opens-folders-label">Open folders with Folio</span>
        <input
          type="checkbox"
          class="switch"
          role="switch"
          aria-labelledby="opens-folders-label"
          checked={opensFolders === true}
          disabled={opensFolders === null || changingOpens}
          onchange={(e) => setOpensFolders(e.currentTarget.checked)}
        />
      </div>
      <p class="note">
        {#if onWindows}
          A folder opened from another program, or typed in the Run box, opens in Folio. Explorer's
          own windows, Win+E and the taskbar still open Explorer.
        {:else if onMac}
          A folder another app asks to open goes to Folio. Finder keeps its own windows, and Show in
          Finder still opens Finder.
        {:else}
          Folio is chosen to open folders from other programs and from "Open with".
        {/if}
        It is off until you turn it on, only changes your own account, and turning it off puts back what
        was there.
      </p>
      {#if opensFoldersError}
        <p class="note" role="alert">{opensFoldersError}</p>
      {/if}

      <div class="row">
        <span id="git-status-label">Show Git status indicators</span>
        <input
          type="checkbox"
          class="switch"
          role="switch"
          aria-labelledby="git-status-label"
          checked={settings.showGitStatus}
          onchange={(e) => updateSettings({ showGitStatus: e.currentTarget.checked })}
        />
      </div>
      <p class="note">
        Shows the current branch in the status bar and subtle status indicators for modified,
        staged, untracked, and ignored items inside Git repositories.
      </p>
    </section>

    {#if onWindows}
      <section>
        <h3>Disk scans</h3>

        <div class="row">
          <span id="fast-label">Fast scan (administrator)</span>
          <input
            type="checkbox"
            class="switch"
            role="switch"
            aria-labelledby="fast-label"
            checked={settings.fastScan}
            onchange={(e) => updateSettings({ fastScan: e.currentTarget.checked })}
          />
        </div>
        <p class="note">
          Reads an NTFS drive's file table, so a whole drive is scanned in seconds. Windows asks for
          administrator permission each time a scan starts, and only the scan runs with it: Folio
          itself does not. If you say no, or the drive is not NTFS, the folders are walked as usual.
        </p>
      </section>
    {/if}

    <section>
      <h3>Plugins</h3>
      <div class="row">
        <div>
          <span>Plugins</span>
          <p class="note">
            {enabledPlugins
              ? `${enabledPlugins} on. Turn plugins on or off, and read what each can do.`
              : "Add actions and previews. Turn them on or off, and read what each can do."}
          </p>
        </div>
        <div class="buttons">
          <button onclick={onplugins}>Manage plugins</button>
        </div>
      </div>
    </section>

    <section>
      <h3>Keyboard</h3>

      <div class="row">
        <span id="vim-nav-label">Vim navigation preset</span>
        <input
          type="checkbox"
          class="switch"
          role="switch"
          aria-labelledby="vim-nav-label"
          checked={settings.vimNavigation}
          onchange={(e) => updateSettings({ vimNavigation: e.currentTarget.checked })}
        />
      </div>
      <p class="note">
        Enables <code>j</code>/<code>k</code> (down/up), <code>h</code>/<code>l</code>
        (collapse/parent or expand/open), <code>gg</code>/<code>G</code> (top/bottom), and
        <code>/</code> (search) in the file list without affecting text inputs or inline rename.
      </p>
    </section>

    <section>
      <h3>Motion</h3>

      <div class="row">
        <label for="motion">Animations</label>
        <select
          id="motion"
          value={settings.motion}
          onchange={(e) => updateSettings({ motion: e.currentTarget.value as Motion })}
        >
          <option value="system">Follow the system</option>
          <option value="full">Always on</option>
          <option value="reduced">Off</option>
        </select>
      </div>
      <p class="note">
        Menus, dialogs and tabs ease in. Off shows every change at once; the ring that counts down
        before a dragged-over folder opens still runs.
      </p>
    </section>

    <section>
      <h3>Hints</h3>

      <div class="row">
        <span id="hints-label">Show hints in empty areas</span>
        <input
          type="checkbox"
          class="switch"
          role="switch"
          aria-labelledby="hints-label"
          checked={settings.showHints}
          onchange={(e) => updateSettings({ showHints: e.currentTarget.checked })}
        />
      </div>
      <p class="note">
        An empty folder, tag list or clipboard shelf says what to do there. Turn this off once you
        know. Messages about a search, the Recycle Bin or a cleanup that found nothing always show.
      </p>
    </section>

    <section>
      <h3>Updates</h3>

      <div class="row">
        <span id="update-label">Check for updates automatically</span>
        <input
          type="checkbox"
          class="switch"
          role="switch"
          aria-labelledby="update-label"
          checked={settings.updateCheck}
          onchange={(e) => updateSettings({ updateCheck: e.currentTarget.checked })}
        />
      </div>
      <p class="note">
        Once a day Folio asks its release page whether a new version exists. Nothing else is sent.
        An update is only installed when you say so, and never while files are being copied or
        moved.
      </p>

      <div class="row">
        <span>Folio {version}{updateStatus ? ` · ${updateStatus}` : ""}</span>
        <button
          onclick={() => checkForUpdate(true)}
          disabled={updates.phase === "checking" || updates.phase === "downloading"}
        >
          Check now
        </button>
      </div>
    </section>

    <section>
      <h3>Tags</h3>

      <div class="row">
        <span>Back up tags, or take them to another computer</span>
        <button disabled={exporting} onclick={exportTags}>Export</button>
      </div>
      <p class="note" role="status">{tagsNote}</p>
    </section>

    <section>
      <h3>Help</h3>

      <div class="row">
        <span>Help</span>
        <button onclick={onhelp}>Open</button>
      </div>

      <div class="row">
        <span>Keyboard shortcuts</span>
        <button onclick={onshortcuts}>View</button>
      </div>

      <div class="row">
        <span>Welcome tour</span>
        <button onclick={() => updateSettings({ onboarded: false })}> Show again </button>
      </div>

      <div class="row">
        <span>Version, license and links</span>
        <button onclick={onabout}>About Folio</button>
      </div>
    </section>

    <section>
      <h3>Privacy</h3>

      <div class="row">
        <span id="crash-label">Keep crash reports on this computer</span>
        <input
          type="checkbox"
          class="switch"
          role="switch"
          aria-labelledby="crash-label"
          checked={crash?.consent === true}
          onchange={async (e) => {
            const box = e.currentTarget;
            try {
              crash = await crashSet(box.checked);
            } catch {
              box.checked = crash?.consent === true;
            }
          }}
        />
      </div>
      <p class="note">Nothing is sent anywhere. Reports stay in a folder you can open.</p>

      {#if crash?.consent}
        <div class="row">
          <span>{crashFree}</span>
          <span class="buttons">
            <button onclick={() => crash && openPath(crash.dir)} disabled={!crash?.reports}>
              Show {crash?.reports ?? 0}
              {crash?.reports === 1 ? "report" : "reports"}
            </button>
            <button
              onclick={async () => (crash = await crashClear().catch(() => crash))}
              disabled={!crash?.reports && !crash?.crashed}
            >
              Delete
            </button>
          </span>
        </div>
      {/if}
    </section>
  </div>
</section>

<style>
  .settings {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    background: var(--bg-window);
    outline: none;
  }

  .page {
    width: min(560px, 100%);
    margin: 0 auto;
    padding: var(--space-xl) var(--space-lg) var(--space-3xl);
    box-sizing: border-box;
  }

  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }

  h2 {
    margin: 0;
    font-size: var(--font-size-title);
    font-weight: var(--font-weight-semibold);
  }

  h3 {
    margin: var(--space-lg) 0 var(--space-xs);
    color: var(--text-tertiary);
    font-size: var(--font-size-caption);
    font-weight: var(--font-weight-semibold);
    letter-spacing: 0.4px;
    text-transform: uppercase;
  }

  .row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-lg);
    padding: var(--space-sm) 0;
    border-bottom: 1px solid var(--border-default);
  }

  .error {
    color: var(--status-danger);
    font-size: var(--font-size-caption);
  }

  .field {
    display: grid;
    gap: var(--space-xs);
    justify-items: end;
  }

  select,
  input:not(.switch) {
    padding: var(--space-xs) var(--space-sm);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-md);
    background: var(--bg-control);
    color: var(--text-primary);
    font: inherit;
  }

  input:not(.switch) {
    width: 260px;
  }

  .size {
    width: 160px;
    accent-color: var(--accent-default);
  }

  .segments {
    display: flex;
    gap: var(--space-2xs);
    padding: var(--space-2xs);
    border-radius: var(--radius-md);
    background: var(--bg-control);
  }

  .segments button {
    padding: var(--space-2xs) var(--space-md);
    border-radius: var(--radius-sm);
    color: var(--text-secondary);
  }

  .segments button.active {
    background: var(--bg-window);
    color: var(--text-primary);
    box-shadow: var(--shadow-raised);
  }

  .row.stack {
    flex-direction: column;
    align-items: stretch;
    gap: var(--space-sm);
  }

  .palettes {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(112px, 1fr));
    gap: var(--space-sm);
  }

  .palette-card {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: var(--space-xs);
    padding: var(--space-xs);
    border: 1px solid var(--border-default);
    border-radius: var(--radius-md);
    background: var(--bg-subtle);
    text-align: left;
  }

  .palette-card.active {
    border-color: var(--accent-default);
    background: var(--accent-subtle);
  }

  .swatch-pair {
    display: block;
    width: 100%;
    height: 36px;
    border: 1px solid var(--border-default);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }

  .swatch-win {
    position: relative;
    display: flex;
    width: 100%;
    height: 100%;
  }

  .swatch-side {
    width: 32%;
    height: 100%;
    border-right: 1px solid var(--border-default);
  }

  .swatch-accent {
    position: absolute;
    right: 6px;
    bottom: 6px;
    width: 14px;
    height: 14px;
    border-radius: var(--radius-full);
  }

  .palette-name {
    font-size: var(--font-size-caption);
    font-weight: var(--font-weight-medium);
    color: var(--text-primary);
    padding: 0 var(--space-2xs);
  }

  .accents {
    display: flex;
    align-items: center;
    gap: var(--space-xs);
  }

  .accent-dot {
    display: grid;
    place-items: center;
    min-width: 24px;
    height: 24px;
    padding: 0;
    border-radius: var(--radius-full);
  }

  .accent-dot.auto {
    padding: 0 var(--space-sm);
    border: 1px solid var(--border-default);
    background: var(--bg-control);
    font-size: var(--font-size-caption);
    color: var(--text-secondary);
  }

  .accent-dot.auto.active {
    border-color: var(--accent-default);
    background: var(--accent-subtle);
    color: var(--text-primary);
  }

  .dot-fill {
    width: 16px;
    height: 16px;
    border-radius: var(--radius-full);
  }

  .accent-dot:not(.auto).active .dot-fill {
    outline: 2px solid var(--bg-window);
    box-shadow: 0 0 0 4px var(--accent-default);
  }

  .note {
    margin: var(--space-xs) 0 0;
    color: var(--text-tertiary);
    font-size: var(--font-size-caption);
  }

  .buttons {
    display: flex;
    gap: var(--space-xs);
  }

  .buttons button {
    padding: var(--space-2xs) var(--space-sm);
    border-radius: var(--radius-sm);
    background: var(--bg-control);
  }

  .buttons button:disabled {
    color: var(--text-tertiary);
  }

  .switch {
    appearance: none;
    position: relative;
    width: 36px;
    height: 20px;
    margin: 0;
    border-radius: 10px;
    background: var(--border-strong);
    transition: background var(--duration-fast) var(--ease-standard);
  }

  .switch::after {
    content: "";
    position: absolute;
    top: 2px;
    left: 2px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--bg-window);
    transition: translate var(--duration-fast) var(--ease-standard);
  }

  .switch:checked {
    background: var(--accent-default);
  }

  .switch:checked::after {
    translate: 16px 0;
  }
</style>
