/** Motion started from script, for what a stylesheet cannot trigger. Timings come from the tokens. */

import { reducedMotion } from "$lib/settings.svelte";

const token = (name: string) =>
  getComputedStyle(document.documentElement).getPropertyValue(name).trim();

/** A duration token in ms, or 0 while motion is off. */
export function motionMs(
  name: "--duration-fast" | "--duration-base" | "--duration-slow" | "--duration-flash",
): number {
  return reducedMotion() ? 0 : parseFloat(token(name)) || 0;
}

/** Cancels any running Web Animations on `el` so rapid actions never stack or stall. */
function cancelRunning(el: HTMLElement) {
  if (typeof el.getAnimations !== "function") return;
  for (const anim of el.getAnimations()) anim.cancel();
}

/** Fades `el` in. Cancels itself when something else starts, so it never holds anything up. */
export function fadeIn(el: HTMLElement) {
  const duration = motionMs("--duration-base");
  if (!duration) return;
  cancelRunning(el);
  el.animate([{ opacity: 0 }, { opacity: 1 }], {
    duration,
    easing: token("--ease-standard") || "ease",
  });
}

export type NavDirection = "forward" | "back" | "none";

/** Kind of transient visual confirmation shown on a file tile or row after an action. */
export type FlashKind = "accent" | "copy" | "tag";

/**
 * Directional micro-slide + fade for folder navigation. Keeps travel tiny (`--motion-slide`)
 * so rapid folder browsing feels snappy without ever delaying interaction.
 */
export function slideFade(el: HTMLElement, direction: NavDirection = "none") {
  const duration = motionMs("--duration-fast");
  if (!duration) return;
  cancelRunning(el);
  if (direction === "none") {
    el.animate([{ opacity: 0 }, { opacity: 1 }], {
      duration,
      easing: token("--ease-standard") || "ease",
    });
    return;
  }
  const shift = parseFloat(token("--motion-slide")) || 12;
  const fromX = direction === "forward" ? shift : -shift;
  el.animate(
    [
      { opacity: 0, translate: `${fromX}px 0` },
      { opacity: 1, translate: "0 0" },
    ],
    {
      duration,
      easing: token("--ease-emphasized") || "ease-out",
    },
  );
}

/** Snappy spring pop for badges, pills, or counters when a user action adds to them. */
export function bump(el: HTMLElement) {
  const duration = motionMs("--duration-base");
  if (!duration) return;
  cancelRunning(el);
  el.animate([{ scale: "1" }, { scale: "1.16", offset: 0.45 }, { scale: "1" }], {
    duration,
    easing: token("--ease-spring") || "ease-out",
  });
}
