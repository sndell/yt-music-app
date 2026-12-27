/**
 * The actions Rust pushes through `window.pythonEvent`. One list so the
 * `events::dispatch` calls and the handlers cannot drift.
 * `desktop/core/tests/contract.rs` compares them.
 */
export const APP_EVENTS = ["play", "pause", "next", "previous", "sessionExpired", "sessionChanged"] as const;

export type AppEvent = (typeof APP_EVENTS)[number];
