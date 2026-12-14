import { useRef, useState, type PointerEvent } from "react";
import { cn } from "@/util/cn";
import { formatTime } from "../lib/time";


/**
 * The seek line along the top edge of the player bar. It stays a hairline at
 * rest and thickens under the pointer, with the time under the cursor in a
 * small tooltip, so a seek lands where the user meant before they click.
 */
export const PlayerProgress = ({
  currentTime,
  duration,
  onSeek,
}: {
  currentTime: number;
  duration: number;
  onSeek: (time: number) => void;
}) => {
  const [isDragging, setIsDragging] = useState(false);
  const [dragValue, setDragValue] = useState(0);
  const [hover, setHover] = useState<{ x: number; width: number; time: number } | null>(null);
  const trackRef = useRef<HTMLDivElement>(null);

  const displayTime = isDragging ? dragValue : currentTime;
  const progress = duration > 0 ? Math.min(100, (displayTime / duration) * 100) : 0;

  const handleChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const value = Number(e.target.value);
    setDragValue(value);
    setIsDragging(true);
    onSeek(value);
  };

  const trackHover = (event: PointerEvent<HTMLDivElement>) => {
    const rect = trackRef.current?.getBoundingClientRect();
    if (!rect || rect.width === 0 || duration <= 0) return;
    const ratio = Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width));
    setHover({ x: ratio * rect.width, width: rect.width, time: ratio * duration });
  };

  const endDrag = () => setIsDragging(false);

  return (
    <div
      className="group/progress absolute -top-2.5 right-0 left-0 z-10 flex h-5 items-center"
      onPointerMove={trackHover}
      onPointerLeave={() => {
        setHover(null);
        endDrag();
      }}
    >
      <div
        ref={trackRef}
        className={cn(
          "relative h-[3px] w-full rounded-full bg-white/[0.09] transition-[height] duration-150 ease-out group-hover/progress:h-1.5",
          isDragging && "h-1.5",
        )}
      >
        {hover && (
          <div
            className="pointer-events-none absolute inset-y-0 left-0 rounded-full bg-white/[0.12]"
            style={{ width: hover.x }}
          />
        )}
        <div className="absolute inset-y-0 left-0 rounded-full bg-accent" style={{ width: `${progress}%` }} />
        <div
          className={cn(
            "pointer-events-none absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 scale-0 rounded-full bg-white shadow-[0_1px_4px_rgb(0_0_0/0.5)] transition-[scale] duration-150",
            "group-hover/progress:scale-100",
            isDragging && "scale-100",
          )}
          style={{ left: `${progress}%` }}
        />
        <input
          type="range"
          aria-label="Seek"
          aria-valuetext={`${formatTime(displayTime)} of ${formatTime(duration)}`}
          min={0}
          max={duration || 1}
          step={1}
          value={displayTime}
          onChange={handleChange}
          onPointerUp={endDrag}
          className="absolute top-1/2 h-5 w-full -translate-y-1/2 cursor-pointer opacity-0"
        />
      </div>
      {hover && (
        <div
          className="pointer-events-none absolute bottom-full mb-1 -translate-x-1/2 rounded-md bg-black/90 px-1.5 py-0.5 text-[11px] font-medium tabular-nums text-primary shadow-[0_4px_12px_rgb(0_0_0/0.5)]"
          style={{ left: Math.min(Math.max(hover.x, 20), hover.width - 20) }}
        >
          {formatTime(hover.time)}
        </div>
      )}
    </div>
  );
};
