// A line icon is requested by name from the vocabulary, so a name that is not in
// it renders an empty <svg> at runtime instead of failing loudly. Type checking
// already covers the `satisfies` clause of the workspace registry, but a
// `name="..."` on a <LineIcon> is only checked where that component is type
// checked, and an empty icon is invisible in review. The scan reads every
// component under `src/`, so the ones outside `src/lib` are covered too.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { LINE_ICONS } from "./icons.ts";

const SRC = fileURLToPath(new URL("..", import.meta.url));

function svelteFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = `${dir}/${entry.name}`;
    if (entry.isDirectory()) return svelteFiles(path);
    return entry.name.endsWith(".svelte") ? [path] : [];
  });
}

const SVELTE_SOURCES = svelteFiles(SRC).map((path) => ({
  path: path.slice(SRC.length),
  text: readFileSync(path, "utf8"),
}));

test("every icon draws at least one path, and no path is blank", () => {
  for (const [name, paths] of Object.entries(LINE_ICONS)) {
    assert.ok(paths.length > 0, `${name} has no path data`);
    for (const d of paths) {
      assert.match(d, /^[MmLlHhVvCcSsQqTtAaZz0-9]/, `${name} has malformed path data: ${d}`);
    }
  }
});

test("every icon a component asks for exists in the vocabulary", () => {
  const unknown: string[] = [];
  for (const { path, text } of SVELTE_SOURCES) {
    for (const match of text.matchAll(/<LineIcon\s[^>]*?name="([^"]+)"/g)) {
      if (!(match[1] in LINE_ICONS)) unknown.push(`${path}: ${match[1]}`);
    }
  }
  assert.deepEqual(unknown, [], "LineIcon names outside the vocabulary render nothing");
});

test("the registry only asks for icons the vocabulary defines", () => {
  const registry = readFileSync(`${SRC}lib/workspaces.svelte`, "utf8");
  const unknown = [...registry.matchAll(/\bicon:\s*"([^"]+)"/g)]
    .map((match) => match[1])
    .filter((name) => !(name in LINE_ICONS));
  assert.deepEqual(unknown, []);
});
