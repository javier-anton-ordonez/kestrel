// The context menu and the row shortcuts of the saved-query explorer (KES-75,
// absorbed KES-76). Which actions a right-click offers, what each one reads,
// which key triggers it and the fact that a modifier kills the shortcut are all
// decisions with no DOM, so they live here; the component only draws the menu
// and forwards the events.
import { test } from "node:test";
import assert from "node:assert/strict";

import { contextActions, menuHint, menuLabel, shortcutAction } from "./explorerMenu.ts";

test("a file offers open, rename, delete and the two creations", () => {
  assert.deepEqual(contextActions("query"), [
    "open",
    "rename",
    "delete",
    "separator",
    "newFile",
    "newFolder",
  ]);
});

test("a folder offers rename, delete and the two creations", () => {
  assert.deepEqual(contextActions("folder"), [
    "rename",
    "delete",
    "separator",
    "newFile",
    "newFolder",
  ]);
});

test("every action reads as the panel action it runs", () => {
  const labels: Record<string, string> = {
    open: "Open",
    rename: "Rename",
    delete: "Delete",
    newFile: "New File",
    newFolder: "New Folder",
  };
  for (const target of ["query", "folder"] as const) {
    for (const entry of contextActions(target)) {
      if (entry === "separator") continue;
      assert.equal(menuLabel(entry), labels[entry]);
    }
  }
});

test("the two actions a shortcut reaches carry their hint, the rest carry none", () => {
  assert.equal(menuHint("rename"), "F2");
  assert.equal(menuHint("delete"), "Del");
  assert.equal(menuHint("open"), null);
  assert.equal(menuHint("newFile"), null);
  assert.equal(menuHint("newFolder"), null);
});

test("F2 and Delete are the only bare-key shortcuts", () => {
  const bare = { ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
  assert.equal(shortcutAction({ key: "F2", ...bare }), "rename");
  assert.equal(shortcutAction({ key: "Delete", ...bare }), "delete");
  assert.equal(shortcutAction({ key: "Enter", ...bare }), null);
  assert.equal(shortcutAction({ key: "F2", ...bare, ctrlKey: true }), null);
  assert.equal(shortcutAction({ key: "Delete", ...bare, metaKey: true }), null);
  assert.equal(shortcutAction({ key: "Delete", ...bare, altKey: true }), null);
  assert.equal(shortcutAction({ key: "Delete", ...bare, shiftKey: true }), null);
});
