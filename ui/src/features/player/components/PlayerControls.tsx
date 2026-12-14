import type { MouseEvent } from "react";
import { Link, useLocation } from "wouter";
import { IconButton, type IconButtonSize } from "@/components/ui/IconButton";
import { ScrollingText } from "@/components/ui/ScrollingText";
import { cn } from "@/util/cn";
import type { LikeStatus, Track } from "@/lib/api/types";
import { nowPlaying, useNowPlayingOpen } from "../lib/nowPlaying";
import { formatTime } from "../lib/time";
import { SleepTimerMenu } from "./SleepTimerMenu";
import { VolumeControl } from "./VolumeControl";

const followLink = (event: MouseEvent<HTMLAnchorElement>, href: string, navigate: (to: string) => void) => {
  event.preventDefault();
  event.stopPropagation();
  nowPlaying.close();
  navigate(href);
};

/** Playbar cap for the track title, in characters. Keeps the like buttons clear of the transport controls. */
const PLAYBAR_TITLE_CHARS = 30;

export const RatingButtons = ({
  likeStatus,
  pending,
  onRate,
  size = "md",
}: {
  likeStatus: LikeStatus;
  pending: boolean;
  onRate: (rating: LikeStatus) => void;
  size?: IconButtonSize;
}) => (
  <>
    <IconButton
      iconClass={likeStatus === "LIKE" ? "icon-[solar--like-bold] text-primary" : "icon-[solar--like-linear]"}
      label={likeStatus === "LIKE" ? "Remove like" : "Like"}
      size={size}
      tone="ghost"
      iconScale="secondary"
      disabled={pending}
      onClick={() => onRate("LIKE")}
    />
    <IconButton
      iconClass={likeStatus === "DISLIKE" ? "icon-[solar--dislike-bold]" : "icon-[solar--dislike-linear]"}
      label={likeStatus === "DISLIKE" ? "Remove dislike" : "Dislike"}
      size={size}
      tone={likeStatus === "DISLIKE" ? "active" : "ghost"}
      iconScale="secondary"
      disabled={pending}
      onClick={() => onRate("DISLIKE")}
    />
  </>
);

/** The song's artists, album and year, each linked to its page. */
export const SongCredits = ({ song, onNavigate }: { song: Track; onNavigate?: () => void }) => {
  const [, navigate] = useLocation();
  const go = (event: MouseEvent<HTMLAnchorElement>, href: string) => {
    followLink(event, href, navigate);
    onNavigate?.();
  };
  const albumName = song.album?.name;
  const albumId = song.album?.id;
  return (
    <>
      {song.artists.map((artist, index) => (
        <span key={`${artist.id}-${artist.name}-${index}`}>
          {index > 0 && ", "}
          {artist.id ? (
            <Link
              href={`/artist/${artist.id}`}
              onClick={(event) => go(event, `/artist/${artist.id}`)}
              className="hover:text-primary hover:underline"
            >
              {artist.name}
            </Link>
          ) : (
            artist.name
          )}
        </span>
      ))}
      {albumName && (
        <>
          {song.artists.length > 0 && <span aria-hidden="true"> • </span>}
          {albumId ? (
            <Link
              href={`/album/${albumId}`}
              onClick={(event) => go(event, `/album/${albumId}`)}
              className="hover:text-primary hover:underline"
            >
              {albumName}
            </Link>
          ) : (
            albumName
          )}
        </>
      )}
      {song.year && (
        <>
          {(song.artists.length > 0 || albumName) && <span aria-hidden="true"> • </span>}
          <span>{song.year}</span>
        </>
      )}
    </>
  );
};

export const PlayerControls = ({
  currentSong,
  volume,
  setVolume,
  onPlay,
  onPause,
  onNext,
  onPrevious,
  isPlaying,
  elapsed,
  duration,
  canNext,
  canPrevious,
  queueOpen,
  onToggleQueue,
  hasVideo,
  videoOpen,
  onToggleVideo,
  popoutOpen,
  onTogglePopout,
  shuffle,
  onToggleShuffle,
  loop,
  onToggleLoop,
  ratingPending,
  onRate,
}: {
  currentSong: Track;
  volume: number;
  setVolume: (volume: number) => void;
  onPlay: () => void;
  onPause: () => void;
  onNext: () => void;
  onPrevious: () => void;
  isPlaying: boolean;
  elapsed: number;
  duration: number;
  canNext: boolean;
  canPrevious: boolean;
  queueOpen: boolean;
  onToggleQueue: () => void;
  hasVideo: boolean;
  videoOpen: boolean;
  onToggleVideo: () => void;
  popoutOpen: boolean;
  onTogglePopout: () => void;
  shuffle: boolean;
  onToggleShuffle: () => void;
  loop: boolean;
  onToggleLoop: () => void;
  ratingPending: boolean;
  onRate: (rating: LikeStatus) => void;
}) => {
  const likeStatus = currentSong.likeStatus ?? "INDIFFERENT";
  const stageOpen = useNowPlayingOpen();
  const cover = currentSong.thumbnails[0]?.url;

  // Playbar only: cap the text so a long title or credit list can't push the
  // like buttons toward the transport controls. The cap is a `ch` width, so it
  // still shrinks with the window. Below `md` the like buttons overlay the
  // title, so there the text stays fully responsive and does not scroll.
  const trackTitle = (capped: boolean) => (
    <>
      {capped ? (
        <ScrollingText maxChars={PLAYBAR_TITLE_CHARS} reveal="self" className="text-sm font-medium text-primary">
          {currentSong.title}
        </ScrollingText>
      ) : (
        <span className="block truncate text-sm font-medium text-primary">{currentSong.title}</span>
      )}
      {capped ? (
        <ScrollingText maxChars={PLAYBAR_TITLE_CHARS} reveal="self" className="text-[13px] text-primary-dark">
          <SongCredits song={currentSong} />
        </ScrollingText>
      ) : (
        <span className="block truncate text-[13px] text-primary-dark">
          <SongCredits song={currentSong} />
        </span>
      )}
    </>
  );

  return (
    <div className="grid grid-cols-[1fr_auto_1fr] items-center gap-4">
      <div className="flex min-w-0 items-center">
        <div className="group/track relative flex w-fit max-w-full items-center gap-3">
          <button
            type="button"
            onClick={nowPlaying.toggle}
            aria-label={stageOpen ? "Close Now Playing" : "Open Now Playing"}
            aria-pressed={stageOpen}
            className="group/cover relative size-14 shrink-0 cursor-pointer overflow-hidden rounded-lg bg-white/5 shadow-[0_2px_10px_rgb(0_0_0/0.35)]"
          >
            {cover && <img src={cover} alt="" className="size-full object-cover" />}
            <span
              className={cn(
                "absolute inset-0 grid place-items-center bg-black/45 text-xl text-white opacity-0 transition-opacity duration-150",
                "group-hover/cover:opacity-100 group-focus-visible/cover:opacity-100",
              )}
            >
              <span className={stageOpen ? "icon-[solar--alt-arrow-down-linear]" : "icon-[solar--alt-arrow-up-linear]"} />
            </span>
          </button>
          <div className="relative min-w-0 max-md:min-w-24">
            <div className="min-w-0 max-md:hidden">{trackTitle(true)}</div>
            <div
              className={cn(
                "hidden min-w-0 transition-opacity duration-200 ease-out max-md:block",
                "group-hover/track:opacity-0 group-focus-within/track:opacity-0",
              )}
            >
              {trackTitle(false)}
            </div>
            <div
              className={cn(
                "pointer-events-none absolute inset-y-0 left-0 z-10 hidden translate-x-4 items-center gap-1 opacity-0 transition-[opacity,translate] duration-200 ease-out max-md:flex",
                "group-hover/track:pointer-events-auto group-hover/track:translate-x-0 group-hover/track:opacity-100",
                "group-focus-within/track:pointer-events-auto group-focus-within/track:translate-x-0 group-focus-within/track:opacity-100",
              )}
            >
              <RatingButtons likeStatus={likeStatus} pending={ratingPending} onRate={onRate} />
            </div>
          </div>
          <div className="flex items-center gap-0.5 pl-1 max-md:hidden">
            <RatingButtons likeStatus={likeStatus} pending={ratingPending} onRate={onRate} />
          </div>
        </div>
      </div>

      <div className="flex items-center gap-1.5">
        <IconButton
          iconClass="icon-[solar--shuffle-linear]"
          label={shuffle ? "Turn shuffle off" : "Shuffle"}
          size="md"
          tone="ghost"
          iconScale="secondary"
          onClick={onToggleShuffle}
          className={cn(shuffle && "text-accent hover:text-accent")}
        />
        <IconButton
          iconClass="icon-[solar--skip-previous-bold]"
          label="Previous"
          size="md"
          tone="ghost"
          iconScale="transport"
          onClick={onPrevious}
          disabled={!canPrevious}
          className="text-primary"
        />
        <button
          type="button"
          aria-label={isPlaying ? "Pause" : "Play"}
          onClick={isPlaying ? onPause : onPlay}
          className="mx-1 grid size-11 shrink-0 cursor-pointer place-items-center rounded-full bg-white text-2xl text-black shadow-[0_4px_14px_rgb(0_0_0/0.35)] hover:bg-white/90"
        >
          <span className={isPlaying ? "icon-[solar--pause-bold]" : "icon-[solar--play-bold] translate-x-px"} />
        </button>
        <IconButton
          iconClass="icon-[solar--skip-next-bold]"
          label="Next"
          size="md"
          tone="ghost"
          iconScale="transport"
          onClick={onNext}
          disabled={!canNext}
          className="text-primary"
        />
        <IconButton
          iconClass={loop ? "icon-[solar--repeat-one-minimalistic-linear]" : "icon-[solar--repeat-linear]"}
          label={loop ? "Stop repeating" : "Repeat this song"}
          size="md"
          tone="ghost"
          iconScale="secondary"
          onClick={onToggleLoop}
          className={cn(loop && "text-accent hover:text-accent")}
        />
      </div>

      <div className="flex items-center gap-0.5 justify-self-end pr-1">
        {duration > 0 && (
          <span className="mr-2 text-xs tabular-nums text-primary-dark max-lg:hidden">
            {formatTime(elapsed)} <span className="text-white/25">/</span> {formatTime(duration)}
          </span>
        )}
        <SleepTimerMenu />
        {hasVideo && (
          <IconButton
            iconClass="icon-[solar--video-frame-linear]"
            label={videoOpen ? "Hide video" : "Show video"}
            size="md"
            tone={videoOpen ? "active" : "ghost"}
            iconScale="dense"
            onClick={onToggleVideo}
          />
        )}
        <IconButton
          iconClass="icon-[lucide--picture-in-picture-2]"
          label={popoutOpen ? "Close the player popout" : "Open the player popout"}
          size="md"
          tone={popoutOpen ? "active" : "ghost"}
          iconScale="dense"
          onClick={onTogglePopout}
        />
        <VolumeControl volume={volume} setVolume={setVolume} />
        <IconButton
          iconClass={cn(
            "icon-[solar--alt-arrow-up-bold] transition-transform duration-500 ease-[cubic-bezier(0.22,1,0.36,1)]",
            queueOpen && "rotate-180 translate-y-[1.5px]",
          )}
          label={queueOpen ? "Close queue" : "Show queue"}
          size="md"
          tone="ghost"
          iconScale="transport"
          onClick={onToggleQueue}
          className={queueOpen ? "text-primary" : undefined}
        />
      </div>
    </div>
  );
};
