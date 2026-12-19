/**
 * Decides how one song hands over to the next, from what was measured of each.
 *
 * Every plan is the same shape: a stretch of the outgoing song the change
 * happens over, and a straight line that says where the incoming song should
 * be for each position of the outgoing one. What differs is how the line is
 * chosen. Two songs whose tempos are close get a line that puts bar on bar and
 * holds the beats together for the whole blend. Two that cannot be brought to
 * one tempo meet on a single bar line and change over quickly, because two
 * unmatched drum patterns sound wrong for exactly as long as both are heard. A
 * song with no beat that can be trusted gets the plain crossfade, with the
 * silence at either end left out.
 */

import type { BeatGrid, TrackAnalysis } from "@/lib/api/types";

/** A grid below this is not acted on. */
const TRUST = 0.5;
/**
 * The most either song's speed is changed. Speed and pitch move together here
 * (see `Player`), so this is also the detuning: six percent is a semitone, at
 * the moment that song is quietest.
 */
const MAX_STRETCH = 0.06;
/** How long the incoming song runs silent before it is heard, so its beat is already locked. */
const PREROLL_SECONDS = 0.6;
/** Below this the overlap is a click rather than a blend; the song ends normally instead. */
export const MIN_CROSSFADE_SECONDS = 0.75;

export type TransitionKind = "beatmatch" | "cut" | "crossfade";

export interface TransitionPlan {
  kind: TransitionKind;
  /** Outgoing positions the change runs between. */
  from: number;
  to: number;
  /** Incoming position paired with `from`, and incoming seconds per outgoing second after it. */
  entry: number;
  ratio: number;
  /** Incoming position before which it stays silent. */
  floor: number;
  /** Outgoing position at which the incoming song is started, and where it starts from. */
  launchAt: number;
  launchFrom: number;
  /** Whether the incoming song is held on the line by its speed. */
  steer: boolean;
  /** Outgoing position of the bar line the change turns on: the bass swap, or the cut. */
  pivot: number;
  /** One outgoing beat, in seconds. */
  beat: number;
}

export interface Outgoing {
  /** The element's own length, for a song that was never measured. */
  duration: number;
  analysis: TrackAnalysis | null;
}

const barBefore = (grid: BeatGrid, time: number) => {
  const bar = grid.period * 4;
  return grid.anchor + Math.floor((time - grid.anchor) / bar) * bar;
};

const barNear = (grid: BeatGrid, time: number) => {
  const bar = grid.period * 4;
  return grid.anchor + Math.round((time - grid.anchor) / bar) * bar;
};

/** The first bar line of a song, carried back from its first drum hit through whatever opens it. */
const firstBar = (grid: BeatGrid, start: number) => {
  const bar = grid.period * 4;
  return grid.anchor - Math.floor((grid.anchor - start + 0.03) / bar) * bar;
};

const trusted = (grid: BeatGrid | null | undefined): grid is BeatGrid => Boolean(grid && grid.confidence >= TRUST);

const launch = (plan: Omit<TransitionPlan, "launchAt" | "launchFrom">): TransitionPlan => {
  const launchFrom = Math.max(0, plan.floor - (plan.steer ? PREROLL_SECONDS * plan.ratio : 0));
  return { ...plan, launchFrom, launchAt: plan.from + (launchFrom - plan.entry) / plan.ratio };
};

/** The plain blend over the last `seconds` of what can be heard. */
export const planCrossfade = (outgoing: Outgoing, incoming: TrackAnalysis | null, seconds: number): TransitionPlan => {
  const end = outgoing.analysis ? Math.min(outgoing.analysis.end + 0.05, outgoing.duration) : outgoing.duration;
  const start = incoming ? Math.max(0, incoming.start - 0.02) : 0;
  const from = Math.max(0, end - seconds);
  return launch({
    kind: "crossfade",
    from,
    to: end,
    entry: start,
    ratio: 1,
    floor: start,
    steer: false,
    pivot: (from + end) / 2,
    beat: 0.5,
  });
};

/**
 * The plan for the outgoing song's ending, for a blend of about `seconds`.
 * `beatMatching` off always answers the plain crossfade.
 */
export const planTransition = (
  outgoing: Outgoing,
  incoming: TrackAnalysis | null,
  seconds: number,
  beatMatching: boolean,
): TransitionPlan => {
  const plain = planCrossfade(outgoing, incoming, seconds);
  const a = outgoing.analysis;
  if (!beatMatching || !a || !incoming) return plain;
  const out = a.outro;
  const into = incoming.intro;
  if (!trusted(out) || !trusted(into)) return plain;

  const beat = out.period;
  const start = Math.max(0, incoming.start - 0.02);
  // The change belongs where the song is still a song: a long ring-out or fade
  // is mostly left out, a cold ending is used to its last beat.
  const end = Math.min(a.end, a.tailStart + seconds / 2);
  const length = Math.max(seconds, beat * 4);

  // A song at 85 and one at 170 share a grid, so octaves do not count as a difference.
  let ratio = into.period / beat;
  while (ratio > Math.SQRT2) ratio /= 2;
  while (ratio < Math.SQRT1_2) ratio *= 2;

  const bar = firstBar(into, start);
  // Two patterns only clash while both are playing: a song that ends without
  // drums, or one that opens without them, blends cleanly as it is.
  const outgoingBeats = out.until >= end - length + beat * 2;
  const incomingBeats = into.from <= start + (length - beat * 2) * ratio;
  if (!outgoingBeats || !incomingBeats) return plain;

  if (Math.abs(ratio - 1) <= MAX_STRETCH) {
    // The incoming song starts from its first sound, placed so that its first
    // bar line falls on one of the outgoing song's.
    const lead = (bar - start) / ratio;
    let pivotBar = barNear(out, end - length + lead);
    while (pivotBar - lead + length > a.end + 0.05) pivotBar -= beat * 4;
    const from = pivotBar - lead;
    if (from > out.from - beat && from > a.start) {
      const to = from + length;
      const middle = barNear(out, (from + to) / 2);
      return launch({
        kind: "beatmatch",
        from,
        to,
        entry: start,
        ratio,
        floor: start,
        steer: true,
        pivot: Math.min(to - beat, Math.max(from + beat, middle)),
        beat,
      });
    }
  }

  // No shared tempo: the incoming song's first bar line lands on the outgoing
  // song's last one, and the old song is gone a beat later.
  const junction = barBefore(out, end - beat);
  const from = junction - beat * 2;
  if (from <= a.start || junction > out.until + beat * 4) return plain;
  return launch({
    kind: "cut",
    from,
    to: junction + beat,
    entry: bar - beat * 2,
    ratio: 1,
    // At most a beat of pick-up before the bar line is heard over the old song.
    floor: Math.max(start, bar - into.period),
    steer: true,
    pivot: junction,
    beat,
  });
};

/** A blend over what is left of a plan whose start has already gone by: a seek into the ending. */
export const planRemaining = (position: number, plan: TransitionPlan): TransitionPlan =>
  launch({
    kind: "crossfade",
    from: position,
    to: plan.to,
    entry: plan.floor,
    ratio: 1,
    floor: plan.floor,
    steer: false,
    pivot: (position + plan.to) / 2,
    beat: 0.5,
  });
