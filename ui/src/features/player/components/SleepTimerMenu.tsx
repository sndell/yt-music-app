import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { cn } from "@/util/cn";
import { useMenuDismiss } from "@/components/ui/useMenuDismiss";
import { sleepTimer, useSleepTimer, type SleepTimer } from "../lib/sleepTimer";

const CHOICES: { label: string; value: number | "song" | "off" }[] = [
  { label: "Off", value: "off" },
  { label: "15 minutes", value: 15 },
  { label: "30 minutes", value: 30 },
  { label: "45 minutes", value: 45 },
  { label: "1 hour", value: 60 },
  { label: "End of current song", value: "song" },
];

const formatLeft = (ms: number) => {
  const total = Math.max(0, Math.ceil(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  if (hours > 0) return `${hours}:${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
  return `${minutes}:${String(seconds).padStart(2, "0")}`;
};

/** Time left on a timed timer, ticking once a second while one is set. */
const useRemaining = (timer: SleepTimer) => {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (timer.mode !== "time") return;
    // The clock read at mount is stale by however long the bar has been up.
    const first = window.setTimeout(() => setNow(Date.now()), 0);
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => {
      window.clearTimeout(first);
      window.clearInterval(tick);
    };
  }, [timer]);
  return timer.mode === "time" ? timer.endsAt - now : 0;
};

const isActive = (timer: SleepTimer, value: number | "song" | "off") => {
  if (value === "off") return timer.mode === "off";
  if (value === "song") return timer.mode === "song";
  return timer.mode === "time" && timer.minutes === value;
};

/**
 * The sleep timer in the player bar: a moon that opens a short menu, and shows
 * what is left while a timer runs.
 */
export const SleepTimerMenu = () => {
  const timer = useSleepTimer();
  const remaining = useRemaining(timer);
  const [open, setOpen] = useState(false);
  const [trigger, setTrigger] = useState<HTMLButtonElement | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const set = timer.mode !== "off";

  useLayoutEffect(() => {
    const menu = menuRef.current;
    const anchor = trigger?.getBoundingClientRect();
    if (!open || !menu || !anchor) return;
    const rect = menu.getBoundingClientRect();
    const left = Math.min(Math.max(8, anchor.left + anchor.width / 2 - rect.width / 2), window.innerWidth - 8 - rect.width);
    menu.style.left = `${left}px`;
    menu.style.top = `${Math.max(8, anchor.top - rect.height - 8)}px`;
  }, [open, trigger]);

  useMenuDismiss({ ref: menuRef, onClose: () => setOpen(false), trigger, flyoutAware: false, enabled: open });

  const choose = (value: number | "song" | "off") => {
    if (value === "off") sleepTimer.clear();
    else sleepTimer.set(value);
    setOpen(false);
  };

  const label = timer.mode === "time" ? formatLeft(remaining) : timer.mode === "song" ? "End of song" : null;

  return (
    <>
      <button
        ref={setTrigger}
        type="button"
        aria-label={label ? `Sleep timer: ${label}` : "Sleep timer"}
        aria-haspopup="menu"
        aria-expanded={open}
        title={label ? `Sleep timer: ${label}` : "Sleep timer"}
        onClick={() => setOpen((value) => !value)}
        className={cn(
          "flex h-10 shrink-0 cursor-pointer items-center justify-center gap-1.5 rounded-full text-primary-dark transition-colors duration-150 hover:bg-white/[0.06] hover:text-primary",
          set ? "bg-white/[0.06] px-3 text-primary" : "w-10",
        )}
      >
        <span className={cn("text-lg", set ? "icon-[solar--moon-sleep-bold] text-accent" : "icon-[solar--moon-sleep-linear]")} />
        {label && <span className="text-xs font-medium tabular-nums">{label}</span>}
      </button>
      {open &&
        createPortal(
          <div
            ref={menuRef}
            role="menu"
            aria-label="Sleep timer"
            className={cn(
              "fixed z-50 w-56 rounded-xl border border-white/[0.06] bg-[oklch(0.13_0.004_270)] p-1 shadow-[0_16px_40px_rgb(0_0_0/0.6)]",
              "origin-bottom transition-[scale,opacity] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] starting:scale-95 starting:opacity-0",
            )}
          >
            <div className="px-2.5 pt-1.5 pb-1 text-xs font-medium text-primary-dark">Stop playing after</div>
            {CHOICES.map((choice) => {
              const active = isActive(timer, choice.value);
              return (
                <button
                  key={String(choice.value)}
                  type="button"
                  role="menuitemradio"
                  aria-checked={active}
                  onClick={() => choose(choice.value)}
                  className={cn(
                    "flex w-full cursor-pointer items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-sm transition-colors duration-150 hover:bg-white/[0.07]",
                    active ? "text-primary" : "text-primary-dark hover:text-primary",
                  )}
                >
                  <span className="min-w-0 flex-1 truncate">{choice.label}</span>
                  {active && <span className="icon-[solar--check-circle-bold] shrink-0 text-base text-accent" />}
                </button>
              );
            })}
          </div>,
          document.body,
        )}
    </>
  );
};
