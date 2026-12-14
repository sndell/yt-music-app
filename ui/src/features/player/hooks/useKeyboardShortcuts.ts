import { useEffect, useRef } from "react";
import { openSideSearch } from "@/lib/sideSearch";

export type ShortcutHandlers = {
  /** Playback keys only act once there is a song. */
  enabled: boolean;
  togglePlay: () => void;
  /** -1 or +1, one step. */
  seekBy: (direction: number) => void;
  next: () => void;
  previous: () => void;
  volumeBy: (direction: number) => void;
  toggleMute: () => void;
  like: () => void;
  showShortcuts: () => void;
};

/** The sheet lists these; the handler below is the other half. */
export const SHORTCUTS: { keys: string[]; label: string }[] = [
  { keys: ["Space"], label: "Play or pause" },
  { keys: ["←", "→"], label: "Back or forward 5 seconds" },
  { keys: ["Shift", "←"], label: "Previous song" },
  { keys: ["Shift", "→"], label: "Next song" },
  { keys: ["↑", "↓"], label: "Volume up or down" },
  { keys: ["M"], label: "Mute or unmute" },
  { keys: ["L"], label: "Like the current song" },
  { keys: ["Ctrl", "K"], label: "Search" },
  { keys: ["/"], label: "Search" },
  { keys: ["?"], label: "Show these shortcuts" },
];

/** A key pressed while typing belongs to the field, never to the player. */
const isTyping = (target: EventTarget | null) => {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  const tag = target.tagName;
  if (tag === "TEXTAREA" || tag === "SELECT") return true;
  if (tag !== "INPUT") return false;
  const type = (target as HTMLInputElement).type;
  return !["checkbox", "radio", "range", "button", "submit"].includes(type);
};

/** Controls that already use the arrows or space for themselves. */
const ownsKeys = (target: EventTarget | null) =>
  target instanceof Element &&
  Boolean(target.closest('[role="slider"], [role="menu"], [role="listbox"], [role="dialog"], input[type="range"]'));

/**
 * The open search field, else the floating search panel, which focuses its own
 * field on mount. The search page has no field of its own, so it is no target.
 */
const focusSearch = () => {
  const fields = [...document.querySelectorAll<HTMLInputElement>("input[aria-label='Search']")];
  const visible = fields.find((field) => field.offsetParent !== null);
  if (visible) {
    visible.focus();
    visible.select();
    return;
  }
  openSideSearch();
};

export const useKeyboardShortcuts = (handlers: ShortcutHandlers) => {
  const ref = useRef(handlers);
  useEffect(() => {
    ref.current = handlers;
  });

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      const h = ref.current;
      const typing = isTyping(event.target);

      if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === "k") {
        event.preventDefault();
        focusSearch();
        return;
      }
      if (typing || event.ctrlKey || event.metaKey || event.altKey) return;

      if (event.key === "/") {
        event.preventDefault();
        focusSearch();
        return;
      }
      if (event.key === "?") {
        event.preventDefault();
        h.showShortcuts();
        return;
      }
      if (!h.enabled || ownsKeys(event.target)) return;

      switch (event.key) {
        case " ":
          // A focused button would also take the press as a click.
          event.preventDefault();
          if (!event.repeat) h.togglePlay();
          return;
        case "ArrowLeft":
        case "ArrowRight": {
          event.preventDefault();
          const direction = event.key === "ArrowLeft" ? -1 : 1;
          if (event.shiftKey) {
            if (event.repeat) return;
            if (direction < 0) h.previous();
            else h.next();
          } else {
            h.seekBy(direction);
          }
          return;
        }
        case "ArrowUp":
        case "ArrowDown":
          // The content panes scroll with these unless something else has focus.
          event.preventDefault();
          h.volumeBy(event.key === "ArrowUp" ? 1 : -1);
          return;
        case "m":
        case "M":
          if (!event.repeat) h.toggleMute();
          return;
        case "l":
        case "L":
          if (!event.repeat) h.like();
          return;
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
};
