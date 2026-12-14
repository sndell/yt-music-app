import { useSyncExternalStore } from "react";

/**
 * The sleep timer. The menu sets it, the player bar shows what is left, and
 * Player does the stopping, because the fade has to run through the same
 * volume path as the crossfade and the normalizer.
 *
 * A module store like `playhead`: one writer (the menu), one actor (Player).
 */

export type SleepTimer =
  | { mode: "off" }
  | { mode: "time"; endsAt: number; minutes: number }
  /** Stop when the song playing now ends, rather than starting the next. */
  | { mode: "song" };

/** How long the volume takes to fall to silence before playback pauses. */
export const SLEEP_FADE_SECONDS = 8;

let state: SleepTimer = { mode: "off" };
let expiry = 0;
let onExpire: (() => void) | null = null;
const listeners = new Set<() => void>();

const publish = (next: SleepTimer) => {
  state = next;
  for (const listener of listeners) listener();
};

export const sleepTimer = {
  get: () => state,
  /** Minutes from now, or "song" for the end of the current song. */
  set(choice: number | "song") {
    window.clearTimeout(expiry);
    if (choice === "song") {
      publish({ mode: "song" });
      return;
    }
    const endsAt = Date.now() + choice * 60_000;
    // The fade belongs to the timer's last seconds, so playback is silent and
    // paused at the time the menu promised, not eight seconds after it.
    expiry = window.setTimeout(() => onExpire?.(), Math.max(0, choice * 60_000 - SLEEP_FADE_SECONDS * 1000));
    publish({ mode: "time", endsAt, minutes: choice });
  },
  clear() {
    window.clearTimeout(expiry);
    if (state.mode !== "off") publish({ mode: "off" });
  },
  /** Player registers what to do when a timed timer runs out. */
  setExpireHandler(handler: (() => void) | null) {
    onExpire = handler;
  },
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  },
};

export const useSleepTimer = () => useSyncExternalStore(sleepTimer.subscribe, sleepTimer.get, sleepTimer.get);
