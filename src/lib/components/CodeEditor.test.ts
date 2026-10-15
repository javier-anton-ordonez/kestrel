import { test } from "node:test";
import assert from "node:assert/strict";
import { loadComponent, mountComponent } from "../testing/componentHarness.ts";
import type { MountedComponent } from "../testing/componentHarness.ts";
import type { EditorLanguage } from "../editorLanguage.ts";

// What these tests reach and what they cannot: the harness has no layout, no
// real pointer input and no real focus ring, so a keystroke is a dispatched
// event and the caret is the textarea's own selection. That is enough to check
// that the component hands the key to the vim core and applies the answer —
// which is the wiring KES-37 asks for. The caret's pixel position, the overlay
// alignment and the badge's real rendering are manual verification.

interface EditorProps {
  text: string;
  language: EditorLanguage;
  schema: null;
  running: boolean;
  label: string;
  hint: string;
  onText: (next: string, caret: number) => void;
}

type Editor = MountedComponent<EditorProps>;

interface DomWindow extends Window {
  KeyboardEvent: typeof KeyboardEvent;
  MouseEvent: typeof MouseEvent;
}

const language: EditorLanguage = {
  tokenize: () => [],
  completionAt: (_text, caret) => (caret > 0 ? [{ label: "SELECT", kind: "keyword" }] : []),
};

const Editor = await loadComponent<EditorProps>(
  new URL("./CodeEditor.svelte", import.meta.url).href,
);

function render(text: string): Editor {
  let editor: Editor | null = null;
  editor = mountComponent<EditorProps>(Editor, {
    text,
    language,
    schema: null,
    running: false,
    label: "SQL script",
    hint: "hint",
    onText: (next) => {
      if (editor !== null) editor.props.text = next;
    },
  });
  return editor;
}

function inputOf(editor: Editor): HTMLTextAreaElement {
  const input = editor.target.querySelector<HTMLTextAreaElement>("textarea");
  assert.ok(input, "the editor renders a textarea");
  return input;
}

function press(editor: Editor, key: string): boolean {
  const input = inputOf(editor);
  const window = input.ownerDocument.defaultView as unknown as DomWindow;
  const event = new window.KeyboardEvent("keydown", {
    key,
    bubbles: true,
    cancelable: true,
  });
  input.dispatchEvent(event);
  editor.flush();
  return event.defaultPrevented;
}

function placeCaret(editor: Editor, at: number): void {
  const input = inputOf(editor);
  const window = input.ownerDocument.defaultView as unknown as DomWindow;
  input.focus();
  input.setSelectionRange(at, at);
  input.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
  editor.flush();
}

function badge(editor: Editor): string {
  return editor.target.querySelector(".code-editor__mode")?.textContent ?? "";
}

function popup(editor: Editor): Element | null {
  return editor.target.querySelector(".code-editor__popup");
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
  const next = document.createElement("button");
  document.body.appendChild(next);
  placeCaret(editor, 0);
  press(editor, "Escape");
  assert.equal(press(editor, "Tab"), true);
  assert.equal(document.activeElement, next);
  next.remove();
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
