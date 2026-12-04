import assert from "node:assert/strict";
import test from "node:test";

import {
  initialVimState,
  inserting,
  vimKeydown,
  vimStatus,
  type VimKey,
  type VimState,
} from "./editorVim.ts";

function key(name: string, extra: Partial<VimKey> = {}): VimKey {
  return { key: name, code: "", ctrl: false, meta: false, shift: false, alt: false, ...extra };
}

interface Cursor {
  state: VimState;
  text: string;
  caret: number;
  /** The other end of the selection, when there is one. */
  end: number | null;
  handled: boolean;
  focus: "next" | "previous" | null;
}

function cursor(state: VimState, text: string, caret: number): Cursor {
  return { state, text, caret, end: null, handled: false, focus: null };
}

/** The editor as it opens: insert mode, with the text the workspace handed it. */
function fresh(text: string, caret: number): Cursor {
  return cursor(initialVimState(), text, caret);
}

/** The same buffer in normal mode, without the caret Escape would move. */
function normal(text: string, caret: number): Cursor {
  return cursor({ ...initialVimState(), mode: "normal" }, text, caret);
}

function step(from: Cursor, name: string | VimKey): Cursor {
  const out = vimKeydown(
    from.state,
    { text: from.text, start: from.caret, end: from.end ?? from.caret },
    typeof name === "string" ? key(name) : name,
  );
  return { state: out.state, text: out.text, caret: out.start, end: null, handled: out.handled, focus: out.focus };
}

function play(from: Cursor, keys: Array<string | VimKey>): Cursor {
  return keys.reduce(step, from);
}

function edit(text: string, caret: number, keys: Array<string | VimKey>): { text: string; caret: number } {
  const after = play(normal(text, caret), keys);
  return { text: after.text, caret: after.caret };
}

function insert(
  text: string,
  caret: number,
  keys: Array<string | VimKey>,
): { text: string; caret: number; handled: boolean } {
  const after = play(fresh(text, caret), keys);
  return { text: after.text, caret: after.caret, handled: after.handled };
}

/** What the webview does with a key the core left to it: the character lands. */
function typed(from: Cursor, char: string): Cursor {
  return {
    ...from,
    text: from.text.slice(0, from.caret) + char + from.text.slice(from.caret),
    caret: from.caret + 1,
  };
}

test("the editor starts in insert mode and Escape and Ctrl+[ reach normal mode", () => {
  assert.equal(initialVimState().mode, "insert");
  assert.equal(vimStatus(initialVimState()), "INSERT");
  assert.equal(inserting(initialVimState()), true);

  const escaped = play(fresh("select 1", 2), ["Escape"]);
  assert.equal(escaped.state.mode, "normal");
  assert.equal(vimStatus(escaped.state), "NORMAL");
  assert.equal(inserting(escaped.state), false);
  assert.equal(escaped.caret, 1, "vim leaves the caret on the character before the insertion point");
  assert.equal(escaped.text, "select 1");

  const bracketed = play(fresh("select 1", 2), [key("[", { ctrl: true })]);
  assert.equal(bracketed.state.mode, "normal");
  assert.equal(bracketed.caret, 1);
});

test("the status line names the mode and the count and operator in flight", () => {
  assert.equal(vimStatus(play(normal("a\nb", 0), ["2", "d"]).state), "NORMAL 2d");
  assert.equal(vimStatus(play(normal("a\nb", 0), ["3"]).state), "NORMAL 3");
  assert.equal(vimStatus(play(normal("a\nb", 0), ["g"]).state), "NORMAL g");
});

test("h and l move a character and stop at the ends of the line", () => {
  const text = "abc\ndef";
  assert.equal(edit(text, 2, ["h"]).caret, 1);
  assert.equal(edit(text, 1, ["h"]).caret, 0);
  assert.equal(edit(text, 0, ["l"]).caret, 1);
  assert.equal(edit(text, 0, ["2", "l"]).caret, 2);
  assert.equal(edit(text, 0, ["h"]).caret, 0, "h does not cross to the line before");
  assert.equal(edit(text, 3, ["l"]).caret, 3, "l does not cross to the line after");
});

test("j and k move a line, honouring the count and the column", () => {
  const text = "abc\nde\nf";
  assert.equal(edit(text, 1, ["j"]).caret, 5);
  assert.equal(edit(text, 1, ["2", "j"]).caret, 8);
  assert.equal(edit(text, 8, ["k"]).caret, 5);
  assert.equal(edit(text, 8, ["2", "k"]).caret, 1);
  assert.equal(edit(text, 1, ["9", "j"]).caret, 8, "a long count stops at the last line");
  assert.equal(edit(text, 8, ["9", "k"]).caret, 1);
});

test("w, b and e move by words, with and without a count", () => {
  const text = "foo bar  baz";
  assert.equal(edit(text, 0, ["w"]).caret, 4);
  assert.equal(edit(text, 4, ["w"]).caret, 9);
  assert.equal(edit(text, 0, ["2", "w"]).caret, 9);
  assert.equal(edit(text, 12, ["b"]).caret, 9);
  assert.equal(edit(text, 9, ["2", "b"]).caret, 0);
  assert.equal(edit(text, 0, ["e"]).caret, 2);
  assert.equal(edit(text, 2, ["e"]).caret, 6);
  assert.equal(edit(text, 0, ["2", "e"]).caret, 6);
});

test("0 and $ go to the ends of the line", () => {
  const text = "foo bar\nbaz";
  assert.equal(edit(text, 5, ["0"]).caret, 0);
  assert.equal(edit(text, 0, ["$"]).caret, 7);
  assert.equal(edit(text, 9, ["$"]).caret, 11);
});

test("gg and G go to the ends of the text, and a count in front means a line", () => {
  const text = "one\ntwo\nthree";
  assert.equal(edit(text, 9, ["g", "g"]).caret, 0);
  assert.equal(edit(text, 1, ["G"]).caret, text.length);
  assert.equal(edit(text, 0, ["3", "g", "g"]).caret, 8);
  assert.equal(edit(text, 0, ["2", "G"]).caret, 4);
  assert.equal(play(normal(text, 0), ["g"]).state.g, true);
  assert.equal(play(normal(text, 0), ["g", "x"]).state.g, false);
  assert.equal(edit(text, 0, ["g", "x"]).text, text, "a lone g writes nothing");
});

test("Ctrl+d and Ctrl+u move half a screen, and a count replaces the half", () => {
  const text = Array.from({ length: 40 }, (_, index) => `line ${String(index).padStart(2, "0")}`).join("\n");
  assert.equal(edit(text, 0, [key("d", { ctrl: true })]).caret, 80);
  assert.equal(edit(text, 80, [key("u", { ctrl: true })]).caret, 0);
  assert.equal(edit(text, 0, ["3", key("d", { ctrl: true })]).caret, 24);
  assert.equal(edit(text, 0, [key("u", { ctrl: true })]).caret, 0);
});

test("x deletes the character under the caret, counted, without eating the newline", () => {
  assert.deepEqual(edit("abc", 1, ["x"]), { text: "ac", caret: 1 });
  assert.deepEqual(edit("abc", 0, ["3", "x"]), { text: "", caret: 0 });
  assert.deepEqual(edit("abc\ndef", 2, ["5", "x"]), { text: "ab\ndef", caret: 2 });
  assert.deepEqual(edit("abc", 3, ["x"]), { text: "abc", caret: 3 });
});

test("dd deletes whole lines and yy copies them into the register", () => {
  assert.deepEqual(edit("a\nb\nc", 2, ["d", "d"]), { text: "a\nc", caret: 2 });
  assert.deepEqual(edit("a\nb\nc", 0, ["2", "d", "d"]), { text: "c", caret: 0 });
  assert.deepEqual(edit("a\nb", 2, ["d", "d"]), { text: "a", caret: 1 });
  const yanked = play(normal("a\nb", 0), ["y", "y"]);
  assert.equal(yanked.text, "a\nb");
  assert.deepEqual(yanked.state.register, { text: "a\n", linewise: true });
});

test("p pastes a line below and a word after the caret", () => {
  assert.deepEqual(edit("a\nb", 0, ["y", "y", "p"]), { text: "a\na\nb", caret: 2 });
  assert.deepEqual(edit("a\nb", 2, ["y", "y", "p"]), { text: "a\nb\nb\n", caret: 4 });
  assert.deepEqual(edit("a\nb\nc", 0, ["d", "d", "p"]), { text: "b\na\nc", caret: 2 });
  assert.deepEqual(edit("foo bar", 0, ["d", "w", "p"]), { text: "bfoo ar", caret: 5 });
  assert.deepEqual(edit("abc", 1, ["p"]), { text: "abc", caret: 1 }, "an empty register pastes nothing");
});

test("dw deletes to the next word and stops at the end of the line", () => {
  assert.deepEqual(edit("foo bar baz", 0, ["d", "w"]), { text: "bar baz", caret: 0 });
  assert.equal(edit("foo bar baz", 0, ["2", "d", "w"]).text, "baz");
  assert.deepEqual(edit("foo bar", 4, ["d", "w"]), { text: "foo ", caret: 4 });
  assert.equal(edit("foo\nbar", 0, ["d", "w"]).text, "\nbar", "dw stops at the end of the line");
});

test("cw and ciw change a word and leave the editor in insert mode", () => {
  const changed = play(normal("foo bar", 1), ["c", "w"]);
  assert.equal(changed.text, "f bar");
  assert.equal(changed.caret, 1);
  assert.equal(changed.state.mode, "insert");

  const inner = play(normal("foo bar", 6), ["c", "i", "w"]);
  assert.equal(inner.text, "foo ");
  assert.equal(inner.caret, 4);
  assert.equal(inner.state.mode, "insert");

  assert.deepEqual(edit("foo bar", 5, ["d", "i", "w"]), { text: "foo ", caret: 4 });
  const yanked = play(normal("foo bar", 1), ["y", "i", "w"]);
  assert.equal(yanked.text, "foo bar");
  assert.deepEqual(yanked.state.register, { text: "foo", linewise: false });
});

test("u undoes and Ctrl+r redoes, chained, and a new edit drops the redo", () => {
  const text = "a\nb\nc";
  assert.deepEqual(edit(text, 0, ["d", "d", "x", "u"]), { text: "b\nc", caret: 0 });
  assert.deepEqual(edit(text, 0, ["d", "d", "x", "u", "u"]), { text: "a\nb\nc", caret: 0 });
  assert.deepEqual(edit(text, 0, ["d", "d", "x", "u", "u", "u"]), { text: "a\nb\nc", caret: 0 });
  assert.deepEqual(edit(text, 0, ["d", "d", "x", "u", "u", key("r", { ctrl: true })]), {
    text: "b\nc",
    caret: 0,
  });
  const chained = [key("r", { ctrl: true }), key("r", { ctrl: true })];
  assert.deepEqual(edit(text, 0, ["d", "d", "x", "u", "u", ...chained]), { text: "\nc", caret: 0 });
  assert.deepEqual(
    edit("abc", 0, ["x", "u", key("r", { ctrl: true }), "x", key("r", { ctrl: true })]),
    { text: "c", caret: 0 },
  );
});

test("one insert session is one undo step", () => {
  const opened = step(fresh("ab", 1), "x");
  assert.equal(opened.handled, false, "a letter is typed by the browser");
  const after = typed(typed(opened, "x"), "y");
  assert.equal(after.text, "axyb");
  const escaped = step(after, "Escape");
  assert.equal(escaped.state.mode, "normal");
  const undone = step(escaped, "u");
  assert.deepEqual({ text: undone.text, caret: undone.caret }, { text: "ab", caret: 1 });
  assert.equal(step(undone, key("r", { ctrl: true })).text, "axyb");
});

test("an insert session that typed nothing leaves the history alone", () => {
  const after = play(normal("ab", 1), ["i", "Escape", "u"]);
  assert.equal(after.text, "ab");
  assert.equal(after.state.undo.length, 0);
});

test("a change command and the insert session it opens undo together", () => {
  const changed = step(normal("foo bar", 0), "c");
  const done = step(step(changed, "w"), "Escape");
  assert.equal(done.text, " bar");
  assert.equal(done.state.mode, "normal");
  const undone = step(done, "u");
  assert.deepEqual({ text: undone.text, caret: undone.caret }, { text: "foo bar", caret: 0 });
});

test("i a I A o O open the insert session where vim opens it", () => {
  assert.deepEqual(edit("abc", 1, ["i"]), { text: "abc", caret: 1 });
  assert.deepEqual(edit("abc", 1, ["a"]), { text: "abc", caret: 2 });
  assert.deepEqual(edit("ab\ncd", 4, ["I"]), { text: "ab\ncd", caret: 3 });
  assert.deepEqual(edit("ab\ncd", 3, ["A"]), { text: "ab\ncd", caret: 5 });
  const below = play(normal("  ab\ncd", 3), ["o"]);
  assert.equal(below.text, "  ab\n  \ncd");
  assert.equal(below.caret, 7);
  assert.equal(below.state.mode, "insert");
  const above = play(normal("  ab\n  cd", 7), ["O"]);
  assert.equal(above.text, "  ab\n  \n  cd");
  assert.equal(above.caret, 7);
  assert.equal(above.state.mode, "insert");
  for (const opener of ["i", "a", "I", "A", "o", "O"]) {
    assert.equal(step(normal("ab", 0), opener).state.mode, "insert", opener);
  }
});

test("normal mode keeps control of the keys that would write text", () => {
  const from = normal("abc", 1);
  for (const name of ["q", "Enter", "Backspace", "Delete", "5", "ü", "S"]) {
    const after = step(from, name);
    assert.equal(after.text, "abc", `${name} writes nothing in normal mode`);
    assert.equal(after.handled, true, `${name} belongs to the core in normal mode`);
  }
  assert.equal(step(from, "ArrowDown").handled, false, "the arrow keys keep moving the caret");
  assert.equal(step(from, key("s", { ctrl: true })).handled, false, "an unknown chord stays with the browser");
});

test("normal mode Tab and Shift+Tab leave the editor, insert mode Tab indents", () => {
  const out = play(normal("abc", 1), ["Tab"]);
  assert.equal(out.text, "abc");
  assert.equal(out.focus, "next");
  const back = play(normal("abc", 1), [{ ...key("Tab"), shift: true }]);
  assert.equal(back.text, "abc");
  assert.equal(back.focus, "previous");
  assert.deepEqual(insert("ab", 1, ["Tab"]), { text: "a\tb", caret: 2, handled: true });
  assert.deepEqual(insert("\tab", 2, [{ ...key("Tab"), shift: true }]), { text: "ab", caret: 1, handled: true });
});

test("Tab in insert mode indents the selection through applyTab", () => {
  const selected: Cursor = { ...fresh("a\nb", 0), end: 3 };
  const out = step(selected, "Tab");
  assert.equal(out.text, "\ta\n\tb");
  assert.equal(out.caret, 1);
});

test("the Unidentified face of Shift+Tab outdents and steps back like Tab does", () => {
  const faithful = key("Unidentified", { code: "Tab", shift: true });
  assert.deepEqual(insert("\tab", 2, [faithful]), { text: "ab", caret: 1, handled: true });
  const back = play(normal("abc", 1), [faithful]);
  assert.equal(back.text, "abc");
  assert.equal(back.focus, "previous");
  const forward = play(normal("abc", 1), [key("Unidentified", { code: "Tab" })]);
  assert.equal(forward.focus, "next");
});

test("insert mode writes the pair of every opener and leaves the caret inside", () => {
  assert.deepEqual(insert("", 0, ["("]), { text: "()", caret: 1, handled: true });
  assert.deepEqual(insert("", 0, ["["]), { text: "[]", caret: 1, handled: true });
  assert.deepEqual(insert("", 0, ["{"]), { text: "{}", caret: 1, handled: true });
  assert.deepEqual(insert("", 0, ['"']), { text: '""', caret: 1, handled: true });
  assert.deepEqual(insert("", 0, ["'"]), { text: "''", caret: 1, handled: true });
  assert.deepEqual(insert("foo", 3, ["("]), { text: "foo()", caret: 4, handled: true });
  assert.deepEqual(insert("", 0, ["a"]), { text: "", caret: 0, handled: false });
});

test("typing the closer that is already there skips it instead of doubling it", () => {
  assert.deepEqual(insert("()", 1, [")"]), { text: "()", caret: 2, handled: true });
  assert.deepEqual(insert("[]", 1, ["]"]), { text: "[]", caret: 2, handled: true });
  assert.deepEqual(insert("{}", 1, ["}"]), { text: "{}", caret: 2, handled: true });
  assert.deepEqual(insert('""', 1, ['"']), { text: '""', caret: 2, handled: true });
  assert.deepEqual(insert("''", 1, ["'"]), { text: "''", caret: 2, handled: true });
});

test("Backspace between an empty pair deletes both characters", () => {
  assert.deepEqual(insert("()", 1, ["Backspace"]), { text: "", caret: 0, handled: true });
  assert.deepEqual(insert("[]", 1, ["Backspace"]), { text: "", caret: 0, handled: true });
  assert.deepEqual(insert("{}", 1, ["Backspace"]), { text: "", caret: 0, handled: true });
  assert.deepEqual(insert('""', 1, ["Backspace"]), { text: "", caret: 0, handled: true });
  assert.deepEqual(insert("''", 1, ["Backspace"]), { text: "", caret: 0, handled: true });
  assert.equal(insert("(a)", 2, ["Backspace"]).handled, false, "a pair with something inside is the browser's");
  assert.equal(insert("x", 1, ["Backspace"]).handled, false);
});

test("Enter between {} or [] opens two lines with the caret indented", () => {
  assert.deepEqual(insert("{}", 1, ["Enter"]), { text: "{\n\t\n}", caret: 3, handled: true });
  assert.deepEqual(insert("[]", 1, ["Enter"]), { text: "[\n\t\n]", caret: 3, handled: true });
  assert.deepEqual(insert("  {}", 3, ["Enter"]), { text: "  {\n  \t\n  }", caret: 7, handled: true });
  assert.equal(insert("()", 1, ["Enter"]).handled, false, "parentheses are not opened");
  assert.equal(insert('""', 1, ["Enter"]).handled, false);
  assert.equal(insert("{a}", 2, ["Enter"]).handled, false, "the pair must be empty");
});

test("a quote next to a letter or a digit does not open a pair", () => {
  assert.equal(insert("don", 3, ["'"]).handled, false, "don't keeps its apostrophe");
  assert.equal(insert("don", 3, ['"']).handled, false);
  assert.equal(insert("abc", 0, ["'"]).handled, false, "a quote before a word opens no pair");
  assert.equal(insert("2", 1, ['"']).handled, false);
  assert.deepEqual(insert("don ", 4, ["'"]), { text: "don ''", caret: 5, handled: true });
  assert.deepEqual(insert("x = ", 4, ['"']), { text: 'x = ""', caret: 5, handled: true });
  assert.deepEqual(insert("don", 3, ["("]), { text: "don()", caret: 4, handled: true });
});

test("an insert session opened by a pair still ends with one undo step", () => {
  const opened = step(fresh("", 0), "(");
  assert.equal(opened.text, "()");
  const withChar = typed(opened, "a");
  const escaped = step(withChar, "Escape");
  const undone = step(escaped, "u");
  assert.deepEqual({ text: undone.text, caret: undone.caret }, { text: "", caret: 0 });
});

test("Escape in normal mode clears a half-typed command without touching the text", () => {
  const pending = play(normal("a\nb", 0), ["2", "d", "Escape"]);
  assert.equal(pending.text, "a\nb");
  assert.equal(pending.state.count, 0);
  assert.equal(pending.state.operator, null);
  assert.equal(vimStatus(pending.state), "NORMAL");
});

test("an operator with a motion it does not know changes nothing", () => {
  const after = play(normal("abc", 1), ["d", "j"]);
  assert.equal(after.text, "abc");
  assert.equal(after.state.operator, null);
  const yanked = play(normal("abc", 1), ["y", "$"]);
  assert.equal(yanked.text, "abc");
  assert.deepEqual(yanked.state.register, { text: "bc", linewise: false });
});
