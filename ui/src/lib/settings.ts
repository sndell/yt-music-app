import { useSyncExternalStore } from "react";
import { PyBridge } from "@/lib/api";
import type { AppSettings } from "@/lib/api/types";

/**
 * App preferences, read once and shared. The backend owns the file; this module
 * keeps the last answer so every reader paints the same value, and a change
 * shows at once and is rolled back only if the write fails.
 */

export const DEFAULT_SETTINGS: AppSettings = {
  accent: "#e5484d",
  closeToTray: false,
  songNotifications: false,
  resumeSession: true,
  audioQuality: "high",
  normalizeVolume: false,
  compactLists: false,
  reduceMotion: false,
};

const listeners = new Set<() => void>();
let current: AppSettings = DEFAULT_SETTINGS;
let loaded = false;
let loadPromise: Promise<AppSettings> | null = null;

const publish = (next: AppSettings) => {
  current = next;
  for (const listener of listeners) listener();
};

/** Read the stored settings once; later calls share the first answer. */
export const loadSettings = (): Promise<AppSettings> => {
  if (loadPromise) return loadPromise;
  loadPromise = PyBridge.getSettings().then((result) => {
    loaded = true;
    if (result.success && result.data) publish({ ...DEFAULT_SETTINGS, ...result.data });
    return current;
  });
  return loadPromise;
};

export const settingsLoaded = () => loaded;
export const getSettings = () => current;

export const setSetting = async <K extends keyof AppSettings>(key: K, value: AppSettings[K]) => {
  const previous = current;
  publish({ ...current, [key]: value });
  const result = await PyBridge.setSetting(key, value);
  if (result.success && result.data) publish({ ...DEFAULT_SETTINGS, ...result.data });
  else if (current[key] === value) publish({ ...current, [key]: previous[key] });
  return result;
};

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  void loadSettings();
  return () => {
    listeners.delete(listener);
  };
};

export const useSettings = () => useSyncExternalStore(subscribe, getSettings, getSettings);

/** One setting, for components that only care about one. */
export const useSetting = <K extends keyof AppSettings>(key: K): AppSettings[K] => {
  const read = () => current[key];
  return useSyncExternalStore(subscribe, read, read);
};
