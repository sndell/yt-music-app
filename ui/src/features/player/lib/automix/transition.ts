/**
 * Runs one planned hand-over between the player's two audio elements.
 *
 * Everything is keyed to the outgoing song's own position rather than to a
 * clock: levels, the bass swap and where the incoming song ought to be are all
 * read off where the old one has got to, so a late timer or a stalled buffer
 * moves the whole change together instead of pulling its parts apart.
 *
 * The incoming song is kept on its line the way a DJ keeps a record on the
 * beat: its speed is nudged by how far it has strayed. A media element starts
 * tens of milliseconds after it is told to and reports its position honestly
 * afterwards, so the start only has to be roughly right; the nudging closes
 * the rest while the song is still silent or nearly so.
 */

import type { TransitionPlan } from "./plan";

/** How often the change is steered. An element's position moves in steps about this size anyway. */
const TICK_MS = 16;
/** Speed correction per second of error: ten milliseconds out is a six percent nudge, gone in a fifth of a second. */
const LOCK_GAIN = 6;
/**
 * The most a correction may change the speed. A song that is silent or only
 * just coming in can be moved hard, because nobody can hear it bend; once it
 * carries the mix it is only ever trimmed.
 */
const QUIET_LOCK = 0.08;
const LOUD_LOCK = 0.02;
/** The levels between which the correction goes from its quiet limit to its loud one. */
const QUIET_LEVEL = 0.12;
const LOUD_LEVEL = 0.35;
/** An error this large is not drift but a stall; the song is put back on the line by seeking. */
const RESEEK_SECONDS = 0.18;
/** How much of one song's low end is taken out while the other one has the bass, in dB. */
const BASS_CUT_DB = -26;
const HALF_PI = Math.PI / 2;

/** Start-up cost of a preloaded element, learned from each start so the next one is asked for that much early. */
let startLatency = 0.005;

export interface TransitionSample {
  /** Outgoing and incoming positions, and how far the incoming one is from its line. */
  out: number;
  into: number;
  error: number;
  outRate: number;
  intoRate: number;
  progress: number;
  heard: boolean;
}

export interface TransitionHooks {
  /** Sets one element's share of the mix and its bass cut in dB. */
  mix(element: HTMLAudioElement, level: number, bassDb: number, settle: number): void;
  /** The incoming song is about to be heard: the player moves to it. */
  onHeard(): void;
  /** The outgoing song has been faded out completely. */
  onDone(): void;
  /** The incoming song could not be started. */
  onFailed(): void;
}

export interface Transition {
  plan: TransitionPlan;
  out: HTMLAudioElement;
  into: HTMLAudioElement;
  /** Whether the incoming song has been made audible, which is when the player commits to it. */
  heard(): boolean;
  /** Stops steering and puts both speeds back. Levels are left for the caller, who knows which song stays. */
  cancel(): void;
  /** The steering record, for checking a hand-over after the fact. */
  trace: TransitionSample[];
}

const clamp01 = (value: number) => Math.max(0, Math.min(1, value));
const smooth = (value: number) => value * value * (3 - 2 * value);

export const startTransition = (
  plan: TransitionPlan,
  out: HTMLAudioElement,
  into: HTMLAudioElement,
  hooks: TransitionHooks,
): Transition => {
  const trace: TransitionSample[] = [];
  let running = true;
  let launched = false;
  let moving = false;
  let heard = false;
  let launchedAt = 0;
  let launchedFrom = 0;
  let lastTick = performance.now();

  const target = (position: number) => plan.entry + (position - plan.from) * plan.ratio;

  const stop = () => {
    if (!running) return;
    running = false;
    window.clearInterval(timer);
    out.playbackRate = 1;
    into.playbackRate = 1;
  };

  /** Levels for a point in the change: [outgoing level, outgoing bass, incoming level, incoming bass]. */
  const curves = (position: number, incoming: number): [number, number, number, number] => {
    const progress = clamp01((position - plan.from) / (plan.to - plan.from));
    if (plan.kind === "beatmatch") {
      // Equal power for everything above the bass. Below it the two songs
      // never share: the incoming one arrives without its low end and takes
      // the bass over on a bar line, across one beat.
      const swap = clamp01((position - (plan.pivot - plan.beat / 2)) / plan.beat);
      return [Math.cos(progress * HALF_PI), BASS_CUT_DB * swap, Math.sin(progress * HALF_PI), BASS_CUT_DB * (1 - swap)];
    }
    if (plan.kind === "cut") {
      // The old song loses its bass into the bar line and is gone a beat
      // after it; the new one is simply there, from its own first beat.
      const thin = clamp01((position - plan.from) / (plan.pivot - plan.from));
      const leave = clamp01((position - (plan.pivot - plan.beat)) / (plan.beat * 2));
      const arrive = clamp01((incoming - plan.floor) / 0.04);
      return [Math.cos(leave * HALF_PI), BASS_CUT_DB * thin, Math.sin(arrive * HALF_PI), 0];
    }
    return [Math.cos(progress * HALF_PI), 0, Math.sin(progress * HALF_PI), 0];
  };

  const tick = () => {
    if (!running) return;
    const now = performance.now();
    // A timer slowed down by the browser spreads each step over the gap it left.
    const settle = Math.min(0.25, Math.max(0.012, (now - lastTick) / 2000));
    lastTick = now;
    const position = out.currentTime;

    if (!launched && position < plan.launchAt - startLatency * out.playbackRate) {
      // A cut works on the old song before the new one is started.
      if (position >= plan.from) {
        const [level, bass] = curves(position, plan.launchFrom);
        hooks.mix(out, level, bass, settle);
      }
      return;
    }
    if (!launched) {
      launched = true;
      launchedAt = now;
      // Late to the start (a seek, a slow timer): begin where the line already is.
      const begin = Math.max(plan.launchFrom, target(position));
      launchedFrom = begin;
      try {
        into.currentTime = begin;
      } catch {
        // A position the element cannot take yet; it starts from where it is and is steered.
      }
      into.playbackRate = plan.steer ? plan.ratio : 1;
      hooks.mix(into, 0, plan.kind === "beatmatch" ? BASS_CUT_DB : 0, 0);
      into.play().catch((error: unknown) => {
        if (!running) return;
        if (error instanceof DOMException && error.name === "AbortError") return;
        stop();
        hooks.onFailed();
      });
    }

    const incoming = into.currentTime;
    const error = incoming - target(position);
    if (!moving && !into.paused && incoming > launchedFrom + 0.005 && into.readyState >= 2) {
      moving = true;
      // What the start cost: the time since it was asked for, less what it has played since.
      const cost = (now - launchedAt) / 1000 - (incoming - launchedFrom) / Math.max(0.5, into.playbackRate);
      if (cost > 0 && cost < 0.5) startLatency = startLatency * 0.6 + cost * 0.4;
    }

    const progress = (position - plan.from) / (plan.to - plan.from);
    const [outLevel, outBass, intoLevel, intoBass] = curves(position, incoming);
    // Both songs move from the outgoing tempo to the incoming one together, so
    // each is furthest from its own speed while it is the quieter of the two.
    const shift = plan.kind === "beatmatch" ? smooth(clamp01(progress)) : 0;
    const outRate = plan.kind === "beatmatch" ? Math.pow(plan.ratio, -shift) : 1;
    let intoRate = outRate * (plan.steer ? plan.ratio : 1);
    // A cut has no shared tempo to hold; the incoming song is only placed on
    // the bar line and then left to play at its own speed.
    const locking = plan.steer && moving && (plan.kind === "beatmatch" || position < plan.pivot + plan.beat);
    if (locking) {
      if (Math.abs(error) > RESEEK_SECONDS && !heard) {
        try {
          into.currentTime = target(position) + startLatency * intoRate;
        } catch {
          // Left to the speed correction.
        }
      } else {
        const loud = heard ? clamp01((intoLevel - QUIET_LEVEL) / (LOUD_LEVEL - QUIET_LEVEL)) : 0;
        const reach = QUIET_LOCK + (LOUD_LOCK - QUIET_LOCK) * loud;
        intoRate *= 1 + Math.max(-reach, Math.min(reach, -LOCK_GAIN * error));
      }
    }
    if (out.playbackRate !== outRate) out.playbackRate = outRate;
    if (Math.abs(into.playbackRate - intoRate) > 1e-4) into.playbackRate = intoRate;

    const audible = moving && incoming >= plan.floor && position >= plan.from;
    hooks.mix(out, outLevel, outBass, settle);
    hooks.mix(into, audible ? intoLevel : 0, intoBass, settle);
    if (audible && !heard) {
      heard = true;
      hooks.onHeard();
    }
    if (trace.length < 6000) {
      trace.push({ out: position, into: incoming, error, outRate, intoRate, progress, heard });
    }

    if (position >= plan.to || out.ended) {
      stop();
      if (!heard) {
        // The old song ran out before the new one could be heard: it takes over now.
        heard = true;
        hooks.onHeard();
      }
      hooks.onDone();
    }
  };

  // The first step waits for the timer, so the caller holds the handle before any hook can run.
  const timer = window.setInterval(tick, TICK_MS);

  return { plan, out, into, heard: () => heard, cancel: stop, trace };
};
