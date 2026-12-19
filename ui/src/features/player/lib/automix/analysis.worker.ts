/** Runs the track measurement off the page's thread, so a long song never holds up a frame. */

import { analyzeTrack } from "./analysis";

const scope = self as unknown as {
  onmessage: ((event: MessageEvent<Float32Array>) => void) | null;
  postMessage(message: unknown): void;
};

scope.onmessage = (event) => {
  scope.postMessage(analyzeTrack(event.data));
};
