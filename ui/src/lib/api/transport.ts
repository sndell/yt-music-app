/**
 * The transport: calling the backend and wrapping the answer.
 *
 * Two backends answer the same method names. The Tauri shell takes one `api`
 * command with the method name and its positional arguments; the pywebview
 * window exposes each method on `window.pywebview.api`.
 *
 * The method list is not here; `generated/bridge.ts` derives it from the
 * declarations in `app/features/music_api.py` and `app/main.py`.
 */

import { invoke } from "@tauri-apps/api/core";
import type { ApiMethodName, ApiParams, ApiResponse } from "./generated/methods";
import type { Result } from "./types";

/** True inside the Tauri shell, whose IPC object is injected before any page script runs. */
export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function errorMessage(err: unknown): string {
  if (typeof err === "string") return err;
  if (err instanceof Error) return err.message;
  return String(err);
}

/**
 * Methods replaced from the page (`window.pywebview.api.<name> = async () => ...`).
 * A stub lets a write path run its real UI code while the account sees nothing,
 * so every call checks here before it reaches Rust. A reload drops them.
 */
const stubs = new Map<string, (...args: unknown[]) => unknown>();

async function callTauri<M extends ApiMethodName>(method: M, args: unknown[]): Promise<Result<ApiResponse<M>>> {
  try {
    log("info", `Calling ${method}`, args);
    const stub = stubs.get(method);
    const result = stub ? ((await stub(...args)) as ApiResponse<M>) : await invoke<ApiResponse<M>>("api", { method, args });
    log("info", `${method} returned`, result);
    return { success: true, data: result };
  } catch (err) {
    const message = errorMessage(err);
    log("error", `${method} failed:`, message);
    return { success: false, error: { code: "CALL_FAILED", message } };
  }
}

const DRAG_CLASS = "pywebview-drag-region";
const DRAG_ATTR = "data-tauri-drag-region";

/**
 * The popout marks its drag surfaces with pywebview's class. Tauri reads its own
 * attribute instead, with the same rule (only the element under the pointer
 * drags, so a button inside a region still clicks), so the class is mirrored
 * onto the attribute as the page renders.
 */
function mirrorDragRegions(): void {
  const mirrored = new WeakSet<Element>();
  const sync = (el: Element) => {
    if (el.classList.contains(DRAG_CLASS)) {
      if (!el.hasAttribute(DRAG_ATTR)) el.setAttribute(DRAG_ATTR, "");
      mirrored.add(el);
    } else if (mirrored.has(el)) {
      el.removeAttribute(DRAG_ATTR);
      mirrored.delete(el);
    }
  };
  const scan = (root: ParentNode) => root.querySelectorAll(`.${DRAG_CLASS}`).forEach(sync);
  new MutationObserver((records) => {
    for (const record of records) {
      if (record.type === "attributes") {
        sync(record.target as Element);
        continue;
      }
      record.addedNodes.forEach((node) => {
        if (!(node instanceof Element)) return;
        sync(node);
        scan(node);
      });
    }
  }).observe(document.documentElement, { subtree: true, childList: true, attributes: true, attributeFilter: ["class"] });
  scan(document);
}

/**
 * Code that still reaches for `window.pywebview.api` (the dev renderer log)
 * gets the same methods routed through the Tauri command. Assigning a method
 * installs a stub, and deleting it restores the real one.
 */
function installPywebviewShim(): void {
  if (window.pywebview) return;
  const api = new Proxy(
    {},
    {
      get: (_target, name) => {
        if (typeof name !== "string") return undefined;
        return stubs.get(name) ?? ((...args: unknown[]) => invoke("api", { method: name, args }));
      },
      set: (_target, name, value) => {
        if (typeof name !== "string" || typeof value !== "function") return false;
        stubs.set(name, value as (...args: unknown[]) => unknown);
        return true;
      },
      deleteProperty: (_target, name) => typeof name === "string" && stubs.delete(name),
    },
  );
  window.pywebview = { api: api as NonNullable<Window["pywebview"]>["api"] };
  window.dispatchEvent(new CustomEvent("pywebviewready"));
}

if (inTauri) {
  installPywebviewShim();
  mirrorDragRegions();
}

/** The shape the transport calls through; internal methods never go through it. */
type ShippedApi = {
  [M in ApiMethodName]: (...args: ApiParams<M>) => Promise<ApiResponse<M>>;
};

const BRIDGE_TIMEOUT_MS = 30_000;
const DEBUG = import.meta.env.DEV;

function log(level: "info" | "warn" | "error", message: string, ...args: unknown[]) {
  if (!DEBUG && level === "info") return;
  console[level](`[PyBridge] ${message}`, ...args);
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function waitForMethod(method: string, timeoutMs = BRIDGE_TIMEOUT_MS): Promise<boolean> {
  const start = Date.now();

  while (Date.now() - start < timeoutMs) {
    if (window.pywebview?.api && typeof window.pywebview.api[method as ApiMethodName] === "function") {
      return true;
    }
    await sleep(50);
  }

  return false;
}

export async function callPython<M extends ApiMethodName>(
  method: M,
  ...args: ApiParams<M>
): Promise<Result<ApiResponse<M>>> {
  if (inTauri) return callTauri(method, args);
  try {
    const ready = await waitForMethod(method);

    if (!ready) {
      log("error", `Method "${method}" not found on Python API (timeout)`);
      return { success: false, error: { code: "METHOD_NOT_FOUND", message: `Method "${method}" not found` } };
    }

    const fn = (window.pywebview!.api as ShippedApi)[method];
    log("info", `Calling ${method}`, args);
    const result = await fn(...args);
    log("info", `${method} returned`, result);

    return { success: true, data: result as ApiResponse<M> };
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    log("error", `${method} failed:`, message);
    return { success: false, error: { code: "CALL_FAILED", message } };
  }
}

/**
 * Paint a cached payload, then replace it when a background fetch finishes.
 *
 * Python marks a cached payload `stale` when it is older than the family's
 * refresh window, so a route change that lands inside that window paints from
 * disk and stops: no second call, no re-render of a feed that has not moved.
 * `force` reads the cache first for something to paint, then fetches anyway.
 */
export async function showCachedThenRefresh<T extends { fromCache?: boolean; stale?: boolean }>(
  load: (forceRefresh: boolean) => Promise<Result<T>>,
  apply: (data: T) => void,
  isCurrent: () => boolean,
  options?: { force?: boolean },
): Promise<Result<T> | null> {
  const first = await load(false);
  if (!isCurrent()) return null;
  if (!first.success) return first;
  apply(first.data);
  if (!first.data.fromCache) return first;
  if (!options?.force && !first.data.stale) return first;

  const fresh = await load(true);
  if (!isCurrent() || !fresh.success) return first;
  apply(fresh.data);
  return fresh;
}
