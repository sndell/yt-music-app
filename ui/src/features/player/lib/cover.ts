import type { Thumbnail } from "@/lib/api";

/**
 * The largest cover in a list, asked for at a size worth drawing large.
 *
 * Song payloads often carry only the 60px or 120px art. Google's image host
 * takes the size in the URL (`=w60-h60-l90-rj`), so the same picture comes back
 * at any size; other hosts are left as they are. The desktop app serves covers
 * from its local image cache, which takes the size as `?size=` and asks Google
 * for it on the cover's behalf.
 */
export const largeCover = (thumbnails: Thumbnail[] | null | undefined, size = 720) => {
  let best: Thumbnail | null = null;
  for (const thumb of thumbnails ?? []) {
    if (!thumb?.url) continue;
    if (!best || (thumb.width ?? 0) > (best.width ?? 0)) best = thumb;
  }
  const url = best?.url;
  if (!url) return undefined;
  if (/^http:\/\/127\.0\.0\.1:\d+\/img\//.test(url)) return `${url.split("?")[0]}?size=${size}`;
  if (/googleusercontent\.com|ggpht\.com/.test(url)) return url.replace(/=w\d+-h\d+/, `=w${size}-h${size}`);
  return url;
};
