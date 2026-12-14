import { PyBridge } from "@/lib/api";
import type { SavedSession } from "@/lib/api/types";
import { getSettings } from "@/lib/settings";

/**
 * Resume where the last session left off.
 *
 * Restoring is split in two: PlayerContext puts the queue and the song back,
 * and Player loads that song paused at its position instead of starting it.
 * The hand-off between them is this one pending entry, taken once.
 */

let pending: { videoId: string; position: number } | null = null;

export const setPendingResume = (videoId: string, position: number) => {
  pending = { videoId, position };
};

/** The saved position for this song, once; any other song clears it. */
export const takePendingResume = (videoId: string) => {
  const entry = pending;
  pending = null;
  return entry?.videoId === videoId ? entry : null;
};

/** Saves are coalesced: a burst of queue edits or seeks writes once. */
const SAVE_DELAY_MS = 3000;

let snapshot: (() => SavedSession | null) | null = null;
let timer = 0;
let lastSaved = "";

export const setSessionSnapshot = (read: (() => SavedSession | null) | null) => {
  snapshot = read;
};

export const saveSessionNow = () => {
  window.clearTimeout(timer);
  if (!getSettings().resumeSession) return;
  const session = snapshot?.();
  if (!session) return;
  // savedAt changes every call; compare the rest so an idle window does not write.
  const key = JSON.stringify({ ...session, savedAt: 0 });
  if (key === lastSaved) return;
  lastSaved = key;
  void PyBridge.saveSession(session);
};

export const scheduleSessionSave = () => {
  window.clearTimeout(timer);
  timer = window.setTimeout(saveSessionNow, SAVE_DELAY_MS);
};
