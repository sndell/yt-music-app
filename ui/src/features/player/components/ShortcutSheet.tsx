import { useEffect } from "react";
import { Modal } from "@/components/ui/Modal";
import { SHORTCUTS } from "../hooks/useKeyboardShortcuts";

/** The keyboard shortcuts, opened with `?` or from the player bar. */
export const ShortcutSheet = ({ onClose }: { onClose: () => void }) => {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  return (
    <Modal onPointerDownOutside={onClose} cardClassName="max-w-sm p-5">
      <div className="mb-4 flex items-center justify-between">
        <h2 className="text-base font-semibold">Keyboard shortcuts</h2>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close"
          className="grid size-8 cursor-pointer place-items-center rounded-full text-primary-dark hover:bg-white/8 hover:text-primary"
        >
          <span className="icon-[solar--close-circle-linear] text-lg" />
        </button>
      </div>
      <ul className="space-y-0.5">
        {SHORTCUTS.map((shortcut) => (
          <li key={shortcut.keys.join("+")} className="flex items-center justify-between gap-6 py-1.5 text-sm">
            <span className="text-primary-dark">{shortcut.label}</span>
            <span className="flex shrink-0 items-center gap-1">
              {shortcut.keys.map((key) => (
                <kbd
                  key={key}
                  className="min-w-6 rounded-md border border-white/10 bg-white/[0.06] px-1.5 py-0.5 text-center font-sans text-xs text-primary shadow-[inset_0_-1px_0_rgb(255_255_255/0.06)]"
                >
                  {key}
                </kbd>
              ))}
            </span>
          </li>
        ))}
      </ul>
      <p className="mt-4 text-xs text-primary-dark">Shortcuts pause while you type in a field.</p>
    </Modal>
  );
};
