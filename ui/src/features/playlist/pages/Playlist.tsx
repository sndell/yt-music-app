import { SkeletonCollectionPage, SkeletonBlock, SkeletonTrackRows } from "@/components/ui/Skeleton";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useParams, useLocation } from "wouter";
import { PyBridge, type LikeStatus, type PlaylistDetails, type PlaylistItemRef, type PlaylistPatch, type PlaylistSummary } from "@/lib/api";
import { usePlayer } from "@/features/player";
import { hexToRgba } from "@/util/hex_to_rgba";
import { CollectionHeader, CollectionMeta } from "@/components/ui/CollectionHeader";
import { PlaybackButtons } from "@/components/ui/PlaybackButtons";
import { StickyCollectionBar } from "@/components/ui/StickyCollectionBar";
import { ConfirmDialog } from "@/components/ui/ConfirmDialog";
import { EditPlaylistDialog } from "@/components/ui/EditPlaylistDialog";
import { useEdgeFade } from "@/components/ui/useEdgeFade";
import { useToast } from "@/components/ui/Toast";
import type { PlaybackExtraAction } from "@/components/ui/PlaybackButtons";
import { moveItem } from "@/lib/orderMap";
import { usePlaylist, type PlaylistChangedDetail, type PlaylistRestore } from "../hooks/usePlaylist.tsx";
import { PlaylistTrackList } from "../components/PlaylistTrackList";
import type { Track } from "@/lib/api";

const withRatings = (playlist: PlaylistDetails, ratings: Record<string, LikeStatus>): PlaylistDetails => {
  let changed = false;
  const tracks = playlist.tracks.map((track) => {
    const status = ratings[track.videoId];
    if (!status || status === track.likeStatus) return track;
    changed = true;
    return { ...track, likeStatus: status };
  });
  return changed ? { ...playlist, tracks } : playlist;
};

/** Apply header fields an edit already made, so the view does not re-read them. */
const withPatch = (playlist: PlaylistDetails, patch: PlaylistPatch): PlaylistDetails => ({
  ...playlist,
  ...(patch.title != null ? { title: patch.title } : {}),
  ...(patch.description != null ? { description: patch.description } : {}),
  ...(patch.privacy != null ? { privacy: patch.privacy } : {}),
});

const PlaylistTracksLoading = ({ summary }: { summary: PlaylistSummary }) => {
  const thumbnailUrl = summary.thumbnails?.[0]?.url;

  return (
    <div className="@container flex flex-1 flex-col overflow-hidden">
      <CollectionHeader
        eyebrow="Playlist"
        title={summary.title}
        artworkUrl={thumbnailUrl}
        meta={[
          <span key="loading" className="inline-flex items-center gap-2">
            <span className="icon-[solar--loader-linear] animate-spin text-base" aria-hidden="true" />
            Loading tracks
          </span>,
        ]}
        actions={
          <div className="flex items-center gap-2" aria-hidden="true">
            <SkeletonBlock className="h-10 w-24 rounded-full" />
            <SkeletonBlock className="h-10 w-10 rounded-full" />
          </div>
        }
      />

      <div className="min-h-0 flex-1 overflow-hidden px-3 pt-5 sm:px-4">
        <SkeletonTrackRows count={14} />
      </div>
    </div>
  );
};

const PlaylistLoadFailed = ({ message, onReload }: { message: string; onReload: () => void }) => (
  <p role="alert" className="flex-1 p-6 text-sm text-primary-dark">
    {message}{" "}
    <button type="button" onClick={onReload} className="cursor-pointer text-primary hover:underline">
      Reload
    </button>
  </p>
);

export const Playlist = () => {
  const { id } = useParams();
  const [, navigate] = useLocation();
  const { playlists, fetchPlaylists, removeFromPlaylist, restorePlaylistItems, displayCount, editPlaylist, deletePlaylist, ratePlaylist } =
    usePlaylist();
  const { playPlaylist, trackRatings, trueShufflePlaylist } = usePlayer();
  const ratingsRef = useRef(trackRatings);
  ratingsRef.current = trackRatings;
  const [playlist, setPlaylist] = useState<PlaylistDetails | null>(null);
  const [loadedId, setLoadedId] = useState(id);
  const [nextToken, setNextToken] = useState<string | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  /** Some pages never arrived, so the last row shown is not the playlist's last. */
  const [incomplete, setIncomplete] = useState(false);
  const [attempt, setAttempt] = useState(0);
  // Bumped by every load so a newer one cancels an older one. Two loaders
  // appending to the same list would duplicate rows.
  const loadSeqRef = useRef(0);
  const [isScrolled, setIsScrolled] = useState(false);
  const [reorderError, setReorderError] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Track[] | null>(null);
  const [editing, setEditing] = useState(false);
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const headerRef = useRef<HTMLDivElement>(null);
  const { showToast } = useToast();

  if (id !== loadedId) {
    setLoadedId(id);
    setPlaylist(null);
    setNextToken(null);
    setLoadError(null);
    setIncomplete(false);
    setIsScrolled(false);
  }

  /**
   * Read a playlist fresh from the first page to the last.
   *
   * Reports whether every page arrived, so a warm open can keep the cached
   * list when the refresh fails instead of shrinking it.
   */
  const readWhole = useCallback(
    async (
      playlistId: string,
      isCurrent: () => boolean,
    ): Promise<{ data: PlaylistDetails; complete: boolean } | null> => {
      const first = await PyBridge.getPlaylistItems(playlistId, true);
      if (!isCurrent() || !first.success || !Array.isArray(first.data.tracks) || !first.data.title) return null;
      let tracks = first.data.tracks;
      let token = first.data.nextToken ?? null;
      let complete = true;
      // A token that comes back twice would loop forever, so each is spent once.
      const seen = new Set<string>();
      while (token && !seen.has(token)) {
        seen.add(token);
        const page = await PyBridge.getPlaylistPage(playlistId, token);
        if (!isCurrent()) return null;
        if (!page.success || page.data.tracks.length === 0) {
          complete = false;
          break;
        }
        tracks = [...tracks, ...page.data.tracks];
        token = page.data.nextToken ?? null;
      }
      return { data: { ...first.data, tracks }, complete };
    },
    [],
  );

  useEffect(() => {
    if (!id) return;
    const seq = ++loadSeqRef.current;
    const isCurrent = () => loadSeqRef.current === seq;

    void (async () => {
      const first = await PyBridge.getPlaylistItems(id, false);
      if (!isCurrent()) return;
      if (!first.success || !Array.isArray(first.data.tracks) || !first.data.title) {
        setLoadError((!first.success && first.error.message) || "Could not load this playlist.");
        return;
      }
      setLoadError(null);
      setIncomplete(false);

      if (first.data.fromCache) {
        // Paint everything already cached, then swap in one fresh read. A
        // refresh that did not finish keeps the cached paint, so the list
        // never shrinks.
        setPlaylist(withRatings(first.data, ratingsRef.current));
        setNextToken(first.data.nextToken ?? null);
        const fresh = await readWhole(id, isCurrent);
        if (!isCurrent()) return;
        if (fresh?.complete) setPlaylist(withRatings(fresh.data, ratingsRef.current));
        else setIncomplete(Boolean(first.data.nextToken));
        setNextToken(null);
        return;
      }

      // Nothing cached: paint the first page, then stream the rest in behind
      // it, so a playlist is readable while its pages arrive.
      setPlaylist(withRatings(first.data, ratingsRef.current));
      setNextToken(first.data.nextToken ?? null);
      let token = first.data.nextToken ?? null;
      const seen = new Set<string>();
      while (token && !seen.has(token)) {
        seen.add(token);
        const page = await PyBridge.getPlaylistPage(id, token);
        if (!isCurrent()) return;
        if (!page.success || page.data.tracks.length === 0) {
          setIncomplete(!page.success);
          break;
        }
        setPlaylist((current) =>
          current
            ? withRatings({ ...current, tracks: [...current.tracks, ...page.data.tracks] }, ratingsRef.current)
            : current,
        );
        setNextToken(page.data.nextToken ?? null);
        token = page.data.nextToken ?? null;
      }
      setNextToken(null);
    })();

    return () => {
      // A later load or a route change supersedes this one.
      loadSeqRef.current += 1;
    };
  }, [id, readWhole, attempt]);

  // A sign-in that works again is worth another try, but only for a page that failed.
  useEffect(() => {
    if (!loadError) return;
    const retry = () => setAttempt((current) => current + 1);
    window.addEventListener("ytmusic-auth-changed", retry);
    return () => window.removeEventListener("ytmusic-auth-changed", retry);
  }, [loadError]);

  // A rename, visibility change, or added song from the sidebar should refresh
  // the playlist view when it is showing that playlist. Header-only edits land
  // straight away; only a change to the songs is worth reading again.
  useEffect(() => {
    if (!id) return;
    const onChanged = (event: Event) => {
      const detail = (event as CustomEvent<PlaylistChangedDetail>).detail;
      if (!detail?.playlistId || detail.playlistId !== id) return;
      const patch = detail.patch;
      if (patch) {
        setPlaylist((current) => (current && current.id === id ? withPatch(current, patch) : current));
      }
      if (!detail.tracksChanged) return;
      const seq = ++loadSeqRef.current;
      const isCurrent = () => loadSeqRef.current === seq;
      void readWhole(id, isCurrent).then((fresh) => {
        if (!isCurrent()) return;
        if (fresh?.complete) {
          setPlaylist(withRatings(fresh.data, ratingsRef.current));
          setIncomplete(false);
        }
        setNextToken(null);
      });
    };
    window.addEventListener("ytmusic-playlist-changed", onChanged);
    return () => {
      window.removeEventListener("ytmusic-playlist-changed", onChanged);
    };
  }, [id, readWhole]);

  useEffect(() => {
    setPlaylist((current) => (current ? withRatings(current, trackRatings) : current));
  }, [trackRatings]);

  // Leaving a scrolled playlist can emit a scroll event after the route change
  // clears this flag. The next playlist then paints with the compact header
  // already open, and a short list never scrolls again to close it.
  const playlistReadyId = playlist?.title && loadedId === id ? id : null;
  useLayoutEffect(() => {
    if (!playlistReadyId) return;
    if (scrollContainerRef.current) scrollContainerRef.current.scrollTop = 0;
    setIsScrolled(false);
  }, [playlistReadyId]);

  useEdgeFade(scrollContainerRef, { top: false }, playlist?.tracks.length);

  const handleScroll = () => {
    const container = scrollContainerRef.current;
    const header = headerRef.current;
    if (!container || !header || !container.isConnected) return;
    const headerHeight = header.offsetHeight;
    if (headerHeight <= 0) return;
    setIsScrolled(container.scrollTop > headerHeight * 0.75);
  };

  const reload = () => {
    setLoadError(null);
    setAttempt((current) => current + 1);
  };

  if (!playlist?.title) {
    if (loadError) return <PlaylistLoadFailed message={loadError} onReload={reload} />;

    const summary = playlists.find((item) => item.playlistId === id);
    if (summary?.title) return <PlaylistTracksLoading summary={summary} />;

    return <SkeletonCollectionPage />;
  }

  const { title, description, thumbnails, author, year, trackCount: serverTrackCount, privacy, dominantColor } = playlist;
  // The header count is what YouTube reported when the list was read. This
  // session's own edits are newer than that, so they hold the number until a
  // later read of the library confirms it.
  const trackCount = displayCount(id, serverTrackCount);
  const thumbnailUrl = thumbnails?.[0]?.url;

  const trackWash = dominantColor
    ? `linear-gradient(to bottom, ${hexToRgba(dominantColor, 0.18)}, transparent)`
    : "transparent";

  const playlistMeta = [author?.name || null, year, `${trackCount} ${trackCount === 1 ? "song" : "songs"}`, privacy?.toLowerCase()];

  const stickyBg = dominantColor ? hexToRgba(dominantColor, 0.4) : "black";

  const play = (mode: "play" | "shuffle") => {
    if (!id) return;
    void playPlaylist(id, mode);
  };

  const shuffleMenu =
    playlist.tracks.length > 0
      ? {
          onShuffle: () => play("shuffle"),
          // The list can still be loading, so shuffle reads the whole playlist
          // rather than only the rows that have arrived.
          onTrueShuffle: () => {
            if (id) void trueShufflePlaylist(id);
          },
        }
      : undefined;

  const reorderTrack = (from: number, to: number) => {
    if (!id || !playlist) return;
    const previous = playlist.tracks;
    const next = moveItem(previous, from, to);
    if (next === previous) return;
    const moved = next[to];
    if (!moved?.setVideoId) return;
    const before = next[to + 1]?.setVideoId ?? "";
    setReorderError(null);
    setPlaylist({ ...playlist, tracks: next });
    void PyBridge.movePlaylistItem(id, moved.setVideoId, before).then((result) => {
      if (result.success) return;
      setPlaylist((current) => (current && current.id === id ? { ...current, tracks: previous } : current));
      setReorderError(result.error.message || "Could not reorder this playlist");
    });
  };

  const runRemoval = async (): Promise<boolean> => {
    if (!id || !playlist || !removing) return false;
    const snapshot = playlist.tracks;
    const items: PlaylistItemRef[] = removing
      .filter((track) => track.setVideoId)
      .map((track) => ({ videoId: track.videoId, setVideoId: track.setVideoId }));
    if (items.length === 0) return true;
    // Drop the rows right away; only roll them back when YouTube says no.
    const removedSet = new Set(items.map((item) => item.setVideoId));
    setPlaylist((current) => (current && current.id === id ? { ...current, tracks: snapshot.filter((track) => !removedSet.has(track.setVideoId)) } : current));
    const ok = await removeFromPlaylist(id, items);
    if (!ok) {
      setPlaylist((current) => (current && current.id === id ? { ...current, tracks: snapshot } : current));
      return false;
    }
    const sorted = [...items].sort(
      (a, b) => snapshot.findIndex((track) => track.setVideoId === a.setVideoId) - snapshot.findIndex((track) => track.setVideoId === b.setVideoId),
    );
    const undo = async () => {
      if (id == null) return;
      // Each row goes back behind the first row that outlived it, so a single
      // song lands in its exact slot and a run of them keeps its order. One
      // call adds and moves them all instead of one playlist read per song.
      const restores: PlaylistRestore[] = sorted.map((item) => {
        const index = snapshot.findIndex((track) => track.setVideoId === item.setVideoId);
        let beforeSetVideoId: string | null = null;
        for (let next = Math.max(index + 1, 0); next < snapshot.length; next++) {
          const setVideoId = snapshot[next].setVideoId;
          if (setVideoId && !removedSet.has(setVideoId)) {
            beforeSetVideoId = setVideoId;
            break;
          }
        }
        return { videoId: item.videoId, beforeSetVideoId };
      });
      await restorePlaylistItems(id, restores);
    };
    showToast(
      sorted.length === 1 ? `Removed 1 song from ${playlist.title}` : `Removed ${sorted.length} songs from ${playlist.title}`,
      "success",
      { label: "Undo", onClick: () => void undo() },
    );
    return true;
  };

  const removable = Boolean(id && playlist?.owned && id !== "LM" && playlist.tracks.some((track) => track.setVideoId));

  const editable = Boolean(id && playlist?.owned && id !== "LM");

  const saved = Boolean(id && playlists.some((entry) => entry.playlistId === id));
  const extraActions: PlaybackExtraAction[] = [];
  if (id && !playlist?.owned) {
    extraActions.push({
      label: saved ? "Remove from your library" : "Save playlist to your library",
      iconClass: saved ? "icon-[solar--heart-bold]" : "icon-[solar--heart-linear]",
      active: saved,
      onClick: () => {
        if (!id) return;
        void ratePlaylist(id, saved).then((ok) => {
          if (ok) void fetchPlaylists(true);
        });
      },
    });
  }
  if (editable) {
    extraActions.push({
      label: "Edit playlist",
      iconClass: "icon-[solar--pen-2-linear]",
      onClick: () => setEditing(true),
    });
  }

  return (
    <div className="@container relative flex flex-1 flex-col overflow-hidden">
      <StickyCollectionBar
        visible={isScrolled}
        background={stickyBg}
        thumbnailUrl={thumbnailUrl}
        title={title}
        meta={<CollectionMeta className="text-xs" parts={playlistMeta} />}
        onPlay={() => play("play")}
        shuffleMenu={shuffleMenu}
        extra={extraActions}
      />

      {/* Scrollable content */}
      <div
        key={id}
        ref={scrollContainerRef}
        onScroll={handleScroll}
        className="overflow-x-hidden overflow-y-auto flex-1 scrollbar [overflow-anchor:none]"
      >
        <CollectionHeader
          headerRef={headerRef}
          eyebrow="Playlist"
          title={title}
          artworkUrl={thumbnailUrl}
          description={description}
          descriptionPlaceholder
          meta={playlistMeta}
          dominantColor={dominantColor}
          actions={<PlaybackButtons onPlay={() => play("play")} shuffleMenu={shuffleMenu} extra={extraActions} />}
        />

        {reorderError && <p className="px-6 pt-4 text-sm text-red-400">{reorderError}</p>}
        {incomplete && (
          <p role="alert" className="px-6 pt-4 text-sm text-primary-dark">
            Could not load the rest of this playlist.{" "}
            <button type="button" onClick={reload} className="cursor-pointer text-primary hover:underline">
              Reload
            </button>
          </p>
        )}
        <PlaylistTrackList
          tracks={playlist.tracks}
          gradient={trackWash}
          playlistId={id}
          // A drop on the last loaded row would move the song to the real end.
          onReorder={incomplete ? undefined : reorderTrack}
          removable={removable}
          onRemoveTracks={(tracks) => setRemoving(tracks)}
          filterable
          hasMore={Boolean(nextToken)}
          totalCount={trackCount}
        />
      </div>

      {removing && (
        <ConfirmDialog
          title={removing.length === 1 ? "Remove song from playlist?" : `Remove ${removing.length} songs from playlist?`}
          message={
            <p>
              <span className="font-semibold text-primary">{playlist.title}</span> will no longer contain{" "}
              {removing.length === 1 ? (
                <span className="font-semibold text-primary">{removing[0].title}</span>
              ) : (
                `${removing.length} songs`
              )}
              . You can undo right after.
            </p>
          }
          confirmLabel="Remove"
          busyLabel="Removing…"
          danger
          onConfirm={runRemoval}
          onCancel={() => setRemoving(null)}
        />
      )}

      {editing && playlist && id && (
        <EditPlaylistDialog
          initialTitle={title}
          initialDescription={description ?? ""}
          initialPrivacy={privacy ?? "PRIVATE"}
          onSubmit={async (patch) => {
            const ok = await editPlaylist(id, {
              ...(patch.title !== title ? { title: patch.title } : {}),
              ...(patch.description !== (description ?? "") ? { description: patch.description } : {}),
              ...(patch.privacy !== privacy ? { privacy: patch.privacy } : {}),
            });
            if (ok) {
              setPlaylist((current) =>
                current && current.id === id
                  ? { ...current, title: patch.title, description: patch.description, privacy: patch.privacy }
                  : current,
              );
            }
            return ok;
          }}
          onDelete={async () => {
            if (!id) return false;
            const ok = await deletePlaylist(id);
            if (ok) {
              showToast("Playlist deleted");
              setEditing(false);
              navigate("/");
            }
            return ok;
          }}
          onCancel={() => setEditing(false)}
        />
      )}
    </div>
  );
};
