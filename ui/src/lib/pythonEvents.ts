import { listen } from "@tauri-apps/api/event";
import type { AppEvent } from "@/features/player/lib/appEvents";
import { inTauri } from "@/lib/api/transport";

/**
 * The one owner of `window.pythonEvent`. The backend pushes media keys (the
 * player) and session facts (Settings, the sidebar) through the same hook, so
 * each reader subscribes here instead of overwriting the others.
 *
 * The hook keeps its name from the Python build. The Tauri shell emits an
 * `app-event` to the main window, which is fed into the same hook.
 */
type Handler = (payload?: unknown) => void;

const handlers = new Map<AppEvent, Set<Handler>>();

window.pythonEvent = (action: string, payload?: unknown) => {
  const set = handlers.get(action as AppEvent);
  if (!set) return;
  for (const handler of [...set]) handler(payload);
};

if (inTauri) {
  // JSON carries a missing payload as null; the handlers expect `undefined`.
  void listen<{ action: string; payload?: unknown }>("app-event", ({ payload }) => {
    window.pythonEvent?.(payload.action, payload.payload ?? undefined);
  });
}

export const onPythonEvent = (action: AppEvent, handler: Handler) => {
  let set = handlers.get(action);
  if (!set) {
    set = new Set();
    handlers.set(action, set);
  }
  set.add(handler);
  return () => {
    set.delete(handler);
  };
};
