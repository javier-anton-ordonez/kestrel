// A line icon is requested by name from the vocabulary, so a name that is not in
// it renders an empty <svg> at runtime instead of failing loudly. Type checking
// already covers the `satisfies` clause of the workspace registry, but a
// `name="..."` on a <LineIcon> is only checked where that component is type
// checked, and an empty icon is invisible in review. The scans read every
// component under `src/`, so the ones outside `src/lib` — App.svelte included —
// are covered too.
//
// The vocabulary is also the *only* allowed source of a functional icon: a raw
// `<svg>` drawn by hand re-introduces the duplicates and off-scale sizes the
// migration removed (KES-61), so the scan fails on any of them. The single
// exemption is the brand logo in App.svelte, which is a mark, not a functional
// icon (fixed 2.6 stroke and white, against the line-icon spec).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { LINE_ICONS } from "./icons.ts";

const SRC = fileURLToPath(new URL("..", import.meta.url));

const ICON_SCALE = [14, 15, 16];

const BRAND_LOGO = /<svg[^>]*class="logo-mark"[\s\S]*?<\/svg>/;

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

test("no component but the renderer draws a functional icon as a raw <svg>", () => {
  assert.deepEqual(rawSvgOffenders(SVELTE_SOURCES), []);
});

test("the scan covers App.svelte and exempts only its brand logo", () => {
  const app = SVELTE_SOURCES.find(({ path }) => path === "/App.svelte");
  assert.ok(app, "App.svelte is not under src/ anymore");
  assert.deepEqual(rawSvgOffenders([app]), []);
  const injected = { path: "/App.svelte", text: `${app.text}<svg width="14"></svg>` };
  assert.deepEqual(rawSvgOffenders([injected]), ["/App.svelte: 1 raw <svg>"]);
});

test("every icon a component asks for sits on the 14-16px scale", () => {
  const offenders: string[] = [];
  for (const { path, text } of SVELTE_SOURCES) {
    for (const tag of tagsNamed(text, "LineIcon")) {
      const asked = tag.match(/size=(?:\{\s*(\d+)\s*\}|"(\d+)")/);
      if (!asked) continue;
      const px = Number(asked[1] ?? asked[2]);
      if (!ICON_SCALE.includes(px)) offenders.push(`${path}: ${px}px`);
    }
  }
  assert.deepEqual(offenders, [], "icon sizes outside 14/15/16px");
});

test("the renderer pins stroke and colour so a migrated icon cannot keep its old ones", () => {
  const renderer = readFileSync(`${SRC}lib/components/LineIcon.svelte`, "utf8");
  assert.match(renderer, /stroke="currentColor"/);
  assert.match(renderer, /stroke-width="1.5"/);
  assert.match(renderer, /fill="none"/);
});

function rawSvgOffenders(sources: { path: string; text: string }[]): string[] {
  return sources.flatMap(({ path, text }) => {
    if (path === "/lib/components/LineIcon.svelte") return [];
    const scanned = path === "/App.svelte" ? text.replace(BRAND_LOGO, "") : text;
    const count = (scanned.match(/<svg[\s>]/g) ?? []).length;
    return count > 0 ? [`${path}: ${count} raw <svg>`] : [];
  });
}

function tagsNamed(text: string, name: string): string[] {
  const tags: string[] = [];
  let from = 0;
  for (;;) {
    const start = text.indexOf(`<${name}`, from);
    if (start === -1) break;
    const after = text[start + name.length + 1];
    if (after !== undefined && !/[\s/>]/.test(after)) {
      from = start + name.length + 1;
      continue;
    }
    let depth = 0;
    let quote = "";
    let i = start + name.length + 1;
    for (; i < text.length; i += 1) {
      const ch = text[i];
      if (quote) {
        if (ch === quote) quote = "";
        continue;
      }
      if (ch === '"' || ch === "'") quote = ch;
      else if (ch === "{" || ch === "[") depth += 1;
      else if (ch === "}" || ch === "]") depth -= 1;
      else if (ch === ">" && depth === 0) break;
    }
    tags.push(text.slice(start, i));
    from = i + 1;
  }
  return tags;
}
