import { useSyncExternalStore } from "react";

/** Whether the full-window Now Playing view is up. Opened from the player bar's cover. */
let open = false;
const listeners = new Set<() => void>();

const publish = (next: boolean) => {
  if (open === next) return;
  open = next;
  for (const listener of listeners) listener();
};

export const nowPlaying = {
  get: () => open,
  open: () => publish(true),
  close: () => publish(false),
  toggle: () => publish(!open),
  subscribe(listener: () => void) {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  },
};

export const useNowPlayingOpen = () => useSyncExternalStore(nowPlaying.subscribe, nowPlaying.get, nowPlaying.get);
