import type { ReactNode } from "react";
import { cn } from "@/util/cn";

/**
 * One titled group of settings: a small label, a hairline, then its rows. No
 * card fill, because the rows already sit on the page's own surface and the
 * extra box only competes with the controls.
 */

export const SettingsSection = ({ title, badge, children }: { title: string; badge?: ReactNode; children: ReactNode }) => (
  <section className="space-y-1">
    <div className="flex items-center gap-2">
      <h2 className="text-[11px] font-semibold tracking-[0.08em] text-primary-dark uppercase">{title}</h2>
      {badge}
    </div>
    <div className="divide-y divide-white/[0.06] border-t border-white/[0.06]">{children}</div>
  </section>
);

/**
 * A short row of mutually exclusive choices, for a setting with a few named
 * values (crossfade length, audio quality).
 */
export const SettingsChoice = <T extends string | number>({
  value,
  options,
  onChange,
  disabled = false,
  label,
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
  disabled?: boolean;
  label: string;
}) => (
  <div role="radiogroup" aria-label={label} className="flex shrink-0 items-center gap-0.5 rounded-full bg-white/[0.05] p-0.5">
    {options.map((option) => {
      const active = option.value === value;
      return (
        <button
          key={String(option.value)}
          type="button"
          role="radio"
          aria-checked={active}
          disabled={disabled}
          onClick={() => onChange(option.value)}
          className={cn(
            "h-7 min-w-10 cursor-pointer rounded-full px-3 text-[13px] transition-colors duration-150 disabled:cursor-not-allowed disabled:opacity-50",
            active ? "bg-white/[0.14] font-medium text-primary" : "text-primary-dark hover:text-primary",
          )}
        >
          {option.label}
        </button>
      );
    })}
  </div>
);

export const SettingsAction = ({ children, onClick, disabled = false, primary = false }: {
  children: ReactNode;
  onClick: () => void;
  disabled?: boolean;
  /** Filled white, for the one action a section wants the eye on. */
  primary?: boolean;
}) => (
  <button
    type="button"
    onClick={onClick}
    disabled={disabled}
    className={cn(
      "h-8 shrink-0 cursor-pointer rounded-full px-3.5 text-sm transition-colors disabled:cursor-not-allowed disabled:opacity-50",
      primary ? "bg-white font-medium text-black hover:bg-white/85" : "border border-white/20 text-primary hover:bg-white/10",
    )}
  >
    {children}
  </button>
);

/**
 * A label, a short explanation, and the control that changes it. The control
 * stays centred against the whole text block, and `detail` takes a result line
 * under the row so a status does not shove the control out of line.
 */
export const SettingsRow = ({
  title,
  description,
  control,
  detail,
  detailTone = "quiet",
  below,
}: {
  title: string;
  description?: string;
  /** Right-hand control: a switch, a button, or a value. */
  control?: ReactNode;
  detail?: string | null;
  detailTone?: "quiet" | "error";
  /** A wider control that sits under the text instead of beside it. */
  below?: ReactNode;
}) => (
  <div className="space-y-1.5 py-3.5">
    <div className="flex items-center justify-between gap-8">
      <div className="min-w-0">
        <div className="text-sm font-medium">{title}</div>
        {description && <p className="mt-0.5 max-w-[56ch] text-[13px] leading-snug text-primary-dark">{description}</p>}
      </div>
      {control && <div className="shrink-0">{control}</div>}
    </div>
    {below && <div className="pt-1.5">{below}</div>}
    {detail && (
      <p
        className={cn(
          "max-w-[56ch] text-sm",
          detailTone === "error" ? "text-red-500" : "text-primary-dark",
        )}
      >
        {detail}
      </p>
    )}
  </div>
);
