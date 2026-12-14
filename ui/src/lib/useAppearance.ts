import { useEffect } from "react";
import { useSettings } from "@/lib/settings";
import { AUTO_ACCENT, applyAccent, applyDensity, applyMotion } from "@/lib/appearance";

/**
 * Keeps the document's accent, density and motion in step with the settings.
 * `coverColor` is the playing cover's colour, used when the accent follows the
 * cover; until one is known the accent stays where it was.
 */
export const useAppearance = (coverColor: string | null) => {
  const { accent, compactLists, reduceMotion } = useSettings();

  useEffect(() => {
    if (accent !== AUTO_ACCENT) applyAccent(accent);
    else if (coverColor) applyAccent(coverColor);
  }, [accent, coverColor]);

  useEffect(() => applyDensity(compactLists), [compactLists]);

  useEffect(() => {
    const query = window.matchMedia("(prefers-reduced-motion: reduce)");
    const apply = () => applyMotion(reduceMotion || query.matches);
    apply();
    query.addEventListener("change", apply);
    return () => query.removeEventListener("change", apply);
  }, [reduceMotion]);
};
