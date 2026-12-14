import { ACCENT_PRESETS, AUTO_ACCENT } from "@/lib/appearance";
import { cn } from "@/util/cn";

/** The accent swatches plus "Match cover art", which follows the playing song. */
export const AccentPicker = ({ value, onChange }: { value: string; onChange: (accent: string) => void }) => {
  const current = value.toLowerCase();
  const auto = current === AUTO_ACCENT;
  return (
    <div role="radiogroup" aria-label="Accent colour" className="flex flex-wrap items-center gap-2">
      {ACCENT_PRESETS.map((preset) => {
        const active = current === preset.hex;
        return (
          <button
            key={preset.hex}
            type="button"
            role="radio"
            aria-checked={active}
            aria-label={preset.name}
            title={preset.name}
            onClick={() => onChange(preset.hex)}
            className={cn(
              "grid size-7 cursor-pointer place-items-center rounded-full ring-offset-2 ring-offset-primary transition-[box-shadow,scale] duration-150 hover:scale-110",
              active ? "ring-2 ring-white/80" : "ring-0",
            )}
            style={{ backgroundColor: preset.hex }}
          >
            {active && <span className="icon-[solar--check-read-linear] text-sm text-white drop-shadow" />}
          </button>
        );
      })}
      <button
        type="button"
        role="radio"
        aria-checked={auto}
        onClick={() => onChange(AUTO_ACCENT)}
        className={cn(
          "ml-1 flex h-7 cursor-pointer items-center gap-1.5 rounded-full border px-3 text-[13px] transition-colors duration-150",
          auto ? "border-white/70 bg-white/10 text-primary" : "border-white/15 text-primary-dark hover:bg-white/[0.06] hover:text-primary",
        )}
      >
        <span
          aria-hidden="true"
          className="size-3.5 rounded-full bg-[conic-gradient(from_200deg,#e5484d,#e2a336,#30a46c,#3e7bfa,#8e4ec6,#e5484d)]"
        />
        Match cover art
      </button>
    </div>
  );
};
