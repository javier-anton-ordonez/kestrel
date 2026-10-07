// The palette is the only place a colour is chosen, and WCAG AA is the floor
// every text colour has to clear on every surface it can land on. Nothing else
// in the repo measures that: a token nudged one shade darker passes build,
// svelte-check and the rest of the suite, and only a person looking at the app
// notices. These checks make the floor a property of the tree, and they read
// the real tokens out of `app.css` instead of duplicating them here.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

import {
  CODE_PAIRS,
  COLOR_PAIRS,
  FILL_PAIRS,
  contrastFailures,
  declaredTokens,
  tokenColours,
  undeclaredTokens,
} from "./contrast.ts";

const SRC = fileURLToPath(new URL("..", import.meta.url));
const APP_CSS = readFileSync(`${SRC}app.css`, "utf8");

function sources(dir: string, accept: (name: string) => boolean): { path: string; text: string }[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = `${dir}/${entry.name}`;
    if (entry.isDirectory()) return sources(path, accept);
    return accept(entry.name) ? [{ path: path.slice(SRC.length + 1), text: readFileSync(path, "utf8") }] : [];
  });
}

const STYLESHEETS = [
  { path: "app.css", text: APP_CSS },
  ...sources(SRC, (name) => name.endsWith(".svelte")),
];

test("every text token clears WCAG AA on the surfaces it is used on", () => {
  assert.deepEqual(contrastFailures(tokenColours(APP_CSS), COLOR_PAIRS), []);
});

test("every syntax colour clears WCAG AA on the editor background", () => {
  assert.deepEqual(contrastFailures(tokenColours(APP_CSS), CODE_PAIRS), []);
});

test("every action fill clears WCAG AA under its label", () => {
  assert.deepEqual(contrastFailures(tokenColours(APP_CSS), FILL_PAIRS), []);
});

test("no declaration reads a token the palette does not declare", () => {
  assert.deepEqual(undeclaredTokens(STYLESHEETS, declaredTokens(APP_CSS)), []);
});

test("form controls take their colour from the palette, not the webview default", () => {
  assert.match(
    APP_CSS,
    /input[^}]*?textarea,[^}]*?select,[^}]*?button\s*\{[^}]*color:\s*var\(--text-primary\)/,
  );
});
