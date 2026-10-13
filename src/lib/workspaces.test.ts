// The workspace registry is the single list of actions the shell offers. It is
// a `.svelte` module script because its entries reference workspace components,
// which `node --test` cannot import (it has no `.svelte` loader), so these
// checks read the source instead of the module. They guard the contract the
// shell depends on: unique, well-formed entries, and consumers that read the
// registry rather than carrying a second list of their own.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { LINE_ICONS } from "./icons.ts";

const SRC = fileURLToPath(new URL(".", import.meta.url));
const read = (name: string) => readFileSync(`${SRC}${name}`, "utf8");

interface RegistryEntry {
  id: string;
  label?: string;
  icon?: string;
  summary?: string;
  plannedIn?: string;
}

const registrySource = read("workspaces.svelte");

/**
 * The checks below read the registry as text, so a reformat that moves the
 * block boundaries would hand them an empty slice and every one of them would
 * pass on nothing. Failing here instead keeps that from being a green run.
 */
function registryBlockOf(source: string): string {
  const start = source.indexOf("export const WORKSPACES");
  const end = source.indexOf("] as const");
  assert.ok(start >= 0 && end > start, "the registry block markers moved in workspaces.svelte");
  return source.slice(start, end);
}

const registryBlock = registryBlockOf(registrySource);

const idMatches = [...registryBlock.matchAll(/\bid:\s*"([^"]+)"/g)];
const entries: RegistryEntry[] = idMatches.map((match, index) => {
  const span = registryBlock.slice(
    match.index,
    idMatches[index + 1]?.index ?? registryBlock.length,
  );
  return {
    id: match[1],
    label: span.match(/\blabel:\s*"([^"]+)"/)?.[1],
    icon: span.match(/\bicon:\s*"([^"]+)"/)?.[1],
    summary: span.match(/\bsummary:\s*"([^"]+)"/)?.[1],
    plannedIn: span.match(/\bplannedIn:\s*"([^"]+)"/)?.[1],
  };
});

const byId = new Map(entries.map((entry) => [entry.id, entry]));

test("the checks below are reading the whole registry, not an empty slice", () => {
  assert.ok(
    entries.length >= 4,
    `the parse recovered ${entries.length} of the registry entries, so every check over it is vacuous`,
  );
});

test("the registry lists the actions the rail is required to offer", () => {
  for (const id of ["data", "sql", "python"]) {
    assert.ok(byId.has(id), `the rail is specified with a "${id}" action`);
  }
});

test("entry ids are unique and url-safe", () => {
  assert.equal(new Set(entries.map((entry) => entry.id)).size, entries.length);
  for (const entry of entries) {
    assert.match(entry.id, /^[a-z][a-z0-9-]*$/);
  }
});

test("every entry carries the metadata its rail button and placeholder render", () => {
  for (const entry of entries) {
    assert.ok(entry.label, `${entry.id} has no label`);
    assert.ok(entry.summary, `${entry.id} has no summary`);
    assert.ok(entry.icon, `${entry.id} has no icon`);
  }
});

test("every entry's icon is in the vocabulary and its size is on screen scale", () => {
  for (const entry of entries) {
    assert.ok(entry.icon! in LINE_ICONS, `${entry.id} asks for an unknown icon`);
  }
  const sizes = [...registrySource.matchAll(/size=\{(\d+)\}/g)].map((match) =>
    Number(match[1]),
  );
  for (const size of sizes) {
    assert.ok(size >= 14 && size <= 16, `icon size ${size}px is outside the 14-16px spec`);
  }
});

test("a placeholder entry names the ticket that ships it", () => {
  for (const entry of entries) {
    if (!entry.plannedIn) continue;
    assert.match(entry.plannedIn, /^KES-\d+$/, `${entry.id} plannedIn is not a ticket id`);
  }
  assert.equal(byId.get("redis")?.plannedIn, undefined);
});

test("the action shown on open is the first entry of the registry", () => {
  assert.match(
    registrySource,
    /DEFAULT_WORKSPACE_ID:\s*WorkspaceId\s*=\s*WORKSPACES\[0\]\.id/,
  );
  assert.ok(byId.has(entries[0].id));
});

test("the rail and the workspace area render the registry instead of a list of their own", () => {
  for (const consumer of ["components/WorkspaceRail.svelte", "components/WorkspaceShell.svelte"]) {
    const text = read(consumer);
    assert.match(
      text,
      /\{#each WORKSPACES as entry \(entry\.id\)\}/,
      `${consumer} does not iterate the registry by id`,
    );
  }
});

test("a visited workspace stays mounted, so its state survives a switch away", () => {
  const text = read("components/WorkspaceShell.svelte");
  assert.match(
    text,
    /\{#if visited\.includes\(entry\.id\)\}/,
    "the shell does not mount by whether a workspace was opened",
  );
  assert.match(
    text,
    /hidden=\{entry\.id !== activeId\}/,
    "inactive workspaces are not hidden but unmounted, which would discard their state",
  );
  assert.doesNotMatch(
    text,
    /\{#if entry\.id === activeId\}/,
    "an inactive workspace is destroyed instead of hidden, discarding its state",
  );
});

test("the rail toggle is rendered on every mode but docked, so no action is unreachable", () => {
  // `railMode` is the pure half and `workspaceShell.test.ts` pins it, but a rule
  // nobody renders is not a guarantee: the button's own condition is markup, and
  // deleting `{#if mode !== "docked"}` would take the only way into a hidden
  // rail with it, leaving every action unreachable on a narrow window with a
  // green suite. The match is on code — a block that opens on the mode and
  // reaches the button's handler — so it cannot be satisfied by prose about it.
  const text = read("components/WorkspaceShell.svelte");
  assert.match(
    text,
    /\{#if mode !== "docked"\}[\s\S]*?onclick=\{\(\) => \(railOpen = !railOpen\)\}[\s\S]*?\{\/if\}/,
    "the toggle is not rendered for the modes where the rail is not docked",
  );
  assert.doesNotMatch(
    text,
    /\{#if mode === "docked"\}[\s\S]*?railOpen/,
    "the toggle is rendered only while the rail is docked, which is the one mode that does not need it",
  );
});

test("the data workspace cycles the order off the request, not off the report it waits for", () => {
  // The grid only reports the order it served after the round-trip, so a cycle
  // built from that report loses every click made before the answer — and the
  // loss is invisible here, in a local SQLite and in `node --test`.
  const text = read("components/workspaces/DataWorkspace.svelte");
  assert.match(
    text,
    /sortRequest = cycleSortRequest\(sortRequest, tableName, column\)/,
    "the tree's order click does not cycle off the pending request",
  );
  assert.doesNotMatch(
    text,
    /nextSort|NO_SORT/,
    "the workspace keeps a second copy of the order cycle, which the grid can disagree with",
  );
});
