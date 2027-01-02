// A component-level test harness for `node --test`.
//
// `node --test` cannot import a `.svelte` file, so this module compiles one on
// demand with `svelte/compiler` through a Node module hook and mounts the result
// into a `happy-dom` document. Nothing is written under `src/`: the compiler
// output lives in memory and only the `.svelte` source is read. The test process
// therefore imports the *source* component and exercises its render and its
// event wiring, which is what the pure-module suites cannot reach.
//
// Two runtime facts a caller cannot get from the code:
//
// - The process must run with `--conditions=browser` (see `npm test`), because
//   `import "svelte"` otherwise resolves to the server entry, whose `mount`
//   throws. The browser condition gives the client entry that can mount.
// - `happy-dom` supplies the DOM instead of a browser or a display, so the suite
//   is headless. What it does not implement (layout, real focus, real pointer
//   input) is listed for manual verification in the ticket, not simulated.
import { registerHooks } from "node:module";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { Window } from "happy-dom";
import { compile } from "svelte/compiler";
import type { Component } from "svelte";
import { flushSync, mount, unmount } from "svelte";
import { proxy } from "svelte/internal/client";

let installed = false;

function defineGlobal(global: Record<string, unknown>, key: string, value: unknown): void {
  try {
    global[key] = value;
  } catch {
    Object.defineProperty(global, key, { value, configurable: true, writable: true });
  }
}

function installDom(): Window {
  if (installed && domWindow !== null) return domWindow;
  const win = new Window({ url: "http://localhost/" });
  const global = globalThis as Record<string, unknown>;
  const source = win as unknown as Record<string, unknown>;
  for (const key of Object.getOwnPropertyNames(source)) {
    if (key === "undefined" || key === "localStorage" || key === "sessionStorage") continue;
    if (global[key] !== undefined) continue;
    let value: unknown;
    try {
      value = source[key];
    } catch {
      continue;
    }
    if (value !== undefined) defineGlobal(global, key, value);
  }
  defineGlobal(global, "window", win);
  defineGlobal(global, "document", win.document);
  installed = true;
  domWindow = win;
  return win;
}

let domWindow: Window | null = null;
const window = installDom();

// Vite resolves an extensionless relative import; Node does not, and the compiled
// component keeps the source's own specifiers. The `.ts`/`.js` suffix is added here
// so the component's module graph loads exactly as the bundler loads it.
registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith(".") && !/\.[cm]?[jt]s$|\.svelte$/.test(specifier)) {
      for (const extension of [".ts", ".js", ".svelte"]) {
        try {
          return nextResolve(specifier + extension, context);
        } catch {
          continue;
        }
      }
    }
    return nextResolve(specifier, context);
  },
  load(url, context, nextLoad) {
    if (url.endsWith(".svelte") || url.endsWith(".svelte.js") || url.endsWith(".svelte.ts")) {
      const file = fileURLToPath(url);
      const compiled = compile(readFileSync(file, "utf8"), {
        filename: file,
        generate: "client",
      });
      return { format: "module", source: compiled.js.code, shortCircuit: true };
    }
    return nextLoad(url, context);
  },
});

/** What a fake Tauri command answers: a value, or a thrown error, per command. */
type InvokeHandler = (command: string, args: Record<string, unknown>) => unknown;

/**
 * Stand in for the Tauri IPC bridge, exactly where `@tauri-apps/api/core` looks
 * for it (`window.__TAURI_INTERNALS__.invoke`), so the real `api.ts` wrappers run
 * unmodified and every command of the component is reachable.
 *
 * The event plugin's own global comes with it: `_unlisten` reads
 * `window.__TAURI_EVENT_PLUGIN_INTERNALS__.unregisterListener`, so without that
 * stub unmounting any component that listened throws a rejection after the test
 * that mounted it has ended.
 */
export function setInvoke(handler: InvokeHandler): void {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
    invoke: handler,
    transformCallback: () => 0,
    unregisterCallback: () => {},
  };
  (window as unknown as Record<string, unknown>).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
    unregisterListener: () => {},
  };
}

/** The component's default export behind a `.svelte` URL, resolved on demand. */
export async function loadComponent<P extends object>(
  url: string,
): Promise<Component<P>> {
  const module = (await import(url)) as { default: Component<P> };
  return module.default;
}

export interface MountedComponent<P extends object> {
  /** The element the component was mounted into. */
  readonly target: HTMLElement;
  /** The reactive props object; assign to update the component. */
  readonly props: P;
  unmount(): void;
  /** Flush Svelte's pending effects so the DOM matches the state. */
  flush(): void;
  query<E extends Element = Element>(selector: string): E | null;
  queryAll<E extends Element = Element>(selector: string): E[];
  text(): string;
}

/**
 * Mount a component into an isolated element with a fresh DOM.
 *
 * The props object is a Svelte `proxy`, so a test can assign to it and call
 * `flush()` to drive the component the way a prop change would.
 */
export function mountComponent<P extends object>(
  component: Component<P>,
  props: P,
): MountedComponent<P> {
  const target = document.createElement("div");
  document.body.appendChild(target);
  const reactive = proxy(props);
  const instance = mount(component, { target, props: reactive });
  flushSync();
  return {
    target,
    props: reactive,
    unmount() {
      unmount(instance);
      target.remove();
    },
    flush: flushSync,
    query: (selector) => target.querySelector(selector),
    queryAll<E extends Element = Element>(selector: string): E[] {
      return [...target.querySelectorAll(selector)] as E[];
    },
    text: () => target.textContent ?? "",
  };
}