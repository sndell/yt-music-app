import { useAppearance } from "@/lib/useAppearance";
import { useSetting } from "@/lib/settings";
import { AUTO_ACCENT } from "@/lib/appearance";
import { usePlayer } from "../context/PlayerContext";
import { useVibrantCover } from "../lib/coverAccent";
import { largeCover } from "../lib/cover";

/** Applies the appearance settings in the main window, where the playing cover is known. */
export const AppearanceSync = () => {
  const { currentSong } = usePlayer();
  const followCover = useSetting("accent") === AUTO_ACCENT;
  // Only sample the cover when the accent follows it; otherwise nothing reads it.
  const color = useVibrantCover(
    followCover ? largeCover(currentSong?.thumbnails, 226) : undefined,
    followCover ? currentSong?.videoId : undefined,
  );
  useAppearance(color);
  return null;
};
