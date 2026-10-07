# ADR-008: Component test harness (`node --test` + `happy-dom`)

- **Status:** Accepted
- **Date:** 2026-10-06
- **Ticket:** KES-31

## Context

`npm test` runs the pure frontend modules under `node --test`. Ahead of KES-5/KES-6,
component wiring was outside every automatic check: `node --test` cannot import a
`.svelte` file. Three review/QA rounds on KES-6 found five defects no test could
see — a `load()` resurrecting the delete dialog with a stale refusal, a refused
DELETE leaving the whole grid unwritable, a dialog closable under its own error,
an `Insert row` button discarding what was typed, and a cell editor closing on a
failed write. Each fix depended on someone reading the component.

A previous attempt with `svelte/compiler` + `svelte/server` rendered on the
server but could not reach the handlers without a DOM, and compiled `.mjs` files
**into `src/`**, which the tester rejected.

## Decision

Add a harness (`src/lib/testing/componentHarness.ts`) that:

- registers a Node module hook (`node:module`'s `registerHooks`) that compiles a
  `.svelte` file in memory with `svelte/compiler` and loads the result as ESM;
- provides a DOM through **`happy-dom`**, installed as a devDependency;
- mounts the compiled component with Svelte 5's client `mount` and exposes a
  reactive props proxy, so a test can drive the component the way a prop change
  and a real event would.

Consequences:

- The test process runs with `--conditions=browser` (added to `npm test`), so
  `import "svelte"` resolves to the client entry and `mount` exists. Under the
  default (node) condition, `svelte` resolves to the server entry whose `mount`
  throws.
- **Nothing is written under `src/`.** The compiler output exists in memory; the
  only `.svelte` read is the source. This is what C1/C5 of KES-31 ask for, and it
  removes the rejection reason from the earlier attempt.
- `happy-dom` is chosen over `jsdom` because it is smaller, faster and
  actively maintained (extra global on the package), and provides the DOM APIs
  Svelte 5 needs. `jsdom` would be heavier without buying accuracy the harness
  uses. Both are DOM-only; neither runs layout or a real display.

The harness is a normal `.ts` module, so `tsc`/`svelte-check` see it. It needs one
ambient declaration (`svelte-internal-client.d.ts`) for `proxy`, because the
Svelte package exports `svelte/internal/client` without type declarations.

## Out of scope / needs manual verification

`happy-dom` is not a browser. The following stay manual:

- Real pointer input (double-click timing, hover, `dblclick` on a cell driven by
  the OS).
- Real focus and caret (`selectRange`), selection painting, and Tab/Shift+Tab
  moving OS focus between cells and into the editor.
- Layout: virtualization depends on `clientHeight`, which is not computed, so
  tests see the overscan rows rather than the viewport rows.
- Any Tauri IPC: the tests fake `window.__TAURI_INTERNALS__.invoke`, i.e. the
  bridge boundary, not the Rust command.
- Scrolling and `ResizeObserver` behaviour.

## Where the pattern is documented

The harness module comment is the reference. The component-test pattern belongs
in `AGENTS.md` (edited by `meta`, not by this ticket) — see the KES-31 report for
the proposed text.