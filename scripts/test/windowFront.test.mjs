import assert from "node:assert/strict";
import { test } from "node:test";
import { watchWindowFront } from "../../src/lib/windowFront.ts";

function fakeTarget(extra = {}) {
  const listeners = new Map();
  return {
    ...extra,
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(fn);
    },
    removeEventListener(type, fn) {
      listeners.get(type)?.delete(fn);
    },
    emit(type) {
      for (const fn of listeners.get(type) ?? []) fn();
    },
    count(type) {
      return listeners.get(type)?.size ?? 0;
    },
  };
}

test("fires on native focus true, visibility visible, and window focus", async () => {
  const win = fakeTarget();
  const doc = fakeTarget({ visibilityState: "hidden" });
  let nativeHandler = null;
  let nativeRemoved = 0;
  let clock = 1000;
  let calls = 0;

  const stop = watchWindowFront(() => calls++, {
    win,
    doc,
    now: () => clock,
    onNativeFocus: async (handler) => {
      nativeHandler = handler;
      return () => {
        nativeRemoved++;
        nativeHandler = null;
      };
    },
  });
  await Promise.resolve();

  // Losing focus or becoming hidden must not trigger a refresh.
  nativeHandler(false);
  doc.emit("visibilitychange");
  assert.equal(calls, 0);

  // Native focus true fires.
  nativeHandler(true);
  assert.equal(calls, 1);

  // Visibility becoming visible after the coalesce window fires.
  clock += 200;
  doc.visibilityState = "visible";
  doc.emit("visibilitychange");
  assert.equal(calls, 2);

  // DOM window focus after the coalesce window fires.
  clock += 200;
  win.emit("focus");
  assert.equal(calls, 3);

  stop();
  assert.equal(win.count("focus"), 0);
  assert.equal(doc.count("visibilitychange"), 0);
  assert.equal(nativeRemoved, 1);
});

test("coalesces simultaneous restore events into a single callback", async () => {
  const win = fakeTarget();
  const doc = fakeTarget({ visibilityState: "visible" });
  let nativeHandler = null;
  let clock = 500;
  let calls = 0;

  const stop = watchWindowFront(() => calls++, {
    win,
    doc,
    coalesceMs: 150,
    now: () => clock,
    onNativeFocus: async (handler) => {
      nativeHandler = handler;
      return () => {};
    },
  });
  await Promise.resolve();

  nativeHandler(true);
  clock += 10;
  doc.emit("visibilitychange");
  clock += 10;
  win.emit("focus");
  assert.equal(calls, 1);

  clock += 150;
  nativeHandler(true);
  assert.equal(calls, 2);

  stop();
});

test("cleans up native listener even when stopped before subscription resolves", async () => {
  const win = fakeTarget();
  const doc = fakeTarget({ visibilityState: "visible" });
  let resolveNative;
  let nativeRemoved = 0;
  let calls = 0;

  const stop = watchWindowFront(() => calls++, {
    win,
    doc,
    now: () => 1000,
    onNativeFocus: () =>
      new Promise((resolve) => {
        resolveNative = resolve;
      }),
  });

  // Unmount before Tauri's onFocusChanged promise settles.
  stop();
  resolveNative(() => {
    nativeRemoved++;
  });
  await Promise.resolve();

  assert.equal(nativeRemoved, 1);
  assert.equal(calls, 0);
});
