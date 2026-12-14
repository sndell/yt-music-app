import { cn } from "@/util/cn";
import { useSetting } from "@/lib/settings";

/**
 * Placeholders shaped like the content that is on its way, so a page holds its
 * layout while it loads instead of jumping from a centred spinner to a full
 * list. The `skeleton` utility in globals.css draws the block and its sheen;
 * reduce motion stops the sheen.
 */

export const SkeletonBlock = ({ className }: { className?: string }) => (
  <div aria-hidden="true" className={cn("skeleton rounded-md", className)} />
);

/** Widths cycled through the rows, so the list reads as text rather than stripes. */
const ROW_WIDTHS = [
  { title: "w-44", sub: "w-24", album: "w-28" },
  { title: "w-56", sub: "w-20", album: "w-36" },
  { title: "w-32", sub: "w-28", album: "w-24" },
  { title: "w-48", sub: "w-16", album: "w-32" },
  { title: "w-36", sub: "w-24", album: "w-20" },
  { title: "w-52", sub: "w-20", album: "w-28" },
] as const;

/** Rows of a track list: art, title and artist, an album column on wide panes, a duration. */
export const SkeletonTrackRows = ({
  count = 12,
  album = true,
  className,
}: {
  count?: number;
  /** The collection pages show an album column; Home's quick picks do not. */
  album?: boolean;
  className?: string;
}) => {
  const compact = useSetting("compactLists");
  return (
    <div role="status" aria-label="Loading" className={cn("@container flex flex-col", className)}>
      {Array.from({ length: count }, (_, index) => {
        const row = ROW_WIDTHS[index % ROW_WIDTHS.length];
        return (
          <div key={index} className="flex items-center gap-3 px-2" style={{ height: compact ? 44 : 56 }}>
            <SkeletonBlock className={cn("shrink-0", compact ? "size-8" : "size-10")} />
            <div className="flex min-w-0 flex-1 flex-col gap-2">
              <SkeletonBlock className={cn("h-3 rounded-full", row.title)} />
              {!compact && <SkeletonBlock className={cn("h-2.5 rounded-full opacity-70", row.sub)} />}
            </div>
            {album && <SkeletonBlock className={cn("hidden h-2.5 rounded-full opacity-70 @2xl:block", row.album)} />}
            <SkeletonBlock className="ml-6 h-2.5 w-9 shrink-0 rounded-full opacity-70" />
          </div>
        );
      })}
    </div>
  );
};

/** One card: square (or round) art and two lines under it, sized like BrowseCard. */
export const SkeletonCard = ({ round = false }: { round?: boolean }) => (
  <div aria-hidden="true" className="w-36 shrink-0 sm:w-40">
    <SkeletonBlock className={cn("aspect-square w-full", round ? "rounded-full" : "rounded-lg")} />
    <SkeletonBlock className={cn("mt-2.5 h-3 w-4/5 rounded-full", round && "mx-auto")} />
    <SkeletonBlock className={cn("mt-2 h-2.5 w-1/2 rounded-full opacity-70", round && "mx-auto")} />
  </div>
);

/** A shelf: a heading and one row of cards, clipped where the pane ends. */
export const SkeletonCardRow = ({ count = 8, round = false, title = true }: { count?: number; round?: boolean; title?: boolean }) => (
  <div aria-hidden="true" className="min-w-0">
    {title && <SkeletonBlock className="mb-4 h-5 w-44 rounded-full" />}
    <div className="flex gap-4 overflow-hidden">
      {Array.from({ length: count }, (_, index) => (
        <SkeletonCard key={index} round={round} />
      ))}
    </div>
  </div>
);

/** A wrapping grid of cards, for the Library tabs. */
export const SkeletonCardGrid = ({ count = 12, round = false }: { count?: number; round?: boolean }) => (
  <div role="status" aria-label="Loading" className="flex flex-wrap gap-x-4 gap-y-6">
    {Array.from({ length: count }, (_, index) => (
      <SkeletonCard key={index} round={round} />
    ))}
  </div>
);

/** The header of a playlist or album page: cover, eyebrow, title, meta and the play buttons. */
export const SkeletonCollectionHeader = ({ layout = "cover" }: { layout?: "cover" | "banner" }) =>
  layout === "banner" ? (
    <div aria-hidden="true" className="flex min-h-72 flex-col justify-end bg-white/[0.03] px-5 pt-32 pb-7 @2xl:min-h-96 @2xl:px-8">
      <SkeletonBlock className="h-2.5 w-16 rounded-full" />
      <SkeletonBlock className="mt-4 h-12 w-72 max-w-full rounded-xl" />
      <SkeletonBlock className="mt-4 h-3 w-40 rounded-full opacity-70" />
      <div className="mt-6 flex gap-2">
        <SkeletonBlock className="h-10 w-24 rounded-full" />
        <SkeletonBlock className="h-10 w-10 rounded-full" />
      </div>
    </div>
  ) : (
    <div aria-hidden="true" className="bg-white/[0.03] px-5 pt-9 pb-8 @2xl:px-8">
      <div className="flex flex-col gap-6 @lg:flex-row @lg:items-end @lg:gap-8">
        <SkeletonBlock className="size-44 shrink-0 rounded-xl @lg:size-52 @2xl:size-64" />
        <div className="min-w-0 flex-1">
          <SkeletonBlock className="h-2.5 w-16 rounded-full" />
          <SkeletonBlock className="mt-4 h-10 w-80 max-w-full rounded-xl" />
          <SkeletonBlock className="mt-4 h-3 w-48 rounded-full opacity-70" />
          <div className="mt-6 flex gap-2">
            <SkeletonBlock className="h-10 w-24 rounded-full" />
            <SkeletonBlock className="h-10 w-10 rounded-full" />
            <SkeletonBlock className="h-10 w-10 rounded-full" />
          </div>
        </div>
      </div>
    </div>
  );

/** A whole collection page while its first read is out. */
export const SkeletonCollectionPage = ({ layout = "cover" }: { layout?: "cover" | "banner" }) => (
  <div className="@container flex flex-1 flex-col overflow-hidden" role="status" aria-label="Loading">
    <SkeletonCollectionHeader layout={layout} />
    <div className="min-h-0 flex-1 overflow-hidden px-3 pt-5 sm:px-4">
      <SkeletonTrackRows count={14} />
    </div>
  </div>
);
