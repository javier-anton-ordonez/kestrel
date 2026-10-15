// The SchemaTree panel is the only place that explains, in the window, where a
// Redis connection's keys live (KES-50). Both that note and the file header used
// to point at KES-11 as a pending ticket, and nothing failed when KES-11 shipped
// under them. These checks read the source, because the note is markup and the
// header is a comment: neither is reachable from an imported module.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { COMPACT_WIDTH } from "./workspaceShell.ts";

const SRC = fileURLToPath(new URL(".", import.meta.url));
const read = (name: string) => readFileSync(`${SRC}${name}`, "utf8");

const SCHEMA_TREE = "components/SchemaTree.svelte";

/**
 * Components whose KES-11 mention records the ticket that shipped the feature
 * (`RedisWorkspace.svelte:2`, "Redis workspace (KES-11)"), which is true today.
 * This is the whole list: a component that defers to KES-11 is the stale copy
 * the check below exists for, so it has to be fixed rather than added here.
 */
const KES_11_SHIPPED = new Set(["components/workspaces/RedisWorkspace.svelte"]);

/**
 * The Redis branch of the panel: what a user with a Redis connection reads
 * instead of the object tree. Bounded by the `{#if isRedis}` branch that owns it.
 */
function redisBranch(source: string): string {
  const open = source.indexOf("{#if isRedis}");
  const close = source.indexOf("{:else}", open);
  assert.ok(open >= 0 && close > open, "the isRedis branch is not where the copy is read from");
  return source.slice(open, close);
}

test("the Redis note reads as the Redis branch of the panel, not an empty slice", () => {
  const branch = redisBranch(read(SCHEMA_TREE));
  assert.match(branch, /class="panel-note"/);
  assert.match(branch, /workspace Redis/i, "the note does not name the Redis workspace");
});

test("the Redis panel note names no ticket, no future and no rail position", () => {
  const branch = redisBranch(read(SCHEMA_TREE));
  assert.doesNotMatch(branch, /KES-\d+/, "the note still defers to a ticket");
  for (const stale of ["gestiona en", "inferior", "izquierda", "coming in", "llegar", "próxim", "pendiente"]) {
    assert.ok(
      !branch.toLowerCase().includes(stale),
      `the note still says "${stale}": the rail is on the left when docked and behind the topbar toggle under ${COMPACT_WIDTH}px, so it has no single visible position`,
    );
  }
});

test("SchemaTree's own copy stops presenting KES-11 as pending", () => {
  assert.doesNotMatch(
    read(SCHEMA_TREE),
    /KES-\d+/,
    "SchemaTree.svelte still points the reader at a ticket instead of the shipped workspace",
  );
});

test("no .svelte under src/lib presents KES-11 as a pending step", () => {
  const files = readdirSync(SRC, { recursive: true, encoding: "utf8" })
    .filter((name) => name.endsWith(".svelte"))
    .sort();
  assert.ok(files.length >= 20, `the walk found ${files.length} components, so this check is vacuous`);
  const mentions = files.filter((name) => /KES-11/.test(read(name)));
  for (const name of mentions) {
    assert.ok(
      KES_11_SHIPPED.has(name),
      `${name} still names KES-11: if it ships the feature, add it here; if it defers to it, that is the stale copy this check exists for`,
    );
  }
});
