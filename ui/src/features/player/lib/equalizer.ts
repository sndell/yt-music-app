/**
 * The player's Web Audio graph: one deck per <audio> element feeding a shared
 * equalizer of ten peaking bands plus bass and treble shelves.
 *
 * Both elements run in one context, so a transition can set each song's level
 * and low end on the audio thread, where a step is a sample and not a frame.
 * The filters sit in Chromium's own render path, so none of this costs an
 * extra decode, a second audio device or added latency. Python only stores
 * the settings; the audio itself never leaves the page.
 */

import { useEffect, useState } from "react";
import { PyBridge } from "@/lib/api";
import type { EqualizerSettings } from "@/lib/api/types";

/** Band centres in Hz, low to high. The stored settings carry one gain each. */
export const EQUALIZER_BANDS = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000] as const;

/** Slider travel, in dB, and the limit Python refuses to store past. */
export const EQUALIZER_GAIN_LIMIT = 12;

/** Octave-spaced bands cross at about -3 dB with this Q, like a graphic EQ. */
const BAND_Q = 1.41;
const BASS_HZ = 150;
const TREBLE_HZ = 6000;
/** Ride the param instead of jumping it, so a drag does not click. */
const RAMP_SECONDS = 0.02;
const SAVE_DELAY_MS = 400;

type Listener = (settings: EqualizerSettings) => void;

const empty = (): EqualizerSettings => ({
  enabled: false,
  preamp: 0,
  bass: 0,
  treble: 0,
  bands: EQUALIZER_BANDS.map(() => 0),
});

const listeners = new Set<Listener>();

let current: EqualizerSettings = empty();
let loadPromise: Promise<void> | null = null;
let saveTimer: number | undefined;

/** Below this a transition takes one song's bass out so two bass lines never play at once. */
const DECK_BASS_HZ = 180;
/** How fast a deck follows a new level: quick enough to track a blend, slow enough not to click. */
const DECK_RAMP_SECONDS = 0.012;

/** A deck: one element's level and low shelf, ahead of the shared equalizer. */
type Deck = { level: GainNode; shelf: BiquadFilterNode };

const decks = new Map<HTMLAudioElement, Deck>();
/** Every element the player has bound, so the first play can capture them all. */
const attached = new Set<HTMLAudioElement>();
/** A mix asked for before the element had a deck, applied when it gets one. */
const waiting = new WeakMap<HTMLAudioElement, { level: number; bassDb: number }>();
let chain: Chain | null = null;

const clampGain = (value: unknown): number => {
  const number = typeof value === "number" && Number.isFinite(value) ? value : 0;
  return Math.max(-EQUALIZER_GAIN_LIMIT, Math.min(EQUALIZER_GAIN_LIMIT, Math.round(number)));
};

/** Stored payload as the module holds it: every band present and in range. */
const normalize = (value: EqualizerSettings | null | undefined): EqualizerSettings => {
  if (!value || typeof value !== "object") return empty();
  const bands = Array.isArray(value.bands) ? value.bands : [];
  return {
    enabled: value.enabled === true,
    preamp: clampGain(value.preamp),
    bass: clampGain(value.bass),
    treble: clampGain(value.treble),
    bands: EQUALIZER_BANDS.map((_, index) => clampGain(bands[index])),
  };
};

const apply = () => {
  if (chain) {
    const nodes = chain;
    const now = nodes.context.currentTime;
    const ramp = (param: AudioParam, value: number) => param.setTargetAtTime(value, now, RAMP_SECONDS);
    // Off leaves every filter flat rather than unwiring the graph, which cannot
    // be undone on a media element and would click while it happened.
    const on = current.enabled;
    ramp(nodes.preamp.gain, on ? Math.pow(10, current.preamp / 20) : 1);
    ramp(nodes.bass.gain, on ? current.bass : 0);
    ramp(nodes.treble.gain, on ? current.treble : 0);
    nodes.bands.forEach((filter, index) => ramp(filter.gain, on ? current.bands[index] ?? 0 : 0));
  }
};

const publish = (next: EqualizerSettings) => {
  current = next;
  apply();
  for (const listener of listeners) listener(next);
};

type Chain = {
  context: AudioContext;
  /** Where every deck is summed before the equalizer. */
  bus: GainNode;
  preamp: GainNode;
  bass: BiquadFilterNode;
  treble: BiquadFilterNode;
  bands: BiquadFilterNode[];
};

/**
 * The graph outlives the module that built it. Capturing a media element
 * cannot be undone or repeated, so a module replaced by a hot update has to
 * adopt the chain and the decks the old one made; capturing again throws and
 * leaves the element playing through nodes nothing can reach.
 */
const CHAIN_KEY = "__ytmusicAudioChain";
const DECK_KEY = "__ytmusicDeck";

const ensureChain = (): Chain => {
  if (chain) return chain;
  const holder = window as unknown as Record<string, Chain | undefined>;
  const adopted = holder[CHAIN_KEY];
  if (adopted) {
    chain = adopted;
    return adopted;
  }
  const ctx = new AudioContext({ latencyHint: "playback" });
  const filter = (type: BiquadFilterType, hz: number, q?: number) => {
    const node = ctx.createBiquadFilter();
    node.type = type;
    node.frequency.value = hz;
    if (q !== undefined) node.Q.value = q;
    return node;
  };
  const bus = ctx.createGain();
  const preamp = ctx.createGain();
  const bass = filter("lowshelf", BASS_HZ);
  const treble = filter("highshelf", TREBLE_HZ);
  const bands = EQUALIZER_BANDS.map((hz) => filter("peaking", hz, BAND_Q));

  let tail: AudioNode = bus;
  for (const node of [preamp, bass, ...bands, treble]) {
    tail.connect(node);
    tail = node;
  }
  tail.connect(ctx.destination);

  chain = { context: ctx, bus, preamp, bass, treble, bands };
  holder[CHAIN_KEY] = chain;
  apply();
  return chain;
};

const buildFor = (source: HTMLAudioElement) => {
  if (decks.has(source)) return;
  const adopted = (source as unknown as Record<string, Deck | undefined>)[DECK_KEY];
  if (adopted) {
    decks.set(source, adopted);
    return;
  }
  const { context, bus } = ensureChain();
  let captured: AudioNode;
  try {
    captured = context.createMediaElementSource(source);
  } catch (error) {
    console.warn("The audio graph could not capture the audio element; playing unprocessed.", error);
    return;
  }
  const shelf = context.createBiquadFilter();
  shelf.type = "lowshelf";
  shelf.frequency.value = DECK_BASS_HZ;
  const level = context.createGain();
  const asked = waiting.get(source);
  if (asked) {
    level.gain.value = asked.level;
    shelf.gain.value = asked.bassDb;
  }
  captured.connect(shelf);
  shelf.connect(level);
  level.connect(bus);

  const deck = { level, shelf };
  (source as unknown as Record<string, Deck>)[DECK_KEY] = deck;
  decks.set(source, deck);
};

/** Whether an element's level is set in the graph. Without a deck its own volume is all there is. */
export const hasDeck = (audio: HTMLAudioElement) => decks.has(audio);

/**
 * Sets one song's share of the mix and how much of its low end is taken out,
 * in dB at or below zero. Answers false when the element has no deck, in which
 * case the caller has only the element's own volume to work with.
 *
 * `settle` is the time the change is spread over; a caller whose timer has
 * been slowed down passes a longer one so the steps between calls stay smooth.
 */
export const mixDeck = (audio: HTMLAudioElement, level: number, bassDb = 0, settle = DECK_RAMP_SECONDS): boolean => {
  const deck = decks.get(audio);
  if (!deck || !chain) {
    waiting.set(audio, { level, bassDb });
    return false;
  }
  const now = chain.context.currentTime;
  if (settle <= 0) {
    deck.level.gain.cancelScheduledValues(now);
    deck.shelf.gain.cancelScheduledValues(now);
    deck.level.gain.setValueAtTime(level, now);
    deck.shelf.gain.setValueAtTime(bassDb, now);
    return true;
  }
  deck.level.gain.setTargetAtTime(level, now, settle);
  deck.shelf.gain.setTargetAtTime(bassDb, now, settle);
  return true;
};

/**
 * Route one audio element through the graph. The player has two elements and
 * both get this. They are captured together on the first `play` of either — a
 * media element can only be captured once, and the capture lasts its life. A
 * play event is a user gesture or a hand-over the player already authorized,
 * so the context comes up running instead of muting the app until something is
 * clicked. Capturing the idle element then as well is what lets a transition
 * start it silent: its deck exists before it makes a sound.
 */
export const attachEqualizer = (audio: HTMLAudioElement) => {
  // The player binds its elements on every render; one listener each is enough.
  if (attached.has(audio)) return;
  attached.add(audio);
  const start = () => {
    for (const element of attached) {
      if (element.isConnected) buildFor(element);
      else attached.delete(element);
    }
    if (chain && chain.context.state !== "running") void chain.context.resume();
  };
  audio.addEventListener("play", start);
  if (!resumeBound) {
    resumeBound = true;
    window.addEventListener("pointerdown", resumeEqualizerContexts, { capture: true });
  }
};

let resumeBound = false;

/** The context can be suspended by the OS after a device change; the next tap brings it back. */
export const resumeEqualizerContexts = () => {
  if (chain && chain.context.state !== "running") void chain.context.resume();
};

/** Read the stored settings once. Safe to call from every mount. */
export const loadEqualizer = (): Promise<void> => {
  if (loadPromise) return loadPromise;
  loadPromise = PyBridge.getEqualizer().then((result) => {
    if (result.success) publish(normalize(result.data));
  });
  return loadPromise;
};

/** Show a change now and write it to disk once the slider settles. */
export const setEqualizer = (next: EqualizerSettings) => {
  publish(normalize(next));
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => {
    void PyBridge.setEqualizer(current);
  }, SAVE_DELAY_MS);
};

/** The settings, live, for the settings page. */
export const useEqualizer = () => {
  const [settings, setSettings] = useState<EqualizerSettings>(current);
  useEffect(() => {
    listeners.add(setSettings);
    void loadEqualizer();
    return () => {
      listeners.delete(setSettings);
    };
  }, []);
  return [settings, setEqualizer] as const;
};

