import { useEffect, useState } from "react";
import { PyBridge } from "@/lib/api";

/**
 * Whether a transition lines the next song's beat up with this one's, kept in
 * the Rust side's preferences.json. Same shape as the crossfade length beside it: a
 * module-cache singleton, because Settings is the only writer and the player
 * the only reader that has to react while the window is open.
 */
const listeners = new Set<(enabled: boolean) => void>();
let cached: boolean | null = null;

const publish = (enabled: boolean) => {
  cached = enabled;
  for (const listener of listeners) listener(enabled);
};

/** Saves the choice through Rust and notifies every reader on success. */
export const saveAutomix = async (enabled: boolean) => {
  const result = await PyBridge.setAutomix(enabled);
  if (result.success) publish(result.data);
  return result;
};

/** False while the stored value is still being read, so nothing is measured before the answer is in. */
export const useAutomix = () => {
  const [enabled, setEnabled] = useState(cached);
  useEffect(() => {
    listeners.add(setEnabled);
    if (cached == null) {
      void PyBridge.getAutomix().then((result) => {
        if (result.success) publish(result.data);
      });
    }
    return () => {
      listeners.delete(setEnabled);
    };
  }, []);
  return enabled ?? false;
};
