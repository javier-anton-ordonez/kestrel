import { test } from "node:test";
import assert from "node:assert/strict";
import { PYTHON_HELP, SQL_HELP } from "./editorHelp.ts";

test("the SQL help carries, in order, every control the old inline phrase carried", () => {
  assert.deepEqual(
    SQL_HELP.map((entry) => entry.keys),
    ["Ctrl/⌘+Enter", "Ctrl/⌘+Shift+Enter", "Escape", "Tab"],
    "the phrase's four shortcuts, in the order the phrase stated them",
  );
  const byKeys = new Map(SQL_HELP.map((entry) => [entry.keys, entry.what]));
  assert.equal(byKeys.get("Ctrl/⌘+Enter"), "runs the script");
  assert.equal(byKeys.get("Ctrl/⌘+Shift+Enter"), "runs the statement on this line");
  assert.equal(byKeys.get("Escape"), "leaves insert mode");
  assert.match(byKeys.get("Tab") ?? "", /^indents while inserting/);
  assert.match(byKeys.get("Tab") ?? "", /moves the focus out of the editor in normal mode$/);
});

test("the Python help carries exactly the shortcuts the Python phrase carried", () => {
  assert.deepEqual(
    PYTHON_HELP.map((entry) => entry.keys),
    ["Ctrl/⌘+Enter", "Ctrl/⌘+S", "Tab"],
    "no shortcut the Python editor does not have, none it has missing",
  );
  const byKeys = new Map(PYTHON_HELP.map((entry) => [entry.keys, entry.what]));
  assert.equal(byKeys.get("Ctrl/⌘+Enter"), "runs the script");
  assert.equal(byKeys.get("Ctrl/⌘+S"), "saves it");
  assert.match(byKeys.get("Tab") ?? "", /^indents while inserting/);
});

test("every help entry pairs a shortcut with what it does", () => {
  for (const entry of [...SQL_HELP, ...PYTHON_HELP]) {
    assert.ok(entry.keys.trim().length > 0, "each entry names its keys");
    assert.ok(entry.what.trim().length > 0, "each entry says what the keys do");
  }
});
