export type Unlisten = () => void;

export interface WindowFrontSources {
  /** Subscribes to native window focus changes (e.g. Tauri's `getCurrentWindow().onFocusChanged`). */
  onNativeFocus?: (handler: (focused: boolean) => void) => Promise<Unlisten>;
  /** DOM window target for `"focus"` events. */
  win?: Pick<Window, "addEventListener" | "removeEventListener">;
  /** DOM document target for `"visibilitychange"` events. */
  doc?: Pick<Document, "visibilityState" | "addEventListener" | "removeEventListener">;
  /** Minimum interval between consecutive notifications, in ms. */
  coalesceMs?: number;
  /** Monotonic clock in ms (defaults to `performance.now`). */
  now?: () => number;
}

const DEFAULT_COALESCE_MS = 150;

/**
 * Calls `onFront` whenever the app window returns to the front — combining native Tauri window
 * focus, DOM `visibilitychange`, and DOM `window` focus, coalesced so one restore fires once.
 * Returns a cleanup function that removes all listeners, including an in-flight native listener.
 */
export function watchWindowFront(onFront: () => void, sources: WindowFrontSources = {}): Unlisten {
  const win = sources.win ?? (typeof window !== "undefined" ? window : undefined);
  const doc = sources.doc ?? (typeof document !== "undefined" ? document : undefined);
  const coalesceMs = sources.coalesceMs ?? DEFAULT_COALESCE_MS;
  const now = sources.now ?? (() => performance.now());

  let alive = true;
  let lastFired = -Infinity;

  const trigger = () => {
    if (!alive) return;
    const t = now();
    if (t - lastFired < coalesceMs) return;
    lastFired = t;
    onFront();
  };

  const onWindowFocus = () => trigger();
  const onVisibility = () => {
    if (doc?.visibilityState === "visible") trigger();
  };

  win?.addEventListener("focus", onWindowFocus);
  doc?.addEventListener("visibilitychange", onVisibility);

  let unlistenNative: Unlisten | null = null;
  if (sources.onNativeFocus) {
    sources
      .onNativeFocus((focused) => {
        if (focused) trigger();
      })
      .then((fn) => {
        if (!alive) fn();
        else unlistenNative = fn;
      })
      .catch(() => {});
  }

  return () => {
    alive = false;
    win?.removeEventListener("focus", onWindowFocus);
    doc?.removeEventListener("visibilitychange", onVisibility);
    if (unlistenNative) {
      unlistenNative();
      unlistenNative = null;
    }
  };
}
