// The type scale is only coherent while every size and weight outside the token
// block comes from a token. A literal reintroduced by a later ticket would pass
// build, svelte-check and the whole suite: nothing else in the repo looks at
// typography. These checks make "one place decides the size of each text role"
// a property of the tree rather than a review habit.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const SRC = fileURLToPath(new URL("..", import.meta.url));

function sources(dir: string, accept: (name: string) => boolean): { path: string; text: string }[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = `${dir}/${entry.name}`;
    if (entry.isDirectory()) return sources(path, accept);
    return accept(entry.name) ? [{ path: path.slice(SRC.length + 1), text: readFileSync(path, "utf8") }] : [];
  });
}

const STYLESHEETS = [
  { path: "app.css", text: readFileSync(`${SRC}app.css`, "utf8") },
  ...sources(SRC, (name) => name.endsWith(".svelte")),
];

/** Font declarations whose value is not a token, as `path:line: declaration`. */
function untokenized(): string[] {
  const found: string[] = [];
  for (const { path, text } of STYLESHEETS) {
    text.split("\n").forEach((line, index) => {
      for (const match of line.matchAll(/(font-size|font-weight)\s*:\s*([^;]+)/g)) {
        if (/^\s*var\(--font-/.test(match[2])) continue;
        if (/^\s*--font-/.test(line)) continue;
        if (/^\s*(inherit|initial|unset|revert)\s*$/.test(match[2])) continue;
        found.push(`src/${path}:${index + 1}: ${match[0].trim()}`);
      }
    });
  }
  return found;
}

test("every text size and weight in the app comes from a token", () => {
  assert.deepEqual(untokenized(), []);
});

test("the tokens themselves sit on the scale the ticket fixed", () => {
  const declared = new Map(
    [...STYLESHEETS[0].text.matchAll(/(--font-(?:size|weight)-[a-z]+)\s*:\s*([^;]+);/g)].map(
      (match) => [match[1], match[2].trim()],
    ),
  );

  for (const [token, floor] of [
    ["--font-size-body", 12],
    ["--font-size-title", 12],
  ] as const) {
    const size = Number.parseFloat(declared.get(token) ?? "");
    assert.ok(size >= floor, `${token} is ${declared.get(token)}, below the ${floor}px floor`);
  }

  for (const token of ["--font-weight-regular", "--font-weight-strong"]) {
    const weight = Number.parseInt(declared.get(token) ?? "", 10);
    assert.ok(weight >= 500, `${token} is ${declared.get(token)}, below the 500 weight floor`);
  }
});

test("the regular weight is the one form controls inherit", () => {
  // Buttons and inputs take their typography from the UA stylesheet, so without
  // these two rules every control renders at 400 no matter what the token says.
  const css = STYLESHEETS[0].text;
  assert.match(css, /button\s*\{[^}]*font:\s*inherit/);
  assert.match(css, /input,[\s\S]*?select\s*\{[^}]*font-weight:\s*inherit/);
});
