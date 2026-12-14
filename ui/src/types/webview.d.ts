import type { ApiMethodName, ApiParams, ApiResponse, InternalMethods } from "../lib/api/generated/methods";

type ShippedApi = {
  [M in ApiMethodName]: (...args: ApiParams<M>) => Promise<ApiResponse<M>>;
};

/** Dev-only methods, reachable from the page and outside the UI contract. */
type InternalApi = {
  [M in keyof InternalMethods]: (...args: InternalMethods[M]["params"]) => Promise<InternalMethods[M]["response"]>;
};

declare global {
  interface Window {
    pywebview?: { api: ShippedApi & InternalApi };
    /** Injected by the Tauri shell before any page script; its presence is how the transport picks Tauri. */
    __TAURI_INTERNALS__?: unknown;
    pythonEvent?: (action: string, payload?: unknown) => void;
  }
  interface WindowEventMap {
    pywebviewready: CustomEvent;
  }
}

export {};
