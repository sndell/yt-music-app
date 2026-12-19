/**
 * What has been measured of each song, and the one way a song gets measured.
 *
 * The page is the only place a stream can be decoded, and the loopback proxy
 * is what lets it read one: the whole file comes down in about half a second,
 * decodes at a tenth of its sample rate, and is measured in a worker. Python
 * keeps the result, so a song costs this once and a cache read after that.
 */

import { PyBridge } from "@/lib/api";
import type { TrackAnalysis } from "@/lib/api/types";
import { ANALYSIS_RATE, ANALYSIS_VERSION, analyzeTrack } from "./analysis";

/** A file past this is a mix or a podcast; decoding it whole would take hundreds of megabytes. */
const MAX_BYTES = 40_000_000;

/** By video id. Null means it was tried and there is nothing to use, so it is not tried again this session. */
const known = new Map<string, TrackAnalysis | null>();
const inFlight = new Map<string, Promise<TrackAnalysis | null>>();
/** One song at a time: two decodes at once only make both slower. */
let queue: Promise<unknown> = Promise.resolve();

let worker: Worker | null = null;
let workerBroken = false;
let pendingJob: { resolve: (value: TrackAnalysis | null) => void; samples: Float32Array } | null = null;

const measure = (samples: Float32Array): Promise<TrackAnalysis | null> => {
  if (workerBroken) return Promise.resolve(analyzeTrack(samples));
  return new Promise((resolve) => {
    try {
      worker ??= new Worker(new URL("./analysis.worker.ts", import.meta.url), { type: "module" });
    } catch {
      workerBroken = true;
      resolve(analyzeTrack(samples));
      return;
    }
    pendingJob = { resolve, samples };
    worker.onmessage = (event: MessageEvent<TrackAnalysis | null>) => {
      pendingJob = null;
      resolve(event.data);
    };
    worker.onerror = () => {
      // A worker that cannot load is not coming back; the page does the work itself from here on.
      workerBroken = true;
      worker?.terminate();
      worker = null;
      const job = pendingJob;
      pendingJob = null;
      if (job) job.resolve(analyzeTrack(job.samples));
    };
    // A copy goes across, so the fallback above still has the samples.
    worker.postMessage(samples);
  });
};

const decode = async (url: string): Promise<Float32Array | null> => {
  // googlevideo throttles a request with no Range to about playback speed; any Range gets the file at once.
  const response = await fetch(url, { headers: { Range: "bytes=0-" } });
  if (!response.ok) return null;
  if (Number(response.headers.get("Content-Length") ?? 0) > MAX_BYTES) {
    void response.body?.cancel();
    return null;
  }
  const bytes = await response.arrayBuffer();
  if (bytes.byteLength > MAX_BYTES) return null;
  const buffer = await new OfflineAudioContext(1, 1, ANALYSIS_RATE).decodeAudioData(bytes);
  const mono = new Float32Array(buffer.length);
  for (let channel = 0; channel < buffer.numberOfChannels; channel += 1) {
    const data = buffer.getChannelData(channel);
    for (let index = 0; index < mono.length; index += 1) mono[index] += data[index] / buffer.numberOfChannels;
  }
  return mono;
};

const load = async (videoId: string): Promise<TrackAnalysis | null> => {
  const stored = await PyBridge.getTrackAnalysis(videoId);
  if (stored.success && stored.data && stored.data.v === ANALYSIS_VERSION) return stored.data;
  const stream = await PyBridge.getAudioStream(videoId);
  if (!stream.success || !stream.data?.url) return null;
  const samples = await decode(stream.data.url);
  if (!samples) return null;
  const analysis = await measure(samples);
  if (analysis) void PyBridge.storeTrackAnalysis(videoId, analysis);
  return analysis;
};

/** What is known of a song right now: its measurement, null for none, undefined while it is still unread. */
export const analysisFor = (videoId: string | null | undefined): TrackAnalysis | null | undefined =>
  videoId ? known.get(videoId) : null;

/** Measures a song unless it has been already. Safe to call on every queue change. */
export const requestAnalysis = (videoId: string | null | undefined): Promise<TrackAnalysis | null> => {
  if (!videoId) return Promise.resolve(null);
  if (known.has(videoId)) return Promise.resolve(known.get(videoId) ?? null);
  const running = inFlight.get(videoId);
  if (running) return running;
  const job = queue
    .then(() => load(videoId))
    .catch(() => null)
    .then((analysis) => {
      known.set(videoId, analysis);
      inFlight.delete(videoId);
      return analysis;
    });
  queue = job;
  inFlight.set(videoId, job);
  return job;
};
