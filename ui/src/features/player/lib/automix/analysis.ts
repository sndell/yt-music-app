/**
 * Where a song's beat falls at its two ends, measured from the whole decoded
 * track. Pure arithmetic with no DOM in it, so it runs in a worker.
 *
 * A transition only touches the first seconds of one song and the last seconds
 * of another, so the beat is fitted there and nowhere else: a grid fitted to
 * the whole track is wrong at the ends of any song whose tempo wanders, and a
 * few milliseconds are what separates one kick from two.
 */

import type { BeatGrid, TrackAnalysis } from "@/lib/api/types";

/** Bumped when the measurement changes, so stored results from an older one are measured again. */
export const ANALYSIS_VERSION = 3;

/** The rate the track is decoded at. A kick and a snare survive it; the cost is a tenth of full rate. */
export const ANALYSIS_RATE = 11025;

const HOP = 64;
const WINDOW = 256;
const BINS = WINDOW / 2;
const FRAMES_PER_SECOND = ANALYSIS_RATE / HOP;
/** A window's energy is timed at its centre. */
const FRAME_OFFSET_SECONDS = WINDOW / 2 / ANALYSIS_RATE;

const LOWEST_BPM = 62;
const HIGHEST_BPM = 190;
/** How much of each end is searched for a beat. */
const REGION_SECONDS = 45;
/** The stretch next to the transition the final fit is taken from. */
const FIT_SECONDS = 22;
/** How far an onset may sit from the grid and still count as that beat. */
const SNAP_FRAMES = 6;
/** Low bins: the kick and the bass, which decide where the beat is. */
const LOW_BINS = 4;
const BANDS = 12;
/**
 * Silence put in front of the track before it is framed. Many songs open on a
 * kick at the very first sample, and an onset is only seen as a rise from the
 * frames before it.
 */
const LEAD_SAMPLES = WINDOW * 8;

interface Features {
  frames: number;
  /** Onset strength with the kick and bass weighted up, which is what the beat is timed from. */
  onset: Float32Array;
  /** The low band's onsets alone. */
  low: Float32Array;
  /** Level per frame, in dB. */
  level: Float32Array;
  /** Log energy in `BANDS` bands per frame, for telling bars apart. */
  bands: Float32Array;
}

const frameTime = (frame: number) => (frame * HOP - LEAD_SAMPLES) / ANALYSIS_RATE + FRAME_OFFSET_SECONDS;
const timeFrame = (seconds: number) => ((seconds - FRAME_OFFSET_SECONDS) * ANALYSIS_RATE + LEAD_SAMPLES) / HOP;

/** In-place radix-2 FFT over split real and imaginary arrays of length `WINDOW`. */
const makeFft = () => {
  const size = WINDOW;
  const cos = new Float32Array(size / 2);
  const sin = new Float32Array(size / 2);
  for (let index = 0; index < size / 2; index += 1) {
    cos[index] = Math.cos((2 * Math.PI * index) / size);
    sin[index] = Math.sin((2 * Math.PI * index) / size);
  }
  const reverse = new Uint16Array(size);
  const bits = Math.log2(size);
  for (let index = 0; index < size; index += 1) {
    let value = 0;
    for (let bit = 0; bit < bits; bit += 1) value |= ((index >> bit) & 1) << (bits - 1 - bit);
    reverse[index] = value;
  }
  return (real: Float32Array, imag: Float32Array) => {
    for (let index = 0; index < size; index += 1) {
      const other = reverse[index];
      if (other > index) {
        const swap = real[index];
        real[index] = real[other];
        real[other] = swap;
      }
    }
    imag.fill(0);
    for (let span = 2; span <= size; span <<= 1) {
      const half = span >> 1;
      const step = size / span;
      for (let start = 0; start < size; start += span) {
        for (let offset = 0; offset < half; offset += 1) {
          const c = cos[offset * step];
          const s = sin[offset * step];
          const a = start + offset;
          const b = a + half;
          const re = real[b] * c + imag[b] * s;
          const im = imag[b] * c - real[b] * s;
          real[b] = real[a] - re;
          imag[b] = imag[a] - im;
          real[a] += re;
          imag[a] += im;
        }
      }
    }
  };
};

/** Subtracts a running mean and keeps what rises above it, so a loud section does not drown a quiet one's beat. */
const whiten = (values: Float32Array, radius: number) => {
  const out = new Float32Array(values.length);
  let sum = 0;
  let count = 0;
  let head = 0;
  let tail = 0;
  for (let index = 0; index < values.length; index += 1) {
    const last = Math.min(values.length - 1, index + radius);
    while (head <= last) {
      sum += values[head];
      head += 1;
      count += 1;
    }
    const first = Math.max(0, index - radius);
    while (tail < first) {
      sum -= values[tail];
      tail += 1;
      count -= 1;
    }
    out[index] = Math.max(0, values[index] - sum / count);
  }
  return out;
};

const extract = (track: Float32Array): Features => {
  const samples = new Float32Array(track.length + LEAD_SAMPLES);
  samples.set(track, LEAD_SAMPLES);
  const frames = Math.max(0, Math.floor((samples.length - WINDOW) / HOP) + 1);
  const onset = new Float32Array(frames);
  const low = new Float32Array(frames);
  const level = new Float32Array(frames);
  const bands = new Float32Array(frames * BANDS);
  const fft = makeFft();
  const hann = new Float32Array(WINDOW);
  for (let index = 0; index < WINDOW; index += 1) hann[index] = 0.5 - 0.5 * Math.cos((2 * Math.PI * index) / WINDOW);
  // Band edges spread evenly in log frequency from the second bin up.
  const bandOf = new Uint8Array(BINS);
  for (let bin = 1; bin < BINS; bin += 1) {
    bandOf[bin] = Math.min(BANDS - 1, Math.floor((Math.log2(bin) / Math.log2(BINS - 1)) * BANDS));
  }
  const real = new Float32Array(WINDOW);
  const imag = new Float32Array(WINDOW);
  // Compared two frames back: neighbouring windows overlap by three quarters,
  // and a difference against the very last one mostly measures that overlap.
  const history = [new Float32Array(BINS), new Float32Array(BINS)];
  const energy = new Float32Array(BANDS);
  for (let frame = 0; frame < frames; frame += 1) {
    const start = frame * HOP;
    let power = 0;
    for (let index = 0; index < WINDOW; index += 1) {
      const sample = samples[start + index];
      power += sample * sample;
      real[index] = sample * hann[index];
    }
    level[frame] = 10 * Math.log10(power / WINDOW + 1e-12);
    fft(real, imag);
    const previous = history[frame & 1];
    let rise = 0;
    let lowRise = 0;
    energy.fill(0);
    for (let bin = 1; bin < BINS; bin += 1) {
      const magnitude = Math.sqrt(real[bin] * real[bin] + imag[bin] * imag[bin]);
      const compressed = Math.log1p(20 * magnitude);
      const change = compressed - previous[bin];
      if (change > 0) {
        rise += change;
        if (bin <= LOW_BINS) lowRise += change;
      }
      previous[bin] = compressed;
      energy[bandOf[bin]] += magnitude * magnitude;
    }
    if (frame >= 2) {
      onset[frame] = rise;
      low[frame] = lowRise;
    }
    for (let band = 0; band < BANDS; band += 1) bands[frame * BANDS + band] = Math.log1p(100 * energy[band]);
  }
  const radius = Math.round(0.35 * FRAMES_PER_SECOND);
  const full = whiten(onset, radius);
  const lows = whiten(low, radius);
  // A hi-hat rises across more bins than a kick does, so on the full band alone
  // the off-beat can outscore the beat. Each is scaled to its own mean first,
  // then the low band counts double.
  const mean = (values: Float32Array) => {
    let sum = 0;
    for (const value of values) sum += value;
    return sum / Math.max(1, values.length) || 1;
  };
  const fullMean = mean(full);
  const lowMean = mean(lows);
  const beat = new Float32Array(frames);
  for (let frame = 0; frame < frames; frame += 1) beat[frame] = full[frame] / fullMean + (2 * lows[frame]) / lowMean;
  return { frames, onset: beat, low: lows, level, bands };
};

const percentile = (values: Float32Array | number[], fraction: number) => {
  if (values.length === 0) return 0;
  const sorted = Float32Array.from(values).sort();
  return sorted[Math.min(sorted.length - 1, Math.max(0, Math.round(fraction * (sorted.length - 1))))];
};

/** The audible span and where the body of the song gives way to its tail. */
const extents = (features: Features) => {
  const { frames, level } = features;
  // A second of smoothing, so one quiet frame between notes is not the end.
  const window = Math.round(FRAMES_PER_SECOND);
  const smooth = new Float32Array(frames);
  let sum = 0;
  for (let index = 0; index < frames; index += 1) {
    sum += Math.pow(10, level[index] / 10);
    if (index >= window) sum -= Math.pow(10, level[index - window] / 10);
    smooth[index] = 10 * Math.log10(Math.max(sum, 0) / Math.min(window, index + 1) + 1e-12);
  }
  const body = percentile(smooth, 0.7);
  let first = 0;
  while (first < frames - 1 && level[first] < body - 40) first += 1;
  let last = frames - 1;
  while (last > first && level[last] < body - 30) last -= 1;
  // `smooth` looks backwards, so the frame it drops under the line at is
  // already a second late; the tail starts where that window began.
  let tail = last;
  while (tail > first && smooth[tail] < body - 9) tail -= 1;
  return { start: frameTime(first), end: frameTime(last), tailStart: Math.min(frameTime(last), frameTime(tail)) };
};

const sampleAt = (values: Float32Array, position: number) => {
  const index = Math.floor(position);
  if (index < 0 || index + 1 >= values.length) return 0;
  const fraction = position - index;
  return values[index] * (1 - fraction) + values[index + 1] * fraction;
};

/**
 * The beat period of a stretch, in frames. The autocorrelation of the onsets is
 * scored at one, two, three and four beats together, so a period only wins when
 * its bars repeat as well, which is what stops a tempo being read at one and a
 * half times or two thirds of itself.
 */
const estimatePeriod = (features: Features, first: number, last: number): number | null => {
  const length = last - first;
  const shortest = Math.floor((60 / HIGHEST_BPM) * FRAMES_PER_SECOND);
  const longest = Math.ceil((60 / LOWEST_BPM) * FRAMES_PER_SECOND);
  if (length < longest * 8) return null;
  const maxLag = longest * 4 + 2;
  const correlate = (signal: Float32Array) => {
    const correlation = new Float32Array(maxLag + 1);
    for (let lag = 0; lag <= maxLag; lag += 1) {
      let total = 0;
      for (let index = first + lag; index < last; index += 1) total += signal[index] * signal[index - lag];
      correlation[lag] = total / Math.max(1, length - lag);
    }
    const zero = correlation[0];
    if (zero > 0) for (let lag = 0; lag <= maxLag; lag += 1) correlation[lag] /= zero;
    return correlation;
  };
  // Even eighth notes repeat every three of themselves as well as every two,
  // so the full band alone can read a tempo at two thirds of itself. The low
  // band has only the kick and the bass in it, and they keep the real beat.
  const full = correlate(features.onset);
  const low = correlate(features.low);
  if (full[0] <= 0) return null;
  const comb = (correlation: Float32Array, lag: number) =>
    sampleAt(correlation, lag) +
    0.8 * sampleAt(correlation, lag * 2) +
    0.5 * sampleAt(correlation, lag * 3) +
    0.6 * sampleAt(correlation, lag * 4);
  let best = -Infinity;
  let period = 0;
  for (let lag = shortest; lag <= longest; lag += 0.25) {
    const bpm = (60 * FRAMES_PER_SECOND) / lag;
    // A wide pull towards the middle of the range, enough to choose an octave
    // when two fit equally and no more.
    const prior = Math.exp(-0.5 * Math.pow(Math.log2(bpm / 118) / 0.75, 2));
    const score = (comb(full, lag) + comb(low, lag)) * (0.4 + 0.6 * prior);
    if (score > best) {
      best = score;
      period = lag;
    }
  }
  return period > 0 ? period : null;
};

interface Fit {
  /** Frames per beat and the frame of beat zero. */
  period: number;
  origin: number;
  jitter: number;
  /** Index of each beat and how strong its onset is; zero when no onset sits there. */
  first: number;
  strengths: Float32Array;
  threshold: number;
}

/** The strongest onset within reach of a grid position, placed between frames by a parabola. */
const snap = (signal: Float32Array, position: number, reach: number) => {
  const centre = Math.round(position);
  let best = -1;
  let at = centre;
  for (let index = Math.max(1, centre - reach); index <= Math.min(signal.length - 2, centre + reach); index += 1) {
    if (signal[index] > best) {
      best = signal[index];
      at = index;
    }
  }
  if (best <= 0) return { position, strength: 0 };
  const before = signal[at - 1];
  const after = signal[at + 1];
  const curve = before - 2 * best + after;
  const shift = curve < 0 ? Math.max(-0.5, Math.min(0.5, (0.5 * (before - after)) / curve)) : 0;
  return { position: at + shift, strength: best };
};

/**
 * Fits a constant-tempo grid to the frames `first..last`, starting from a
 * period estimate. A comb search finds the phase and trims the period; a
 * regression through the onsets that sit on the grid then places both to a
 * fraction of a frame.
 */
const fitGrid = (signal: Float32Array, low: Float32Array, first: number, last: number, estimate: number): Fit | null => {
  // A little blur, so the comb is not thrown by an onset one frame off.
  const blurred = new Float32Array(signal.length);
  for (let index = Math.max(2, first - 8); index < Math.min(signal.length - 2, last + 8); index += 1) {
    blurred[index] =
      0.1 * signal[index - 2] + 0.2 * signal[index - 1] + 0.4 * signal[index] + 0.2 * signal[index + 1] + 0.1 * signal[index + 2];
  }

  let best = -Infinity;
  let period = estimate;
  let origin = first;
  for (let scale = 0.97; scale <= 1.03001; scale += 0.0005) {
    const candidate = estimate * scale;
    const beats = Math.floor((last - first) / candidate);
    if (beats < 8) continue;
    for (let phase = 0; phase < candidate; phase += 1) {
      let total = 0;
      for (let beat = 0, position = first + phase; position < last; beat += 1, position = first + phase + beat * candidate) {
        total += sampleAt(blurred, position);
      }
      const score = total / beats;
      if (score > best) {
        best = score;
        period = candidate;
        origin = first + phase;
      }
    }
  }
  if (best <= 0) return null;

  const regress = (reach: number) => {
    const count = Math.floor((last - origin) / period) + 1;
    const hits: Array<{ beat: number; position: number; strength: number }> = [];
    for (let beat = 0; beat < count; beat += 1) {
      const hit = snap(signal, origin + beat * period, reach);
      hits.push({ beat, position: hit.position, strength: hit.strength });
    }
    const strong = percentile(
      hits.map((hit) => hit.strength).filter((value) => value > 0),
      0.6,
    );
    const threshold = strong * 0.3;
    let sw = 0;
    let sx = 0;
    let sy = 0;
    let sxx = 0;
    let sxy = 0;
    for (const hit of hits) {
      if (hit.strength < threshold) continue;
      // Capped, so three huge hits do not outvote thirty ordinary ones.
      const weight = Math.min(hit.strength, strong * 1.5);
      sw += weight;
      sx += weight * hit.beat;
      sy += weight * hit.position;
      sxx += weight * hit.beat * hit.beat;
      sxy += weight * hit.beat * hit.position;
    }
    const spread = sw * sxx - sx * sx;
    if (sw <= 0 || spread <= 0) return null;
    const slope = (sw * sxy - sx * sy) / spread;
    const intercept = (sy - slope * sx) / sw;
    let residual = 0;
    for (const hit of hits) {
      if (hit.strength < threshold) continue;
      const weight = Math.min(hit.strength, strong * 1.5);
      const miss = hit.position - (intercept + slope * hit.beat);
      residual += weight * miss * miss;
    }
    return { slope, intercept, jitter: Math.sqrt(residual / sw), hits, threshold };
  };

  let fitted = regress(SNAP_FRAMES);
  if (!fitted) return null;
  period = fitted.slope;
  origin = fitted.intercept;
  fitted = regress(SNAP_FRAMES - 2);
  if (!fitted) return null;
  period = fitted.slope;
  origin = fitted.intercept;

  // The comb cannot tell a beat from the off-beat between two of them when a
  // hi-hat is the loudest thing in the mix. The kick can: it sits on the beat.
  let on = 0;
  let off = 0;
  for (let position = origin; position < last; position += period) {
    on += snap(low, position, 3).strength;
    off += snap(low, position + period / 2, 3).strength;
  }
  if (off > on * 1.35) {
    origin += period / 2;
    const shifted = regress(SNAP_FRAMES - 2);
    if (shifted) {
      fitted = shifted;
      period = shifted.slope;
      origin = shifted.intercept;
    }
  }

  // Walk the grid back to its first beat inside the span.
  let firstBeat = 0;
  while (origin + (firstBeat - 1) * period >= first) firstBeat -= 1;
  const count = Math.floor((last - (origin + firstBeat * period)) / period) + 1;
  const strengths = new Float32Array(Math.max(0, count));
  for (let index = 0; index < count; index += 1) {
    strengths[index] = snap(signal, origin + (firstBeat + index) * period, SNAP_FRAMES - 2).strength;
  }
  return {
    period,
    origin,
    jitter: fitted.jitter / FRAMES_PER_SECOND,
    first: firstBeat,
    strengths,
    threshold: fitted.threshold,
  };
};

/**
 * Where in the beat period the onsets of a stretch gather, as frames away from
 * the grid, and how far that gathering stands above the rest of the period.
 */
const phasePeak = (signal: Float32Array, origin: number, period: number, from: number, to: number) => {
  const steps = Math.max(8, Math.round(period));
  const first = Math.ceil((from - origin) / period);
  const last = Math.floor((to - origin) / period) - 1;
  let best = -Infinity;
  let at = 0;
  let total = 0;
  for (let step = 0; step < steps; step += 1) {
    const shift = (step / steps) * period;
    let sum = 0;
    for (let beat = first; beat <= last; beat += 1) {
      const position = origin + beat * period + shift;
      // Three frames wide, so a peak that falls between two steps is still whole.
      sum += sampleAt(signal, position - 1) + sampleAt(signal, position) + sampleAt(signal, position + 1);
    }
    total += sum;
    if (sum > best) {
      best = sum;
      at = step;
    }
  }
  const offset = (at / steps) * period;
  return {
    offset: offset > period / 2 ? offset - period : offset,
    sharpness: total > 0 ? best / (total / steps) : 0,
  };
};

/** Mean band energies over one beat, for comparing a beat with the one before it. */
const beatSpectrum = (features: Features, from: number, to: number, out: Float32Array) => {
  out.fill(0);
  const first = Math.max(0, Math.round(from));
  const last = Math.min(features.frames, Math.round(to));
  if (last <= first) return;
  for (let frame = first; frame < last; frame += 1) {
    for (let band = 0; band < BANDS; band += 1) out[band] += features.bands[frame * BANDS + band];
  }
  for (let band = 0; band < BANDS; band += 1) out[band] /= last - first;
};

/**
 * Which of four beats starts the bar. Harmony and bass change on the bar line
 * far more often than inside it, and the kick is heaviest there, so the phase
 * whose beats differ most from the beat before them is taken as the "one".
 */
const barPhase = (features: Features, period: number, origin: number, beats: number[]) => {
  const scores = [0, 0, 0, 0];
  const counts = [0, 0, 0, 0];
  if (beats.length < 12) return { phase: 0, confidence: 0 };
  const before = new Float32Array(BANDS);
  const here = new Float32Array(BANDS);
  const change: number[] = [];
  const weight: number[] = [];
  for (const beat of beats) {
    const position = origin + beat * period;
    beatSpectrum(features, position - period, position, before);
    beatSpectrum(features, position, position + period, here);
    let difference = 0;
    // The lower two thirds of the bands carry bass and chords; cymbals above
    // them change on every beat and say nothing about the bar.
    for (let band = 0; band < Math.round(BANDS * 0.7); band += 1) difference += Math.abs(here[band] - before[band]);
    change.push(difference);
    weight.push(snap(features.low, position, 3).strength);
  }
  const normalise = (values: number[]) => {
    const mean = values.reduce((sum, value) => sum + value, 0) / values.length;
    const deviation = Math.sqrt(values.reduce((sum, value) => sum + (value - mean) * (value - mean), 0) / values.length) || 1;
    return values.map((value) => (value - mean) / deviation);
  };
  const changes = normalise(change);
  const weights = normalise(weight);
  beats.forEach((beat, index) => {
    const slot = ((beat % 4) + 4) % 4;
    scores[slot] += changes[index] + 0.5 * weights[index];
    counts[slot] += 1;
  });
  const means = scores.map((score, slot) => (counts[slot] ? score / counts[slot] : -Infinity));
  let phase = 0;
  for (let slot = 1; slot < 4; slot += 1) if (means[slot] > means[phase]) phase = slot;
  const rest = means.filter((_, slot) => slot !== phase);
  const margin = means[phase] - Math.max(...rest);
  return { phase, confidence: Math.max(0, Math.min(1, margin / 0.8)) };
};

/**
 * Moves a fitted grid from "where the onset detector peaks" to "where the hit
 * starts", in seconds to add to its beats.
 *
 * The detector's peak depends on the drum: a long, soft kick peaks later after
 * its start than a short, hard one, and two songs lined up on their peaks were
 * measured 15 ms apart at the speakers. So the signal's energy around every
 * beat is stacked into one average hit, at sample resolution, and the grid is
 * moved to that hit's leading edge. Whatever is not on the beat averages away.
 */
const leadingEdge = (samples: Float32Array, period: number, anchor: number, from: number, until: number) => {
  const reach = Math.round(0.06 * ANALYSIS_RATE);
  const profile = new Float64Array(reach * 2 + 1);
  let beats = 0;
  const first = Math.ceil((from - anchor) / period);
  const last = Math.floor((until - anchor) / period);
  for (let beat = first; beat <= last; beat += 1) {
    const centre = Math.round((anchor + beat * period) * ANALYSIS_RATE);
    if (centre - reach < 0 || centre + reach >= samples.length) continue;
    for (let offset = -reach; offset <= reach; offset += 1) {
      const sample = samples[centre + offset];
      profile[offset + reach] += sample * sample;
    }
    beats += 1;
  }
  if (beats < 8) return 0;
  // Two milliseconds of smoothing: enough to see an envelope rather than a waveform.
  const blur = Math.round(0.002 * ANALYSIS_RATE);
  const smooth = new Float64Array(profile.length);
  let sum = 0;
  for (let index = 0; index < profile.length; index += 1) {
    sum += profile[index];
    if (index >= blur) sum -= profile[index - blur];
    smooth[index] = sum / Math.min(blur, index + 1);
  }
  // The hit is the tallest thing near the grid, and it starts where the energy
  // first climbs a third of the way to it from what was there before. Read from
  // the left, so the ripples of a low kick after its start cannot be taken for it.
  const near = Math.round(0.035 * ANALYSIS_RATE);
  let peak = -Infinity;
  for (let index = reach - near; index <= reach + near + Math.round(0.01 * ANALYSIS_RATE); index += 1) {
    peak = Math.max(peak, smooth[index]);
  }
  const before: number[] = [];
  for (let index = blur; index < reach - near; index += 1) before.push(smooth[index]);
  const floor = percentile(before, 0.5);
  if (peak <= floor * 1.5) return 0;
  const line = floor + 0.3 * (peak - floor);
  let edge = reach - near;
  while (edge < reach + near && smooth[edge] < line) edge += 1;
  // The running mean looks backwards, so a crossing is seen half its length late.
  return (edge - blur / 2 - reach) / ANALYSIS_RATE;
};

const clamp01 = (value: number) => Math.max(0, Math.min(1, value));

/**
 * The beat at one end of the track. `intro` reads the opening, otherwise the
 * closing stretch, and the grid is fitted to the part nearest the transition.
 */
const regionGrid = (
  samples: Float32Array,
  features: Features,
  start: number,
  end: number,
  intro: boolean,
  octave: number | null,
): BeatGrid | null => {
  const span = Math.min(REGION_SECONDS, end - start);
  if (span < 12) return null;
  const from = intro ? start : end - span;
  const first = Math.max(2, Math.floor(timeFrame(from)));
  const last = Math.min(features.frames - 2, Math.ceil(timeFrame(from + span)));
  let estimate = estimatePeriod(features, first, last);
  if (!estimate) return null;
  // Both ends are read in the octave the whole track was, so a song is not
  // 85 at one end and 170 at the other.
  if (octave) {
    while (estimate > octave * 1.42) estimate /= 2;
    while (estimate < octave / 1.42) estimate *= 2;
  }
  const wide = fitGrid(features.onset, features.low, first, last, estimate);
  if (!wide) return null;

  // Where the beat is actually audible: six strong beats out of eight.
  const strong = Array.from(wide.strengths, (value) => value >= wide.threshold);
  const present = (index: number) => {
    let hits = 0;
    for (let offset = 0; offset < 8; offset += 1) if (strong[index + offset]) hits += 1;
    return hits >= 6;
  };
  let opening = -1;
  let closing = -1;
  for (let index = 0; index + 8 <= strong.length; index += 1) {
    if (!present(index)) continue;
    if (opening < 0) opening = index;
    closing = index + 7;
  }
  if (opening < 0) return null;
  while (!strong[opening]) opening += 1;
  while (!strong[closing]) closing -= 1;
  const beatFrame = (index: number) => wide.origin + (wide.first + index) * wide.period;

  // The final fit, from the beats that will actually be heard in a blend.
  const fitBeats = Math.round((FIT_SECONDS * FRAMES_PER_SECOND) / wide.period);
  const fitFirst = intro ? opening : Math.max(opening, closing - fitBeats);
  const fitLast = intro ? Math.min(closing, opening + fitBeats) : closing;
  const near =
    fitLast - fitFirst >= 16
      ? fitGrid(
          features.onset,
          features.low,
          Math.max(2, Math.floor(beatFrame(fitFirst) - wide.period / 2)),
          Math.min(features.frames - 2, Math.ceil(beatFrame(fitLast) + wide.period / 2)),
          wide.period,
        )
      : null;
  const fit = near ?? wide;

  let hits = 0;
  let onGrid = 0;
  for (const value of fit.strengths) {
    onGrid += value;
    if (value >= fit.threshold) hits += 1;
  }
  const coverage = fit.strengths.length ? hits / fit.strengths.length : 0;
  const firstFrame = Math.max(0, Math.floor(fit.origin + fit.first * fit.period));
  const lastFrame = Math.min(features.frames, Math.ceil(firstFrame + fit.strengths.length * fit.period));
  let mean = 0;
  for (let frame = firstFrame; frame < lastFrame; frame += 1) mean += features.onset[frame];
  mean /= Math.max(1, lastFrame - firstFrame);
  const salience = mean > 0 ? onGrid / Math.max(1, fit.strengths.length) / mean : 0;

  // A grid can always be laid over onsets that have no pulse. What a real beat
  // does and they do not is stay put: each third of the span, asked on its own
  // where in the period its onsets pile up, has to give the grid's own answer.
  const third = (lastFrame - firstFrame) / 3;
  let worst = 0;
  let sharpness = Infinity;
  for (let part = 0; part < 3; part += 1) {
    const peak = phasePeak(features.onset, fit.origin, fit.period, firstFrame + part * third, firstFrame + (part + 1) * third);
    worst = Math.max(worst, Math.abs(peak.offset));
    sharpness = Math.min(sharpness, peak.sharpness);
  }
  const steadiness = clamp01((3.5 - worst) / 2) * clamp01((sharpness - 1.5) / 0.8);

  const confidence = clamp01((salience - 2) / 3) * clamp01((coverage - 0.45) / 0.3) * steadiness;

  const beats: number[] = [];
  for (let index = 0; index < fit.strengths.length; index += 1) beats.push(fit.first + index);
  const bar = barPhase(features, fit.period, fit.origin, beats);
  // A song nearly always opens on the first beat of a bar, which is a better
  // clue than anything the spectrum says about the bars after it.
  const firstAudible = intro ? Math.round((beatFrame(opening) - fit.origin) / fit.period) : null;
  let downbeat = bar.phase;
  let barConfidence = bar.confidence;
  if (firstAudible !== null) {
    const opens = ((firstAudible % 4) + 4) % 4;
    if (opens === bar.phase) barConfidence = Math.max(barConfidence, 0.75);
    else if (bar.confidence < 0.6) {
      downbeat = opens;
      barConfidence = 0.5;
    }
  }

  const period = fit.period / FRAMES_PER_SECOND;
  // The bar line nearest the transition end of the span.
  const edge = intro ? beatFrame(opening) : beatFrame(closing);
  const edgeBeat = Math.round((edge - fit.origin) / fit.period);
  const shift = (((downbeat - edgeBeat) % 4) + 4) % 4;
  const anchorBeat = intro || shift === 0 ? edgeBeat + shift : edgeBeat + shift - 4;
  const anchor = frameTime(fit.origin + anchorBeat * fit.period);
  const fitFrom = frameTime(fit.origin + fit.first * fit.period);
  const lead = leadingEdge(samples, period, anchor, fitFrom, fitFrom + (fit.strengths.length - 1) * period);
  return {
    period,
    anchor: anchor + lead,
    confidence,
    barConfidence,
    from: frameTime(beatFrame(opening)) + lead,
    until: frameTime(beatFrame(closing)) + lead,
    jitter: fit.jitter,
  };
};

/**
 * A track produced to a click keeps one grid from its first bar to its last,
 * so the bar line found at the opening, where it is easiest to find, holds at
 * the end too. A track that drifts fails the count and keeps its own estimate.
 */
const carryBarLine = (intro: BeatGrid, outro: BeatGrid) => {
  if (Math.abs(intro.period - outro.period) / intro.period > 0.002) return;
  const gap = outro.anchor - intro.anchor;
  const byIntro = gap / intro.period;
  const byOutro = gap / outro.period;
  if (Math.round(byIntro) !== Math.round(byOutro)) return;
  if (Math.abs(byIntro - Math.round(byIntro)) > 0.2) return;
  if (intro.barConfidence <= outro.barConfidence) return;
  const beats = Math.round(byIntro);
  const shift = (((-beats % 4) + 4) % 4);
  // Move to the bar line at or before the old anchor.
  outro.anchor += (shift === 0 ? 0 : shift - 4) * outro.period;
  outro.barConfidence = intro.barConfidence * 0.9;
};

/** Measures a mono track decoded at `ANALYSIS_RATE`. */
export const analyzeTrack = (samples: Float32Array): TrackAnalysis | null => {
  const duration = samples.length / ANALYSIS_RATE;
  if (duration < 20) return null;
  const features = extract(samples);
  const { start, end, tailStart } = extents(features);

  // The whole track's tempo comes from its middle, where the arrangement is
  // full; the ends are where it is thinnest.
  const middle = (start + end) / 2;
  const half = Math.min(60, (end - start) / 2);
  const whole = estimatePeriod(
    features,
    Math.max(2, Math.floor(timeFrame(middle - half))),
    Math.min(features.frames - 2, Math.ceil(timeFrame(middle + half))),
  );

  const intro = regionGrid(samples, features, start, end, true, whole);
  const outro = regionGrid(samples, features, start, end, false, whole);
  if (intro && outro && intro.confidence > 0.3 && outro.confidence > 0.3) carryBarLine(intro, outro);

  return {
    v: ANALYSIS_VERSION,
    duration,
    start,
    end,
    tailStart,
    bpm: whole ? (60 * FRAMES_PER_SECOND) / whole : 0,
    intro,
    outro,
  };
};
