/**
 * A timed volume ramp, driven by animation frames.
 *
 * Playback level is ramped on the elements themselves rather than through a
 * Web Audio graph: `createMediaElementSource` needs a same-origin or CORS
 * response, and googlevideo sends neither for these streams, so the graph
 * would play silence. `volume` has no such limit, and sixty steps a second is
 * smooth enough that the steps are not audible.
 */

export interface Ramp {
  /** Stops the ramp where it stands; neither callback runs again. */
  cancel(): void;
}

/**
 * Calls `onFrame` with the ramp's progress, ending at exactly 1, then
 * `onComplete`. A length of zero finishes in the same tick, which is how a
 * preloaded next track is handed over with no gap at all.
 */
export const rampVolumes = ({
  lengthMs,
  onFrame,
  onComplete,
  timer = false,
}: {
  lengthMs: number;
  onFrame: (progress: number) => void;
  onComplete: () => void;
  /**
   * Step on a timer instead of animation frames. A hidden or minimized window
   * gets no frames, so a ramp that must finish there (the sleep timer, with the
   * window in the tray) cannot wait for them.
   */
  timer?: boolean;
}): Ramp => {
  let frame = 0;
  let running = true;
  const startedAt = performance.now();

  const step = () => {
    if (!running) return;
    const progress = lengthMs > 0 ? Math.min(1, (performance.now() - startedAt) / lengthMs) : 1;
    onFrame(progress);
    if (progress >= 1) {
      running = false;
      onComplete();
      return;
    }
    schedule();
  };

  const schedule = () => {
    frame = timer ? window.setTimeout(step, 50) : requestAnimationFrame(step);
  };

  if (lengthMs > 0) schedule();
  else step();

  return {
    cancel() {
      running = false;
      if (frame) {
        if (timer) window.clearTimeout(frame);
        else cancelAnimationFrame(frame);
      }
      frame = 0;
    },
  };
};
