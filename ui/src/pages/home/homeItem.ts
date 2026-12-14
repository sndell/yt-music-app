/** Helpers the Home shelves and the quick picks both use. */

import type { HomeItem } from "@/lib/api";

export const itemKey = (item: HomeItem, index: number) =>
  `${item.kind}-${item.videoId ?? item.browseId ?? item.playlistId ?? index}`;

export const albumOpenId = (item: HomeItem) => {
  if (item.kind !== "album") return null;
  if (item.browseId) return item.browseId;
  if (item.playlistId?.startsWith("OLAK5uy_")) return item.playlistId;
  return null;
};

/** The page an item opens, or null for a song (which plays) or an item with no id. */
export const itemRoute = (item: HomeItem) => {
  if (item.kind === "artist") return item.browseId ? `/artist/${item.browseId}` : null;
  const albumId = albumOpenId(item);
  if (albumId) return `/album/${albumId}`;
  if (item.kind === "playlist" && item.playlistId) return `/playlist/${item.playlistId}`;
  return null;
};
