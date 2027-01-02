// What these tests reach and what they cannot: the harness has no layout, no
// real pointer input and no real focus ring, so a keystroke is a dispatched
// event, the caret is the textarea's own selection and every frame measures as
// zero. That is enough to check that the component hands the key to the vim core,
// splices the ghost at the caret and applies the placement it is given. The
// caret's pixel position, the overlay's alignment and the box's real position on
// screen stay manual verification.
//
// The harness injects no stylesheet either — a component's `<style>` never
// reaches the document here — so what the box declares in CSS is checked by
// reading the rule out of the source, and what it does at runtime is checked
// through the DOM the harness does have: the height it caps itself to, the rows
// it renders, the `scrollIntoView` it asks for and the scroll position it keeps.
import { readFileSync } from "node:fs";
import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent, setInvoke } from "../testing/componentHarness.ts";
import type { MountedComponent } from "../testing/componentHarness.ts";
import type { Completion, EditorLanguage, Token } from "../editorLanguage.ts";
import { pythonLanguage, pythonLanguageFor } from "../pythonLanguage.ts";
import { sqlLanguage } from "../sqlLanguage.ts";
import type { SchemaTree } from "../types.ts";
import {
  EDITOR_LINE_HEIGHT,
  POPUP_GAP,
  POPUP_ROW_HEIGHT,
  caretTop,
  popupHeight,
} from "../editorPopup.ts";

interface EditorProps {
  text: string;
  language: EditorLanguage;
  schema: SchemaTree | null;
  running: boolean;
  label: string;
  help: { keys: string; what: string }[];
  onText: (next: string, caret: number) => void;
  onRun: (onlyLine: number | null) => void;
  lsp?: { language: string; uri: string } | null;
}

type Editor = MountedComponent<EditorProps>;

interface DomWindow {
  KeyboardEvent: typeof KeyboardEvent;
  MouseEvent: typeof MouseEvent;
  Event: typeof Event;
}

function tokenize(text: string): Token[] {
  const tokens: Token[] = [];
  for (const match of text.matchAll(/[\p{L}\p{N}_$]+|\s+|./gu)) {
    tokens.push({ kind: "identifier", text: match[0], start: match.index });
  }
  return tokens;
}

function languageOf(offers: Completion[]): EditorLanguage {
  return {
    tokenize,
    completionAt: () => offers,
  };
}

const SELECT: EditorLanguage = languageOf([{ label: "select", kind: "keyword" }]);
const SELECT_OR_SET: EditorLanguage = languageOf([
  { label: "select", kind: "keyword" },
  { label: "set", kind: "keyword" },
]);
const EIGHT: EditorLanguage = languageOf(
  Array.from({ length: 8 }, (_, index) => ({ label: `name${index}`, kind: "column" as const })),
);
const SIXTY: EditorLanguage = languageOf(
  Array.from({ length: 60 }, (_, index) => ({ label: `name${index}`, kind: "column" as const })),
);

const SCHEMA: SchemaTree = {
  database: "shop",
  objects: [
    {
      name: "orders",
      kind: "table",
      columns: [{ name: "id", dataType: "INTEGER", nullable: false, binary: false }],
      primaryKey: ["id"],
      foreignKeys: [],
      indexes: [],
    },
    { name: "customers", kind: "table", columns: [], primaryKey: [], foreignKeys: [], indexes: [] },
    { name: "active_orders", kind: "view", columns: [], primaryKey: [], foreignKeys: [], indexes: [] },
  ],
};

const Editor = await loadComponent<EditorProps>(
  new URL("./CodeEditor.svelte", import.meta.url).href,
);

const HELP: { keys: string; what: string }[] = [
  { keys: "Ctrl/⌘+↵", what: "runs the script" },
  { keys: "Esc", what: "leaves insert mode" },
];

function render(
  text: string,
  language: EditorLanguage = SELECT,
  seen?: string[],
  lsp?: { language: string; uri: string } | null,
  schema: SchemaTree | null = null,
  help: { keys: string; what: string }[] = HELP,
): Editor {
  let editor: Editor | null = null;
  const props: EditorProps = {
    text,
    language,
    schema,
    running: false,
    label: "SQL script",
    help,
    onText: (next) => {
      if (editor !== null) editor.props.text = next;
      seen?.push(next);
    },
    onRun: () => {},
  };
  if (lsp !== undefined) props.lsp = lsp;
  editor = mountComponent<EditorProps>(Editor, props);
  return editor;
}

/**
 * Give the component the time its debounced calls need before they reach the
 * fake bridge, flushing each round so the DOM keeps up with the state.
 */
async function settle(editor: Editor, ready: () => boolean): Promise<void> {
  for (let attempt = 0; attempt < 200 && !ready(); attempt += 1) {
    await new Promise((resolve) => setTimeout(resolve, 5));
    editor.flush();
  }
  assert.ok(ready(), "the editor did not reach the state the test waited for");
}

function inputOf(editor: Editor): HTMLTextAreaElement {
  const input = editor.target.querySelector<HTMLTextAreaElement>("textarea");
  assert.ok(input, "the editor renders a textarea");
  return input;
}

function domWindow(editor: Editor): DomWindow {
  return inputOf(editor).ownerDocument.defaultView as unknown as DomWindow;
}

function press(editor: Editor, key: string, shift = false, code = ""): boolean {
  const input = inputOf(editor);
  const event = new (domWindow(editor).KeyboardEvent)("keydown", {
    key,
    code,
    shiftKey: shift,
    bubbles: true,
    cancelable: true,
  });
  input.dispatchEvent(event);
  editor.flush();
  return event.defaultPrevented;
}

function placeCaret(editor: Editor, at: number): void {
  const input = inputOf(editor);
  const window = domWindow(editor);
  input.focus();
  input.setSelectionRange(at, at);
  input.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
  editor.flush();
}

function type(editor: Editor, next: string): void {
  const input = inputOf(editor);
  input.value = next;
  input.setSelectionRange(next.length, next.length);
  input.dispatchEvent(new (domWindow(editor).Event)("input", { bubbles: true }));
  editor.flush();
}

function badge(editor: Editor): string {
  return editor.target.querySelector(".code-editor__mode")?.textContent ?? "";
}

function popup(editor: Editor): Element | null {
  return editor.target.querySelector(".code-editor__popup");
}

function ghost(editor: Editor): string | null {
  return editor.target.querySelector(".code-token--ghost")?.textContent ?? null;
}

function offerLabels(editor: Editor): string[] {
  return editor
    .queryAll(".code-editor__offer-label")
    .map((element) => element.textContent ?? "");
}

function offerRows(editor: Editor): HTMLElement[] {
  return editor.queryAll<HTMLElement>(".code-editor__offer");
}

function activeOfferLabel(editor: Editor): string {
  return editor.query(".code-editor__offer.is-active .code-editor__offer-label")?.textContent ?? "";
}

/**
 * Record every `scrollIntoView` the DOM answers to, on the prototype that
 * defines it — the one a row reaches by inheritance — so a test can see which
 * row the component asked to bring into view, as its label. The original
 * method goes back on `restore`, which every caller runs in a `finally`: the
 * patch belongs to one test, not to the suite.
 *
 * The rows are compared by label, never as elements: formatting a happy-dom
 * element into an assertion message walks getters that do not terminate, and a
 * failing assertion would hang the suite instead of reporting.
 */
function spyOnScrollIntoView(): {
  calls: { label: string; block: unknown }[];
  restore: () => void;
} {
  let prototype: object | null = Object.getPrototypeOf(document.createElement("div"));
  while (prototype !== null && !Object.prototype.hasOwnProperty.call(prototype, "scrollIntoView")) {
    prototype = Object.getPrototypeOf(prototype);
  }
  assert.ok(prototype !== null, "the DOM answers scrollIntoView");
  const target = prototype as { scrollIntoView?: (options?: unknown) => void };
  const original = target.scrollIntoView;
  const calls: { label: string; block: unknown }[] = [];
  target.scrollIntoView = function (this: Element, options?: unknown) {
    calls.push({
      label: this.querySelector(".code-editor__offer-label")?.textContent ?? "",
      block: (options as { block?: unknown } | undefined)?.block,
    });
  };
  return {
    calls,
    restore: () => {
      target.scrollIntoView = original;
    },
  };
}

/** The shape the event module reads a listener's callback out of. */
type EventCallback = (event: { event: string; id: number; payload: unknown }) => void;

interface TauriInternals {
  __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => void };
  __TAURI_INTERNALS__: { transformCallback: (callback: EventCallback) => number };
}

/** Hands one payload to every listener the component has registered. */
type Emitter = (event: string, payload: unknown) => void;

/**
 * Point the component at a fake bridge: `setInvoke` answers the commands, and
 * the event plugin's own global is what the unlisten path reads, so without it
 * tearing down an editor that listens would throw.
 *
 * `setInvoke` stubs `transformCallback` with a constant id, which is enough to
 * register and unregister a listener but drops the callback itself. This bridge
 * keeps it, along with the event it was registered for, and returns the function
 * that hands a payload to that event's listeners — what the Rust side does when
 * it publishes one.
 */
function installBridge(
  handler: (command: string, args: Record<string, unknown>) => unknown,
): Emitter {
  const callbacks = new Map<number, EventCallback>();
  const registered = new Map<number, string>();
  let nextId = 1;
  setInvoke((command, args) => {
    const answer = handler(command, args);
    const id = args.handler;
    if (command === "plugin:event|listen" && typeof id === "number") {
      registered.set(id, String(args.event));
    }
    return answer;
  });
  const internals = window as unknown as TauriInternals;
  internals.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
  internals.__TAURI_INTERNALS__.transformCallback = (callback) => {
    const id = nextId;
    nextId += 1;
    callbacks.set(id, callback);
    return id;
  };
  return (event, payload) => {
    for (const [id, callback] of callbacks) {
      if (registered.get(id) !== event) continue;
      callback({ event, id, payload });
    }
  };
}

/** One diagnostic shaped the way the language server publishes it. */
function complaint(message: string): unknown {
  return { message, range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } } };
}

function diagnosticLines(editor: Editor): string[] {
  return editor
    .queryAll(".code-editor__diagnostic")
    .map((element) => element.textContent ?? "");
}

function listenCalls(calls: { command: string; args: Record<string, unknown> }[]): number {
  return calls.filter((call) => call.command === "plugin:event|listen").length;
}

test("the editor opens inserting and Escape leaves the mode written in the badge", () => {
  const editor = render("select 1");
  assert.match(badge(editor), /INSERT/);
  assert.equal(press(editor, "Escape"), true);
  assert.match(badge(editor), /NORMAL/);
  editor.unmount();
});

test("x in normal mode deletes the character under the caret", () => {
  const editor = render("select 1");
  placeCaret(editor, 0);
  press(editor, "Escape");
  press(editor, "x");
  assert.equal(inputOf(editor).value, "elect 1");
  assert.equal(editor.props.text, "elect 1");
  editor.unmount();
});

test("a motion moves the caret and leaves the text as it was", () => {
  const editor = render("select one");
  placeCaret(editor, 0);
  press(editor, "Escape");
  assert.equal(press(editor, "w"), true);
  assert.equal(inputOf(editor).value, "select one");
  assert.equal(inputOf(editor).selectionStart, 7);
  editor.unmount();
});

test("a bracket in insert mode writes its pair through the component", () => {
  const editor = render("");
  placeCaret(editor, 0);
  press(editor, "(");
  assert.equal(inputOf(editor).value, "()");
  assert.equal(inputOf(editor).selectionStart, 1);
  editor.unmount();
});

test("Tab in normal mode hands the focus to the next control instead of trapping it", () => {
  const editor = render("select 1");
  placeCaret(editor, 0);
  press(editor, "Escape");
  assert.equal(press(editor, "Tab"), true, "the editor hands the key on");
  const help = editor.target.querySelector(".code-editor__help");
  assert.ok(help !== null, "the status line offers the ? control right below the editor");
  assert.ok(
    document.activeElement === help,
    "focus lands on it: it is the next control in document order",
  );
  editor.unmount();
});

test("Tab skips the controls of a hidden workspace slot, which cannot take the focus", () => {
  const editor = render("select 1");
  const reachable = document.createElement("button");
  const slot = document.createElement("div");
  slot.hidden = true;
  const unreachable = document.createElement("button");
  slot.appendChild(unreachable);
  document.body.append(reachable, slot);
  placeCaret(editor, 0);
  press(editor, "Escape");
  assert.equal(press(editor, "Tab", true), true, "Shift+Tab hands the key on");
  assert.ok(
    document.activeElement === reachable,
    "the wrap past the end of the order lands beyond the hidden slot",
  );
  assert.ok(
    document.activeElement !== unreachable,
    "the control inside the hidden slot never takes the focus",
  );
  slot.remove();
  reachable.remove();
  editor.unmount();
});

test("Tab is left to the browser when no rendered control follows the editor", () => {
  const editor = render("select 1", SELECT, undefined, undefined, null, []);
  const slot = document.createElement("div");
  slot.hidden = true;
  slot.appendChild(document.createElement("button"));
  document.body.appendChild(slot);
  placeCaret(editor, 0);
  press(editor, "Escape");
  assert.equal(press(editor, "Tab"), false, "nothing follows, so the key is not taken");
  assert.ok(
    document.activeElement === inputOf(editor),
    "the focus stays where the browser would leave it",
  );
  slot.remove();
  editor.unmount();
});

test("a document arriving through the prop drops the history of the one before it", () => {
  const seen: string[] = [];
  const editor = render("select 1", SELECT, seen);
  placeCaret(editor, 0);
  press(editor, "Escape");
  press(editor, "x");
  assert.equal(inputOf(editor).value, "elect 1");
  seen.length = 0;

  editor.props.text = "select 2";
  editor.flush();
  assert.equal(inputOf(editor).value, "select 2");
  assert.match(editor.text(), /INSERT/);

  placeCaret(editor, 8);
  press(editor, "Escape");
  assert.equal(press(editor, "u"), true);
  assert.equal(inputOf(editor).value, "select 2");
  assert.deepEqual(seen, []);
  editor.unmount();
});

test("a document arriving through the prop drops the register and a half-typed command", () => {
  const editor = render("select 1", SELECT);
  placeCaret(editor, 0);
  press(editor, "Escape");
  press(editor, "y");
  press(editor, "y");
  press(editor, "d");

  editor.props.text = "select 2";
  editor.flush();
  placeCaret(editor, 8);
  press(editor, "Escape");
  press(editor, "p");
  assert.equal(inputOf(editor).value, "select 2");
  editor.unmount();
});

test("the popup offers completions while inserting and stays closed in normal mode", () => {
  const editor = render("select");
  placeCaret(editor, 4);
  assert.ok(popup(editor), "the popup opens on a word under the caret");
  press(editor, "Escape");
  assert.equal(popup(editor), null);
  editor.unmount();
});

test("the box opens the instant the caret sits on a dot, and nowhere else", () => {
  const helper = render("kestrel.", pythonLanguage);
  placeCaret(helper, 8);
  assert.ok(popup(helper), "the box opens at the dot with no server to ask");
  assert.deepEqual(offerLabels(helper), [
    "mysql",
    "redis",
    "sqlite",
    "connect",
    "config_path",
    "connections",
    "find_connection",
  ]);
  helper.unmount();

  const handle = render("db.", pythonLanguage);
  placeCaret(handle, 3);
  assert.ok(popup(handle), "the box opens at the dot with no server to ask");
  assert.deepEqual(offerLabels(handle), ["close", "query", "execute"]);
  handle.unmount();

  const unknown = render("foo.", pythonLanguage);
  placeCaret(unknown, 4);
  assert.equal(popup(unknown), null, "an unknown receiver has nothing to offer");
  unknown.unmount();

  const space = render("select ", pythonLanguage);
  placeCaret(space, 7);
  assert.equal(popup(space), null, "a space must not open the box");
  space.unmount();
});

test("the box at a Redis db. never offers execute", () => {
  const editor = render("db.", pythonLanguageFor("redis"));
  placeCaret(editor, 3);
  assert.ok(popup(editor), "the box opens at the dot with no server to ask");
  assert.deepEqual(offerLabels(editor), ["close", "query"]);
  editor.unmount();
});

test("the box at a SQL dot offers that table's columns", () => {
  const schema: SchemaTree = {
    database: "shop",
    objects: [
      {
        name: "orders",
        kind: "table",
        columns: [
          { name: "id", dataType: "INTEGER", nullable: false, binary: false },
          { name: "customer", dataType: "TEXT", nullable: true, binary: false },
        ],
        primaryKey: ["id"],
        foreignKeys: [],
        indexes: [],
      },
    ],
  };
  const editor = render("SELECT orders.", sqlLanguage, undefined, undefined, schema);
  placeCaret(editor, 14);
  assert.ok(popup(editor), "the box opens at the dot of a table");
  assert.deepEqual(offerLabels(editor), ["orders.id", "orders.customer"]);
  editor.unmount();
});

test("the SQL box opens the moment the editor is focused with an empty buffer", () => {
  const editor = render("", sqlLanguage, undefined, undefined, SCHEMA);
  assert.equal(popup(editor), null, "nothing opens before the editor holds the focus");
  placeCaret(editor, 0);
  assert.ok(popup(editor), "the box opens on focus with an empty buffer");
  const labels = offerLabels(editor);
  assert.equal(labels[0], "select");
  assert.ok(labels.includes("insert"));
  const window = domWindow(editor);
  inputOf(editor).dispatchEvent(new window.Event("blur"));
  editor.flush();
  assert.equal(popup(editor), null, "leaving the editor closes the box");
  editor.unmount();
});

test("after a table keyword the SQL box opens with only the tables, and Tab writes the table", () => {
  const text = "SELECT * FROM ";
  const editor = render(text, sqlLanguage, undefined, undefined, SCHEMA);
  placeCaret(editor, text.length);
  assert.ok(popup(editor), "the box opens after FROM with no prefix typed");
  assert.deepEqual(offerLabels(editor), ["orders", "customers", "active_orders"]);
  assert.equal(ghost(editor), "orders");
  assert.equal(press(editor, "Tab"), true);
  assert.equal(inputOf(editor).value, "SELECT * FROM orders");
  editor.unmount();
});

test("an ordinary space keeps the box closed in SQL too", () => {
  const text = "SELECT * FROM users WHERE ";
  const editor = render(text, sqlLanguage, undefined, undefined, SCHEMA);
  placeCaret(editor, text.length);
  assert.equal(
    popup(editor),
    null,
    "only a table keyword's space opens the box, never an ordinary one",
  );
  editor.unmount();
});

test("a Python editor keeps its own rule: focusing an empty buffer opens nothing", () => {
  const editor = render("", pythonLanguage);
  placeCaret(editor, 0);
  assert.equal(popup(editor), null, "the focus trigger belongs to SQL alone");
  editor.unmount();
});

test("the box at the dot is drawn before the bridge answers, not after LSP_DELAY", () => {
  const running = { state: "running", server: "pylsp" };
  installBridge((command: string) => {
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") return { status: running, own: [], server: [] };
    return null;
  });
  const editor = render("kestrel.", pythonLanguage, undefined, {
    language: "python",
    uri: "file:///a.py",
  });
  placeCaret(editor, 8);
  assert.ok(popup(editor), "no timer has fired yet and the box is already there");
  assert.ok(offerLabels(editor).includes("connect"));
  editor.unmount();
});

test("the selected suggestion is drawn after the caret as text the editor does not report", () => {
  const seen: string[] = [];
  const editor = render("sel", SELECT, seen);
  placeCaret(editor, 3);
  assert.equal(ghost(editor), "ect");
  assert.equal(inputOf(editor).value, "sel");
  assert.equal(editor.props.text, "sel");
  assert.deepEqual(seen, []);
  editor.unmount();
});

test("the box starts under the caret's own line and is as tall as its rows", () => {
  const editor = render("name", EIGHT);
  placeCaret(editor, 4);
  const box = popup(editor);
  assert.ok(box, "the popup opens on a word under the caret");
  assert.equal(
    (box as HTMLElement).style.top,
    `${caretTop(1, 0) + EDITOR_LINE_HEIGHT + POPUP_GAP}px`,
  );
  assert.equal((box as HTMLElement).style.maxHeight, `${popupHeight(8)}px`);
  editor.unmount();
});

test("the box holds fifty offers behind a window of eight rows", () => {
  const editor = render("name", SIXTY);
  placeCaret(editor, 4);
  const box = popup(editor);
  assert.ok(box, "the popup opens on a word under the caret");
  assert.equal(
    offerLabels(editor).length,
    50,
    "the cap bounds the list, not the rows the reader can reach",
  );
  assert.equal(
    (box as HTMLElement).style.maxHeight,
    `${popupHeight(8)}px`,
    "the window stays eight rows tall whatever the list holds",
  );
  editor.unmount();
});

test("the box scrolls its list instead of growing over the editor", () => {
  const source = readFileSync(new URL("./CodeEditor.svelte", import.meta.url), "utf8");
  const rule = source.match(/\.code-editor__popup\s*\{[^}]*\}/);
  assert.ok(rule, "the popup keeps a rule of its own");
  assert.match(
    rule[0],
    /overflow-y:\s*auto/,
    "what the height leaves out has to be reachable by scrolling",
  );
});

test("the arrows walk the whole list and bring the row they land on into view", () => {
  const editor = render("name", SIXTY);
  placeCaret(editor, 4);
  assert.ok(popup(editor), "the popup opens on a word under the caret");
  const spy = spyOnScrollIntoView();
  try {
    for (let step = 0; step < 9; step += 1) {
      assert.equal(press(editor, "ArrowDown"), true);
    }
    assert.ok(offerRows(editor)[9], "the ninth row is in the list");
    assert.equal(
      activeOfferLabel(editor),
      "name9",
      "the selection leaves the eight rows the window shows",
    );
    assert.equal(
      spy.calls.at(-1)?.label,
      "name9",
      "the row past the window is the one asked to stay in view",
    );
    assert.equal(
      spy.calls.at(-1)?.block,
      "nearest",
      "the ask is nearest: a row already in view is left where it is",
    );

    for (let step = 0; step < 40; step += 1) {
      assert.equal(press(editor, "ArrowDown"), true);
    }
    assert.equal(activeOfferLabel(editor), "name49", "the last offer is reachable");
    assert.equal(spy.calls.at(-1)?.label, "name49", "the last row is brought into view");
    assert.equal(press(editor, "ArrowDown"), true);
    assert.equal(activeOfferLabel(editor), "name0", "the walk still wraps at the end");
  } finally {
    spy.restore();
  }
  editor.unmount();
});

test("the wheel scrolls the list without moving the selection", () => {
  const editor = render("name", SIXTY);
  placeCaret(editor, 4);
  const box = popup(editor) as HTMLElement | null;
  assert.ok(box, "the popup opens on a word under the caret");
  const before = activeOfferLabel(editor);
  const wheel = new (domWindow(editor).Event)("wheel", { bubbles: true, cancelable: true });
  box.dispatchEvent(wheel);
  editor.flush();
  assert.equal(wheel.defaultPrevented, false, "the wheel belongs to the box's own scroll");
  assert.equal(activeOfferLabel(editor), before, "scrolling never moves the selection");
  box.scrollTop = 5 * POPUP_ROW_HEIGHT;
  editor.flush();
  assert.equal(box.scrollTop, 5 * POPUP_ROW_HEIGHT, "the box keeps the scroll the wheel gave it");
  assert.equal(activeOfferLabel(editor), before, "the selection follows the keys alone");
  editor.unmount();
});

test("a row past the window is taken by a click like any other", () => {
  const editor = render("name", SIXTY);
  placeCaret(editor, 4);
  const rows = offerRows(editor);
  assert.equal(rows.length, 50);
  rows[12]?.dispatchEvent(
    new (domWindow(editor).MouseEvent)("mousedown", { bubbles: true, cancelable: true }),
  );
  editor.flush();
  assert.equal(inputOf(editor).value, "name12");
  assert.equal(ghost(editor), null);
  editor.unmount();
});

test("Tab takes the ghost, and the text it wrote is the suggestion in full", () => {
  const seen: string[] = [];
  const editor = render("sel", SELECT, seen);
  placeCaret(editor, 3);
  assert.equal(press(editor, "Tab"), true);
  assert.equal(inputOf(editor).value, "select");
  assert.equal(inputOf(editor).selectionStart, 6);
  assert.equal(ghost(editor), null);
  assert.deepEqual(seen, ["select"]);
  editor.unmount();
});

test("Shift+Tab is never a way into a suggestion: it outdents as it always did", () => {
  const editor = render("\tsel", SELECT);
  placeCaret(editor, 4);
  assert.equal(ghost(editor), "ect");
  assert.equal(press(editor, "Tab", true), true);
  assert.equal(inputOf(editor).value, "sel");
  editor.unmount();
});

test("the engine's face of Shift+Tab is taken and outdents, an exact mirror of Tab", () => {
  const editor = render("\tsel", SELECT);
  placeCaret(editor, 4);
  assert.equal(ghost(editor), "ect");
  assert.equal(
    press(editor, "Unidentified", true, "Tab"),
    true,
    "the keydown is taken so WebKitGTK cannot pull the focus out of the textarea",
  );
  assert.equal(inputOf(editor).value, "sel");
  assert.equal(ghost(editor), "ect", "the ghost is not taken, Shift+Tab is the way out of an indent");
  editor.unmount();
});

test("with no ghost, Tab keeps inserting the indent", () => {
  const editor = render("select ");
  placeCaret(editor, 7);
  assert.equal(ghost(editor), null);
  assert.equal(press(editor, "Tab"), true);
  assert.equal(inputOf(editor).value, "select \t");
  editor.unmount();
});

test("Escape discards the ghost and the box without touching the text", () => {
  const seen: string[] = [];
  const editor = render("sel", SELECT, seen);
  placeCaret(editor, 3);
  assert.equal(ghost(editor), "ect");
  press(editor, "Escape");
  assert.equal(ghost(editor), null);
  assert.equal(popup(editor), null);
  assert.equal(inputOf(editor).value, "sel");
  assert.deepEqual(seen, []);
  editor.unmount();
});

test("a letter moves the ghost along and a broken prefix drops it", () => {
  const editor = render("sel", SELECT);
  placeCaret(editor, 3);
  assert.equal(ghost(editor), "ect");
  type(editor, "sele");
  assert.equal(ghost(editor), "ct");
  type(editor, "sx");
  assert.equal(ghost(editor), null);
  editor.unmount();
});

test("the arrows move the selection and the ghost follows the row they land on", () => {
  const editor = render("se", SELECT_OR_SET);
  placeCaret(editor, 2);
  assert.equal(ghost(editor), "lect");
  assert.equal(press(editor, "ArrowDown"), true);
  assert.equal(ghost(editor), "t");
  assert.equal(press(editor, "ArrowUp"), true);
  assert.equal(ghost(editor), "lect");
  editor.unmount();
});

test("clicking a row of the box accepts that row", () => {
  const editor = render("se", SELECT_OR_SET);
  placeCaret(editor, 2);
  const rows = editor.target.querySelectorAll(".code-editor__offer");
  assert.equal(rows.length, 2);
  const second = rows[1];
  assert.ok(second);
  second.dispatchEvent(
    new (domWindow(editor).MouseEvent)("mousedown", { bubbles: true, cancelable: true }),
  );
  editor.flush();
  assert.equal(inputOf(editor).value, "set");
  assert.equal(ghost(editor), null);
  editor.unmount();
});

test("with no language-server prop the editor never reaches the bridge", () => {
  const commands: string[] = [];
  installBridge((command: string) => {
    commands.push(command);
    return null;
  });
  const editor = render("select");
  placeCaret(editor, 4);
  assert.deepEqual(offerLabels(editor), ["select"]);
  type(editor, "select 1");
  editor.unmount();
  assert.deepEqual(commands, []);
});

test("with a language-server prop the editor opens the document, paints its status and closes it", async () => {
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const running = { state: "running", server: "pyright" };
  installBridge((command: string, args: Record<string, unknown>) => {
    calls.push({ command, args });
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") {
      return { status: running, own: [], server: [] };
    }
    return null;
  });
  const editor = render("select 1", SELECT, undefined, { language: "sql", uri: "file:///q.sql" });
  await settle(editor, () => calls.some((call) => call.command === "lsp_open"));

  const open = calls.find((call) => call.command === "lsp_open");
  assert.deepEqual(open?.args, { language: "sql", uri: "file:///q.sql", text: "select 1" });
  const events = calls
    .filter((call) => call.command === "plugin:event|listen")
    .map((call) => call.args.event);
  assert.deepEqual(events, ["lsp://status", "lsp://diagnostics"]);
  assert.equal(editor.target.querySelector(".code-editor__lsp")?.textContent, "LSP: pyright");
  assert.equal(
    editor.target.querySelector(".code-editor__lsp")?.getAttribute("title"),
    null,
    "a line with nothing hidden carries no tooltip",
  );

  editor.unmount();
  await settle(editor, () => calls.some((call) => call.command === "lsp_stop"));
  const closed = calls.findIndex((call) => call.command === "lsp_close");
  const stopped = calls.findIndex((call) => call.command === "lsp_stop");
  assert.ok(closed !== -1, "the document is closed on unmount");
  assert.ok(stopped !== -1, "the server is ended on unmount");
  assert.ok(closed < stopped, "the document closes before the server ends");
});

test("another document arriving through the prop closes the one the server was holding", async () => {
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const running = { state: "running", server: "pyright" };
  installBridge((command: string, args: Record<string, unknown>) => {
    calls.push({ command, args });
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") {
      return { status: running, own: [], server: [] };
    }
    return null;
  });
  const editor = render("select 1", SELECT, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  });
  await settle(editor, () => calls.some((call) => call.command === "lsp_open"));

  editor.props.lsp = { language: "sql", uri: "kestrel://sql/b.sql" };
  editor.flush();
  await settle(
    editor,
    () =>
      calls.some(
        (call) => call.command === "lsp_close" && call.args.uri === "kestrel://sql/a.sql",
      ) &&
      calls.some(
        (call) => call.command === "lsp_open" && call.args.uri === "kestrel://sql/b.sql",
      ),
  );

  const closed = calls.filter((call) => call.command === "lsp_close").map((call) => call.args.uri);
  assert.deepEqual(closed, ["kestrel://sql/a.sql"]);

  editor.unmount();
  await settle(editor, () => calls.some((call) => call.command === "lsp_stop"));
  const afterUnmount = calls
    .filter((call) => call.command === "lsp_close")
    .map((call) => call.args.uri);
  assert.deepEqual(afterUnmount, ["kestrel://sql/a.sql", "kestrel://sql/b.sql"]);
});

test("the diagnostics painted are the ones of the document on screen", async () => {
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const running = { state: "running", server: "pyright" };
  const emit = installBridge((command: string, args: Record<string, unknown>) => {
    calls.push({ command, args });
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") {
      return { status: running, own: [], server: [] };
    }
    return null;
  });
  const editor = render("select 1", SELECT, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  });
  await settle(editor, () => listenCalls(calls) === 2);

  emit("lsp://diagnostics", {
    language: "sql",
    uri: "kestrel://sql/b.sql",
    diagnostics: [complaint("of another document")],
  });
  editor.flush();
  assert.deepEqual(diagnosticLines(editor), []);

  editor.props.lsp = { language: "sql", uri: "kestrel://sql/b.sql" };
  editor.flush();
  emit("lsp://diagnostics", {
    language: "sql",
    uri: "kestrel://sql/b.sql",
    diagnostics: [complaint("nothing to select")],
  });
  editor.flush();
  assert.deepEqual(diagnosticLines(editor), ["Line 1: nothing to select"]);

  emit("lsp://diagnostics", {
    language: "sql",
    uri: "kestrel://sql/a.sql",
    diagnostics: [complaint("of the document before")],
  });
  editor.flush();
  assert.deepEqual(diagnosticLines(editor), ["Line 1: nothing to select"]);

  editor.unmount();
  await settle(editor, () => calls.some((call) => call.command === "lsp_stop"));
});

test("another document arriving through the prop drops the diagnostics of the one before", async () => {
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const running = { state: "running", server: "pyright" };
  const emit = installBridge((command: string, args: Record<string, unknown>) => {
    calls.push({ command, args });
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") {
      return { status: running, own: [], server: [] };
    }
    return null;
  });
  const editor = render("select 1", SELECT, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  });
  await settle(editor, () => calls.some((call) => call.command === "lsp_open"));

  emit("lsp://diagnostics", {
    language: "sql",
    uri: "kestrel://sql/a.sql",
    diagnostics: [complaint("nothing to select")],
  });
  editor.flush();
  assert.deepEqual(diagnosticLines(editor), ["Line 1: nothing to select"]);

  editor.props.lsp = { language: "sql", uri: "kestrel://sql/b.sql" };
  editor.flush();
  assert.deepEqual(
    diagnosticLines(editor),
    [],
    "the new document does not inherit the previous diagnostics",
  );

  emit("lsp://diagnostics", {
    language: "sql",
    uri: "kestrel://sql/b.sql",
    diagnostics: [complaint("column does not exist")],
  });
  editor.flush();
  assert.deepEqual(diagnosticLines(editor), ["Line 1: column does not exist"]);

  editor.unmount();
  await settle(editor, () => calls.some((call) => call.command === "lsp_stop"));
});

test("the offers of the document left behind never paint over the next one", async () => {
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const running = { state: "running", server: "sqls" };
  let answerOfDocumentB: (reply: unknown) => void = () => {};
  const pendingB = new Promise((resolve) => {
    answerOfDocumentB = resolve;
  });
  installBridge((command: string, args: Record<string, unknown>) => {
    calls.push({ command, args });
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") {
      if (args.uri === "kestrel://sql/b.sql") return pendingB;
      return {
        status: running,
        own: [],
        server: [{ label: "order_items", kind: 6 }],
      };
    }
    return null;
  });
  const editor = render("ord", SELECT, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  });
  placeCaret(editor, 3);
  await settle(editor, () => offerLabels(editor).includes("order_items"));

  editor.props.lsp = { language: "sql", uri: "kestrel://sql/b.sql" };
  editor.flush();
  assert.equal(
    offerLabels(editor).includes("order_items"),
    false,
    "while the new document has not answered, the old one's offers are not on screen",
  );

  answerOfDocumentB({
    status: running,
    own: [],
    server: [{ label: "billing_items", kind: 6 }],
  });
  await settle(editor, () => offerLabels(editor).includes("billing_items"));
  assert.deepEqual(offerLabels(editor), ["billing_items"]);

  editor.unmount();
  await settle(editor, () => calls.some((call) => call.command === "lsp_stop"));
});

test("a change of language ends the server of the language left behind", async () => {
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  const running = { state: "running", server: "pyright" };
  installBridge((command: string, args: Record<string, unknown>) => {
    calls.push({ command, args });
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") {
      return { status: running, own: [], server: [] };
    }
    return null;
  });
  const editor = render("select 1", SELECT, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  });
  await settle(editor, () => calls.some((call) => call.command === "lsp_open"));
  assert.equal(
    calls.some((call) => call.command === "lsp_stop"),
    false,
    "opening a document does not stop any session",
  );

  editor.props.lsp = { language: "python", uri: "kestrel://python/a.py" };
  editor.flush();
  await settle(editor, () =>
    calls.some((call) => call.command === "lsp_stop" && call.args.language === "sql"),
  );

  const closed = calls.findIndex((call) => call.command === "lsp_close");
  const stopped = calls.findIndex((call) => call.command === "lsp_stop");
  assert.equal(
    calls[closed]?.args.uri,
    "kestrel://sql/a.sql",
    "the old document is closed before its server is stopped",
  );
  assert.ok(closed < stopped, "the close comes before the stop");
  assert.equal(
    calls[stopped]?.args.language,
    "sql",
    "the language left behind is the one stopped",
  );
  assert.equal(
    calls.filter((call) => call.command === "lsp_stop").length,
    1,
    "only the language left behind is stopped",
  );

  editor.unmount();
  await settle(editor, () =>
    calls.some((call) => call.command === "lsp_stop" && call.args.language === "python"),
  );
});

test("while the LSP is alive the popup paints only what the server offers", async () => {
  const commands: string[] = [];
  const running = { state: "running", server: "sqls" };
  installBridge((command: string) => {
    commands.push(command);
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") {
      return {
        status: running,
        own: [{ label: "orders", kind: 6 }],
        server: [{ label: "order_items", kind: 6 }],
      };
    }
    return null;
  });
  const editor = render("ord", SELECT, undefined, { language: "sql", uri: "file:///q.sql" });
  placeCaret(editor, 3);
  await settle(editor, () => offerLabels(editor)[0] === "order_items");
  assert.deepEqual(
    offerLabels(editor),
    ["order_items"],
    "the server decides what is offered: no fusion with Kestrel's own list",
  );
  editor.unmount();
  await settle(editor, () => commands.includes("lsp_stop"));
});

test("the LSP's offers carry the ghost, and Tab takes it into the buffer", async () => {
  const commands: { command: string; args: Record<string, unknown> }[] = [];
  const running = { state: "running", server: "sqls" };
  installBridge((command: string, args: Record<string, unknown>) => {
    commands.push({ command, args });
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") {
      return {
        status: running,
        own: [{ label: "zz_own", kind: 6 }],
        server: [
          { label: "users", kind: 7, detail: "table" },
          { label: "user_id", kind: 5, detail: 'column from "users"' },
        ],
      };
    }
    return null;
  });
  const text = "SELECT * FROM ";
  const editor = render(text, sqlLanguage, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  }, SCHEMA);
  placeCaret(editor, text.length);
  await settle(editor, () => offerLabels(editor).includes("user_id"));
  assert.deepEqual(offerLabels(editor), ["users", "user_id"]);
  assert.equal(ghost(editor), "users");
  assert.equal(press(editor, "Tab"), true);
  assert.equal(inputOf(editor).value, "SELECT * FROM users");
  assert.equal(ghost(editor), null);
  editor.unmount();
  await settle(editor, () => commands.some((call) => call.command === "lsp_stop"));
});

test("Enter takes the row the arrows landed on, and Escape closes the box untouched", async () => {
  const commands: { command: string; args: Record<string, unknown> }[] = [];
  const running = { state: "running", server: "sqls" };
  installBridge((command: string, args: Record<string, unknown>) => {
    commands.push({ command, args });
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") {
      return {
        status: running,
        own: [],
        server: [
          { label: "users", kind: 7, detail: "table" },
          { label: "user_id", kind: 5, detail: 'column from "users"' },
        ],
      };
    }
    return null;
  });
  const text = "SELECT * FROM ";
  const editor = render(text, sqlLanguage, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  }, SCHEMA);
  placeCaret(editor, text.length);
  await settle(editor, () => offerLabels(editor).includes("user_id"));
  assert.equal(press(editor, "ArrowDown"), true);
  assert.equal(press(editor, "Enter"), true);
  assert.equal(inputOf(editor).value, "SELECT * FROM user_id");
  assert.equal(press(editor, "Escape"), true);
  assert.equal(popup(editor), null, "Escape closes the box without touching the text");
  assert.equal(inputOf(editor).value, "SELECT * FROM user_id");
  editor.unmount();
  await settle(editor, () => commands.some((call) => call.command === "lsp_stop"));
});

test("with the server gone the popup falls back to the language's own module", async () => {
  const commands: { command: string; args: Record<string, unknown> }[] = [];
  const gone = { state: "gone", server: "sqls", reason: "db worker: connection refused" };
  installBridge((command: string, args: Record<string, unknown>) => {
    commands.push({ command, args });
    if (command === "lsp_open") return gone;
    if (command === "lsp_completion") return { status: gone, own: [], server: [] };
    return null;
  });
  const text = "SELECT * FROM ";
  const editor = render(text, sqlLanguage, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  }, SCHEMA);
  placeCaret(editor, text.length);
  await settle(editor, () =>
    commands.some((call) => call.command === "lsp_completion") &&
    editor.target.querySelector(".code-editor__lsp")?.textContent?.startsWith("LSP: server gone") ===
      true,
  );
  assert.deepEqual(offerLabels(editor), ["orders", "customers", "active_orders"]);
  assert.equal(ghost(editor), "orders");
  assert.equal(press(editor, "Tab"), true);
  assert.equal(inputOf(editor).value, "SELECT * FROM orders");
  editor.unmount();
  await settle(editor, () => commands.some((call) => call.command === "lsp_stop"));
});

const REFUSED =
  'textDocument/completion was refused by the language server (code 0): failed parse table info, unknown node type *ast.FunctionLiteral, value "LIMIT(1000)" in "users, LIMIT(1000)"';

test("the status line splits into zones and keeps the raw LSP note behind a tooltip", async () => {
  const commands: { command: string; args: Record<string, unknown> }[] = [];
  const gone = { state: "gone", server: "sqls", reason: REFUSED };
  installBridge((command: string, args: Record<string, unknown>) => {
    commands.push({ command, args });
    if (command === "lsp_open") return gone;
    if (command === "lsp_completion") return { status: gone, own: [], server: [] };
    return null;
  });
  const editor = render("SELECT 1", SELECT, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  });
  await settle(editor, () => commands.some((call) => call.command === "lsp_open"));

  const line = editor.target.querySelector(".code-editor__hint");
  assert.ok(line, "the status line is there");
  const mode = line.querySelector(".code-editor__mode");
  const lsp = line.querySelector(".code-editor__lsp");
  assert.ok(mode && lsp, "mode and LSP are the two sibling zones");
  assert.equal(line.querySelector(".code-editor__keys"), null, "no shortcut zone renders");
  assert.equal(
    (lsp.textContent ?? "").includes("LIMIT(1000)"),
    false,
    "the bar never prints the whole dump",
  );
  assert.equal(lsp.getAttribute("title"), `LSP: server gone — ${REFUSED}`);
  editor.unmount();
  await settle(editor, () => commands.some((call) => call.command === "lsp_stop"));
});

test("the status line keeps one line per zone, ellipsized instead of wrapped", () => {
  const source = readFileSync(new URL("./CodeEditor.svelte", import.meta.url), "utf8");
  const line = /\.code-editor__hint\s*\{[^}]*\}/.exec(source)?.[0] ?? "";
  assert.match(line, /display:\s*flex/, "the line lays its zones side by side");
  assert.match(line, /flex-shrink:\s*0/, "the column cannot squash the bar out of its own height");
  assert.match(line, /white-space:\s*nowrap/, "no zone wraps to a second line");
  const lsp = /\.code-editor__lsp\s*\{[^}]*\}/.exec(source)?.[0] ?? "";
  assert.match(lsp, /text-overflow:\s*ellipsis/, "the LSP zone ellipsizes instead of growing");
  assert.match(lsp, /max-width:\s*45%/, "the LSP zone cannot crowd the mode badge out");
});

test("the status line carries no shortcut line, only the mode badge and the LSP zone", async () => {
  const source = readFileSync(new URL("./CodeEditor.svelte", import.meta.url), "utf8");
  assert.doesNotMatch(source, /code-editor__keys/, "no shortcut zone is declared or drawn");
  assert.doesNotMatch(source, /\bhint\s*:/, "the component takes no shortcut line prop");
  for (const name of ["QueryWorkspace.svelte", "PythonWorkspace.svelte"]) {
    const workspace = readFileSync(new URL(`./workspaces/${name}`, import.meta.url), "utf8");
    assert.doesNotMatch(workspace, /^\s*hint=/m, `${name} feeds no shortcut line`);
    assert.doesNotMatch(
      workspace,
      /runs the script/,
      `${name} no longer carries the shortcut phrase`,
    );
  }

  const commands: { command: string; args: Record<string, unknown> }[] = [];
  installBridge((command: string, args: Record<string, unknown>) => {
    commands.push({ command, args });
    if (command === "lsp_open") return { state: "running", server: "sqls" };
    return null;
  });
  const editor = render("SELECT 1", SELECT, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  });
  await settle(editor, () => commands.some((call) => call.command === "lsp_open"));

  const line = editor.target.querySelector(".code-editor__hint");
  assert.ok(line, "the status line is there");
  assert.ok(line.querySelector(".code-editor__mode"), "the mode badge stays");
  assert.ok(line.querySelector(".code-editor__lsp"), "the LSP zone stays");
  assert.equal(line.querySelector(".code-editor__keys"), null, "no shortcut zone renders");
  editor.unmount();
  await settle(editor, () => commands.some((call) => call.command === "lsp_stop"));
});

test("the ? control on the status line reveals the shortcuts it hides", () => {
  const editor = render("SELECT 1");
  const line = editor.target.querySelector(".code-editor__hint");
  assert.ok(line, "the status line is there");
  const help = line.querySelector<HTMLButtonElement>(".code-editor__help");
  assert.ok(help, "the ? control sits on the status line, right of the other zones");
  assert.equal(help.getAttribute("aria-expanded"), "false", "the help starts closed");
  assert.equal(help.getAttribute("aria-label"), "Editor shortcuts", "the control names itself");
  const panelId = help.getAttribute("aria-controls");
  assert.ok(panelId, "the control points at its panel");
  assert.equal(editor.target.querySelector(`#${panelId}`), null, "nothing renders inline");

  help.click();
  editor.flush();
  const panel = editor.target.querySelector<HTMLElement>(`#${panelId}`);
  assert.ok(panel, "clicking ? reveals the panel");
  assert.equal(help.getAttribute("aria-expanded"), "true");
  const shown = panel.textContent ?? "";
  assert.match(shown, /Ctrl\/⌘\+↵/, "the shortcut keys reach the panel");
  assert.match(shown, /runs the script/);
  assert.match(shown, /Esc/);
  assert.match(shown, /leaves insert mode/);
  assert.ok(line.querySelector(".code-editor__mode"), "the mode badge stays inline");

  help.click();
  editor.flush();
  assert.equal(editor.target.querySelector(`#${panelId}`), null, "a second click hides it again");
  assert.equal(help.getAttribute("aria-expanded"), "false");
});

test("Escape on the focused ? control closes the help it opened", () => {
  const editor = render("SELECT 1");
  const help = editor.target.querySelector<HTMLButtonElement>(".code-editor__help");
  assert.ok(help, "the ? control is there");
  help.click();
  editor.flush();
  const panelId = help.getAttribute("aria-controls") ?? "";
  assert.ok(editor.target.querySelector(`#${panelId}`), "the panel is open");

  help.dispatchEvent(
    new (domWindow(editor).KeyboardEvent)("keydown", { key: "Escape", bubbles: true }),
  );
  editor.flush();
  assert.equal(editor.target.querySelector(`#${panelId}`), null, "Escape closes the panel");
  assert.equal(help.getAttribute("aria-expanded"), "false");
});

test("the help panel floats over the results and the status wrapper cannot be squashed", () => {
  const source = readFileSync(new URL("./CodeEditor.svelte", import.meta.url), "utf8");
  const results = readFileSync(new URL("./QueryResults.svelte", import.meta.url), "utf8");
  const wrapper = /\.code-editor__status\s*\{[^}]*\}/.exec(source)?.[0] ?? "";
  assert.match(wrapper, /flex-shrink:\s*0/, "the wrapper, not just the row, refuses to shrink");
  assert.match(wrapper, /position:\s*relative/, "the wrapper anchors the panel");
  const panel = /\.code-editor__help-panel\s*\{[^}]*\}/.exec(source)?.[0] ?? "";
  assert.match(panel, /position:\s*absolute/, "the panel floats instead of pushing the grid down");
  const panelZ = Number(/z-index:\s*(\d+)/.exec(panel)?.[1] ?? "0");
  const headerZ = Number(/\.results__header\s*\{[^}]*z-index:\s*(\d+)/.exec(results)?.[1] ?? "0");
  assert.ok(
    panelZ > headerZ,
    "the panel paints above the sticky results header that shares its stacking context",
  );
});

test("the ? help glyph is drawn without a box and the panel aligns its two columns", () => {
  const source = readFileSync(new URL("./CodeEditor.svelte", import.meta.url), "utf8");
  const help = /\.code-editor__help\s*\{[^}]*\}/.exec(source)?.[0] ?? "";
  assert.match(help, /border:\s*0/, "the glyph draws no border");
  assert.match(help, /background:\s*none/, "the glyph fills no background");
  assert.match(
    help,
    /font-size:\s*var\(--font-size-small\)/,
    "the glyph takes its size from the token scale",
  );
  const panel = /\.code-editor__help-panel\s*\{[^}]*\}/.exec(source)?.[0] ?? "";
  assert.match(
    panel,
    /grid-template-columns:\s*max-content 1fr/,
    "keys and descriptions land in one column each",
  );
  assert.match(panel, /align-items:\s*baseline/, "rows share a baseline");
  const what = /\.code-editor__help-what\s*\{[^}]*\}/.exec(source)?.[0] ?? "";
  assert.match(
    what,
    /font-size:\s*var\(--font-size-small\)/,
    "descriptions size themselves from the token scale",
  );
});

test("an LSP whose own database connection is down keeps the caret on the module", async () => {
  const commands: { command: string; args: Record<string, unknown> }[] = [];
  const running = { state: "running", server: "sqls" };
  installBridge((command: string, args: Record<string, unknown>) => {
    commands.push({ command, args });
    if (command === "lsp_open") return running;
    if (command === "lsp_completion") return { status: running, own: [], server: [] };
    return null;
  });
  const text = "SELECT * FROM ";
  const editor = render(text, sqlLanguage, undefined, {
    language: "sql",
    uri: "kestrel://sql/a.sql",
  }, SCHEMA);
  placeCaret(editor, text.length);
  await settle(editor, () => commands.some((call) => call.command === "lsp_completion"));
  assert.deepEqual(offerLabels(editor), ["orders", "customers", "active_orders"]);
  assert.equal(ghost(editor), "orders");
  assert.equal(
    editor.target.querySelector(".code-editor__lsp")?.textContent,
    "LSP: sqls",
    "an empty answer is not a failure to report",
  );
  editor.unmount();
  await settle(editor, () => commands.some((call) => call.command === "lsp_stop"));
});

test("a document opened with no interaction carries no selection over its first word", () => {
  const editor = render("SELECT users.id from users;");
  const input = inputOf(editor);
  assert.equal(
    input.selectionStart,
    input.selectionEnd,
    "the caret is collapsed on open, so no selection covers the first word",
  );
  editor.unmount();
});

test("another document arriving collapses the selection the previous one left behind", () => {
  const editor = render("SELECT 1");
  const input = inputOf(editor);
  input.setSelectionRange(0, 6);
  editor.props.text = "SELECT users.id from users;";
  editor.flush();
  assert.equal(input.value, "SELECT users.id from users;", "the new document reaches the textarea");
  assert.equal(input.selectionStart, 0);
  assert.equal(input.selectionEnd, 0);
  editor.unmount();
});

test("accepting a completion collapses the caret instead of leaving a range over the word", () => {
  const seen: string[] = [];
  const editor = render("sel", SELECT, seen);
  placeCaret(editor, 3);
  assert.equal(press(editor, "Tab"), true);
  assert.equal(inputOf(editor).selectionStart, 6);
  assert.equal(inputOf(editor).selectionEnd, 6);

  const enterSeen: string[] = [];
  const second = render("sel", SELECT, enterSeen);
  placeCaret(second, 3);
  assert.equal(press(second, "Enter"), true);
  assert.equal(inputOf(second).selectionStart, 6);
  assert.equal(inputOf(second).selectionEnd, 6);
  editor.unmount();
  second.unmount();
});

test("running the script from the keyboard leaves the selection where the reader left it", () => {
  const editor = render("SELECT users.id from users;");
  placeCaret(editor, 0);
  const input = inputOf(editor);
  const event = new (domWindow(editor).KeyboardEvent)("keydown", {
    key: "Enter",
    ctrlKey: true,
    bubbles: true,
    cancelable: true,
  });
  input.dispatchEvent(event);
  editor.flush();
  assert.equal(event.defaultPrevented, true, "Ctrl+Enter is the run shortcut");
  assert.equal(input.selectionStart, 0);
  assert.equal(input.selectionEnd, 0);
  editor.unmount();
});

test("the vim keys keep the caret collapsed: the core never opens a selection of its own", () => {
  const editor = render("SELECT users.id from users;");
  placeCaret(editor, 0);
  press(editor, "Escape");
  press(editor, "w");
  const afterMotion = inputOf(editor);
  assert.equal(
    afterMotion.selectionStart,
    afterMotion.selectionEnd,
    "a motion lands on a caret",
  );
  press(editor, "i");
  assert.equal(press(editor, "Tab"), true);
  const afterTab = inputOf(editor);
  assert.equal(
    afterTab.selectionStart,
    afterTab.selectionEnd,
    "indenting a collapsed caret keeps it collapsed",
  );
  editor.unmount();
});

test("the selection painted over the code is translucent, so the keyword below stays visible", () => {
  const source = readFileSync(new URL("./CodeEditor.svelte", import.meta.url), "utf8");
  const app = readFileSync(new URL("../../app.css", import.meta.url), "utf8");
  const rule = source.match(/\.code-editor__layer--input::selection\s*\{[^}]*\}/);
  assert.ok(rule, "the editor declares the selection drawn over its own text");
  const declared = /background:\s*([^;]+);/.exec(rule[0])?.[1]?.trim() ?? "";
  const reference = /var\((--[a-zA-Z0-9-]+)\)/.exec(declared)?.[1];
  const background =
    reference === undefined
      ? declared
      : (new RegExp(`${reference}\\s*:\\s*([^;]+);`).exec(app)?.[1]?.trim() ?? "");
  const alpha = /rgba\(\s*[\d.]+\s*,\s*[\d.]+\s*,\s*[\d.]+\s*,\s*([\d.]+)\s*\)/.exec(background)?.[1];
  assert.ok(alpha !== undefined, `the selection states its own alpha: ${background}`);
  assert.ok(
    Number(alpha) > 0 && Number(alpha) < 1,
    "an opaque fill hides the keyword underneath it",
  );
  assert.match(
    rule[0],
    /color:\s*transparent/,
    "the selected glyphs belong to the highlight layer below",
  );
});

test("the editor and the rest of the app paint selection from one source at 0.35", () => {
  const app = readFileSync(new URL("../../app.css", import.meta.url), "utf8");
  const source = readFileSync(new URL("./CodeEditor.svelte", import.meta.url), "utf8");
  const token = /--selection-background\s*:\s*([^;]+);/.exec(app)?.[1]?.trim() ?? "";
  assert.ok(token, "the palette declares the selection colour exactly once, as a token");
  const alpha = /rgba\(\s*[\d.]+\s*,\s*[\d.]+\s*,\s*[\d.]+\s*,\s*([\d.]+)\s*\)/.exec(token)?.[1];
  assert.equal(alpha, "0.35", `the alpha the user approved for the editor: ${token}`);
  const global = /::selection\s*\{[^}]*\}/.exec(app)?.[0] ?? "";
  assert.match(
    global,
    /background:\s*var\(--selection-background\)/,
    "the global selection reads the token instead of carrying its own literal",
  );
  const editor = /\.code-editor__layer--input::selection\s*\{[^}]*\}/.exec(source)?.[0] ?? "";
  assert.match(
    editor,
    /background:\s*var\(--selection-background\)/,
    "the editor reads the same token, so the two cannot drift apart again",
  );
});
