/**
 * Turns the appearance settings into the document's CSS variables.
 *
 * The accent is one colour, but it is drawn three ways: as a fill (progress,
 * switches), as text on the dark panels, and under text of its own. A preset
 * is tuned already; a cover colour is anything, so every accent goes through
 * the same adjustments in OKLCH, where lightness is perceptual and a lift does
 * not shift the hue.
 */

/** Presets offered in Settings: tuned to sit on the dark panels without glowing. */
export const ACCENT_PRESETS = [
  { name: "Red", hex: "#e5484d" },
  { name: "Orange", hex: "#f76b15" },
  { name: "Amber", hex: "#e2a336" },
  { name: "Green", hex: "#30a46c" },
  { name: "Teal", hex: "#12a594" },
  { name: "Blue", hex: "#3e7bfa" },
  { name: "Violet", hex: "#8e4ec6" },
  { name: "Pink", hex: "#d6409f" },
] as const;

export const AUTO_ACCENT = "auto";
const FALLBACK = ACCENT_PRESETS[0].hex;

type Oklch = { l: number; c: number; h: number };

const toLinear = (channel: number) => {
  const value = channel / 255;
  return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
};

const fromLinear = (value: number) => {
  const clamped = Math.min(1, Math.max(0, value));
  const srgb = clamped <= 0.0031308 ? clamped * 12.92 : 1.055 * clamped ** (1 / 2.4) - 0.055;
  return Math.round(srgb * 255);
};

const parse = (hex: string): [number, number, number] | null => {
  const match = /^#?([a-f\d]{2})([a-f\d]{2})([a-f\d]{2})$/i.exec(hex.trim());
  if (!match) return null;
  return [parseInt(match[1], 16), parseInt(match[2], 16), parseInt(match[3], 16)];
};

const toOklch = ([r, g, b]: [number, number, number]): Oklch => {
  const [lr, lg, lb] = [toLinear(r), toLinear(g), toLinear(b)];
  const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
  const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
  const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return { l: L, c: Math.hypot(a, bb), h: (Math.atan2(bb, a) * 180) / Math.PI };
};

const toRgb = ({ l: L, c, h }: Oklch): [number, number, number] => {
  const a = c * Math.cos((h * Math.PI) / 180);
  const b = c * Math.sin((h * Math.PI) / 180);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    fromLinear(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
    fromLinear(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
    fromLinear(-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s),
  ];
};

const hex = ([r, g, b]: [number, number, number]) =>
  `#${[r, g, b].map((channel) => channel.toString(16).padStart(2, "0")).join("")}`;

const luminance = ([r, g, b]: [number, number, number]) =>
  0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);

const contrast = (one: [number, number, number], two: [number, number, number]) => {
  const [hi, lo] = [luminance(one), luminance(two)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

/** The lightest panel accent text is drawn on (a hovered row), so it reads on all of them. */
const PANEL: [number, number, number] = [42, 43, 46];

export type AccentVariants = { fill: string; text: string; contrast: string };

export const accentVariants = (input: string | null | undefined): AccentVariants => {
  const rgb = parse(input ?? "") ?? parse(FALLBACK)!;
  const base = toOklch(rgb);
  // A cover colour can be nearly grey or nearly black. Keep its hue but give
  // the fill enough body to read as an accent rather than as another surface.
  const fill: Oklch = {
    l: Math.min(0.78, Math.max(0.55, base.l)),
    c: base.c < 0.03 ? base.c : Math.min(0.22, Math.max(0.1, base.c)),
    h: base.h,
  };
  const fillRgb = toRgb(fill);

  // Lift the text tone in small steps until it clears 4.5:1 on the panels.
  let text = { ...fill };
  let textRgb = fillRgb;
  while (contrast(textRgb, PANEL) < 4.5 && text.l < 0.95) {
    text = { ...text, l: text.l + 0.02, c: text.c * 0.97 };
    textRgb = toRgb(text);
  }

  const ink = contrast(fillRgb, [255, 255, 255]) >= contrast(fillRgb, [10, 10, 12]) ? "#ffffff" : "#0b0b0d";
  return { fill: hex(fillRgb), text: hex(textRgb), contrast: ink };
};

export const applyAccent = (color: string | null | undefined) => {
  const variants = accentVariants(color);
  const root = document.documentElement.style;
  root.setProperty("--accent", variants.fill);
  root.setProperty("--accent-text", variants.text);
  root.setProperty("--accent-contrast", variants.contrast);
};

export const applyDensity = (compact: boolean) => {
  if (compact) document.documentElement.dataset.density = "compact";
  else delete document.documentElement.dataset.density;
};

export const applyMotion = (reduce: boolean) => {
  if (reduce) document.documentElement.dataset.motion = "reduce";
  else delete document.documentElement.dataset.motion;
};

/** The setting or the OS preference, for code that animates from script. */
export const prefersReducedMotion = () =>
  document.documentElement.dataset.motion === "reduce" ||
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;
