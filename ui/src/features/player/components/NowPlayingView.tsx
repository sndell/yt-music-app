import { useEffect } from "react";
import { usePlayer } from "../context/PlayerContext";
import { nowPlaying, useNowPlayingOpen } from "../lib/nowPlaying";
import { largeCover } from "../lib/cover";
import { LyricsPanel } from "./LyricsPanel";
import { SongCredits } from "./PlayerControls";

/** How many upcoming songs the view lists when the song has no lyrics. */
const UP_NEXT = 6;

/**
 * The full-window Now Playing view, over the sidebar and the routed content
 * the way the video overlay is. It is the one place the cover is drawn blurred
 * behind the page: a single large layer, never per row.
 */
export const NowPlayingView = () => {
  const open = useNowPlayingOpen();
  const { currentSong, lyrics, queue, currentQueueIndex, playFromQueue } = usePlayer();

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      nowPlaying.close();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open]);

  // Nothing to show once the queue is gone, and the next song should not
  // reopen a view the user never asked for this time.
  useEffect(() => {
    if (!currentSong) nowPlaying.close();
  }, [currentSong]);

  if (!open || !currentSong) return null;

  const cover = largeCover(currentSong.thumbnails);
  const upNext = currentQueueIndex >= 0 ? queue.slice(currentQueueIndex + 1, currentQueueIndex + 1 + UP_NEXT) : [];

  return (
    <section
      aria-label="Now playing"
      className="absolute inset-1.5 z-40 overflow-hidden rounded-xl bg-primary transition-[opacity,scale] duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] starting:scale-[0.985] starting:opacity-0"
    >
      {cover && (
        <img
          src={cover}
          alt=""
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 size-full scale-125 object-cover opacity-55 blur-[90px] saturate-150"
        />
      )}
      <div className="pointer-events-none absolute inset-0 bg-[linear-gradient(180deg,rgb(0_0_0/0.25),rgb(0_0_0/0.62))]" />

      <button
        type="button"
        onClick={nowPlaying.close}
        aria-label="Close Now Playing"
        className="absolute top-4 right-4 z-10 grid size-10 cursor-pointer place-items-center rounded-full bg-black/25 text-xl text-white/85 backdrop-blur-sm hover:bg-black/40 hover:text-white"
      >
        <span className="icon-[solar--alt-arrow-down-linear]" />
      </button>

      <div className="relative grid h-full min-h-0 grid-cols-1 items-center gap-10 p-8 lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)] lg:p-14">
        <div className="flex min-h-0 flex-col items-center justify-center gap-6 lg:items-start">
          <button
            type="button"
            onClick={nowPlaying.close}
            aria-label="Close Now Playing"
            className="aspect-square w-full max-w-[min(52vh,30rem)] cursor-pointer overflow-hidden rounded-2xl bg-white/5 shadow-[0_30px_80px_rgb(0_0_0/0.55)]"
          >
            {cover && <img src={cover} alt="" className="size-full object-cover" />}
          </button>
          <div className="w-full max-w-[min(52vh,30rem)] min-w-0 text-center lg:text-left">
            <h2 className="truncate text-3xl font-bold tracking-tight text-white">{currentSong.title}</h2>
            <p className="mt-1.5 truncate text-base text-white/70">
              <SongCredits song={currentSong} onNavigate={nowPlaying.close} />
            </p>
          </div>
        </div>

        <div className="flex h-full max-h-[70vh] min-h-0 flex-col max-lg:hidden">
          {lyrics ? (
            <LyricsPanel lyrics={lyrics} variant="stage" />
          ) : upNext.length > 0 ? (
            <div className="my-auto">
              <h3 className="mb-3 text-xs font-semibold tracking-wider text-white/60 uppercase">Up next</h3>
              <ul className="space-y-1">
                {upNext.map((track, offset) => (
                  <li key={`${track.videoId}-${offset}`}>
                    <button
                      type="button"
                      onClick={() => playFromQueue(track, currentQueueIndex + 1 + offset)}
                      className="flex w-full cursor-pointer items-center gap-3 rounded-lg p-2 text-left hover:bg-white/[0.07]"
                    >
                      {track.thumbnail?.[0]?.url && (
                        <img src={track.thumbnail[0].url} alt="" className="size-11 shrink-0 rounded-md object-cover" />
                      )}
                      <span className="min-w-0 flex-1">
                        <span className="block truncate text-sm font-medium text-white">{track.title}</span>
                        <span className="block truncate text-[13px] text-white/60">
                          {(track.artists ?? []).map((artist) => artist.name).join(", ")}
                        </span>
                      </span>
                      {track.length && <span className="text-xs tabular-nums text-white/50">{track.length}</span>}
                    </button>
                  </li>
                ))}
              </ul>
            </div>
          ) : (
            <p className="my-auto text-sm text-white/60">No lyrics for this song, and nothing queued after it.</p>
          )}
        </div>
      </div>
    </section>
  );
};
