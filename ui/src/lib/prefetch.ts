import { PyBridge } from "@/lib/api";

/**
 * Predictive loading: a pointer that rests on something that opens an album,
 * playlist or artist for a moment starts that page's read, so the click paints
 * from a warm cache. The backend shares an identical request in flight, so a
 * click during the prefetch waits on the same round trip instead of a second.
 *
 * One delegated listener covers the whole app. A link is recognised by its
 * href; a card that navigates from script names its route in `data-prefetch`.
 */

const HOVER_DELAY_MS = 120;
const MAX_IN_FLIGHT = 3;
/** A page read inside this window is still warm, so it is not asked for again. */
const FRESH_MS = 60_000;

type Target = { kind: "album" | "playlist" | "artist"; id: string };

const ROUTE = /^#?\/(album|playlist|artist)\/([^/?#]+)/;

/** Reads `/album/<id>`, `#/album/<id>` or a full hash URL into a page to warm. */
export const prefetchTarget = (href: string | null | undefined): Target | null => {
  if (!href) return null;
  const hashAt = href.indexOf("#/");
  const path = hashAt >= 0 ? href.slice(hashAt) : href;
  const match = ROUTE.exec(path);
  if (!match) return null;
  return { kind: match[1] as Target["kind"], id: decodeURIComponent(match[2]) };
};

const warmedAt = new Map<string, number>();
let inFlight = 0;

const read = (target: Target) => {
  if (target.kind === "album") return PyBridge.getAlbum(target.id);
  if (target.kind === "artist") return PyBridge.getArtist(target.id);
  return PyBridge.getPlaylistItems(target.id);
};

/** Start a page's read now, unless it is warm already or enough are running. */
export const prefetch = (target: Target) => {
  const key = `${target.kind}:${target.id}`;
  const last = warmedAt.get(key);
  if (last && Date.now() - last < FRESH_MS) return;
  if (inFlight >= MAX_IN_FLIGHT) return;
  warmedAt.set(key, Date.now());
  inFlight += 1;
  void read(target).finally(() => {
    inFlight -= 1;
  });
};

const hrefOf = (element: Element) =>
  element.getAttribute("data-prefetch") ?? (element instanceof HTMLAnchorElement ? element.getAttribute("href") : null);

let installed = false;

/** Called once from the main window. */
export const installHoverPrefetch = () => {
  if (installed) return;
  installed = true;
  let timer = 0;
  let pending: Element | null = null;

  const cancel = () => {
    window.clearTimeout(timer);
    pending = null;
  };

  document.addEventListener(
    "pointerover",
    (event) => {
      if (event.pointerType === "touch") return;
      const element = (event.target as Element | null)?.closest?.("[data-prefetch], a[href]");
      if (!element || element === pending) return;
      cancel();
      const target = prefetchTarget(hrefOf(element));
      if (!target) return;
      pending = element;
      timer = window.setTimeout(() => {
        pending = null;
        prefetch(target);
      }, HOVER_DELAY_MS);
    },
    { passive: true },
  );

  document.addEventListener(
    "pointerout",
    (event) => {
      if (!pending) return;
      const into = event.relatedTarget as Node | null;
      if (into && pending.contains(into)) return;
      cancel();
    },
    { passive: true },
  );
};
