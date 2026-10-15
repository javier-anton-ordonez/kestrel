# ADR-013 — The vim core in the editors

**Status:** accepted (KES-37)
**Date:** 2026-10-15
**Ticket:** KES-37 (the LSP client the same request asked for is KES-51;
`Tab` as indentation was delivered by KES-42)

## Context

The request that opened KES-37 asks for "the SQL editor and the Python one to be
like vim". Both surfaces are the same component: `QueryWorkspace` (KES-7) and
`PythonWorkspace` (KES-18) mount `CodeEditor.svelte`, so anything the component
does, both editors do — and anything the component decides on its own is written
twice the day a second surface stops using it.

What "like vim" means had to be closed before writing a line, because it is a
request that can grow forever. The PM's decision (2026-10-15) splits it in two:
this ticket delivers the **editing core** — modes, motions, self-closing pairs,
undo and redo — and the **language client** moves to KES-51, because it needs a
language server and this machine has none installed.

Two rules of the repo constrain the shape of the answer: indentation is the
KES-42 rule (`applyTab` in `editorTab.ts`) and "word" is the definition in
`editorLanguage.ts` (`wordAt`/`isWordChar`). A second indentation rule or a
second notion of a word is exactly the drift the repo already pays for elsewhere.

## Decision

### 1. The core is a pure module, not a branch inside the component

`src/lib/editorVim.ts` holds every rule. Its entry point is

```
vimKeydown(state, buffer, key) -> { state, handled, text, start, end, focus }
```

where `buffer` is the text and the selection the editor is showing, `key` is the
keyboard event reduced to `{ key, ctrl, meta, shift, alt }`, and the answer is
the mode, the text and the caret the editor must show next, plus whether the
browser must keep its hands off the key and whether the focus has to leave the
editor. `CodeEditor.svelte` reads the DOM, asks, and applies; it never asks
*which* mode is active (it asks `inserting(state)` when the popup needs to know),
never decides what a key means and never writes a pair. A keystroke is therefore
testable with no webview, and the two editors inherit the behaviour without a
line of their own.

### 2. Two modes, and the key table that is delivered

Normal mode:

| Key | Effect |
| --- | --- |
| `h` `j` `k` `l` | caret left, down, up, right (within the line for `h`/`l`) |
| `w` `b` `e` | start of next word, start of previous word, end of word |
| `0` `$` | start and end of the line |
| `gg` `G` | start and end of the text |
| `Ctrl+d` `Ctrl+u` | half a screen down and up |
| `count` + motion | repeats it (`3j` goes down three lines) |
| `count` + `gg`/`G` | the line number the count names |
| `x` | deletes the character (with a count, that many) |
| `dw` `d$` `dd` | deletes to the next word, to the end of the line, whole lines |
| `cw` `ciw` `diw` `yiw` `cc` | change/delete/yank the word, change the line |
| `yy` `y$` | yanks lines, or to the end of the line |
| `p` | pastes the unnamed register after the caret (linewise below the line) |
| `i` `a` `I` `A` `o` `O` | open an insert session before, after, at line start, at line end, on a new line below, on a new line above |
| `u` `Ctrl+r` | undo, redo |
| `Escape` `Ctrl+[` | drops a half-typed command without touching the text |
| `Tab` `Shift+Tab` | leaves the editor (see 4) |

Insert mode:

| Key | Effect |
| --- | --- |
| `Escape` `Ctrl+[` | back to normal mode, caret on the character before the insertion point |
| `Tab` `Shift+Tab` | indents/outdents the selection through `applyTab` (KES-42) |
| `(` `[` `{` `"` `'` | writes the pair and leaves the caret inside |
| a closer already in front of the caret | skips over it instead of doubling it |
| `Backspace` between an empty pair | deletes both characters |
| `Enter` between `{}` or `[]` | opens two lines and indents the middle one |

Everything else normal mode receives is consumed and does nothing, so a stray
key cannot edit the buffer behind the user's back. The exceptions are the keys
the browser owns and the editor does not shadow: the arrows, `Home`/`End`,
`PageUp`/`PageDown`, the function keys and bare modifier presses. `Escape` in
normal mode closes nothing of the workspace — it only clears a half-typed
command.

### 3. Self-closing pairs, and the quote exception

The pairs are `( )`, `[ ]`, `{ }`, `" "` and `' '`. `Enter` and `Backspace` only
act when the pair is empty, so neither can eat text the user put there
deliberately. A quote does not open a pair when the character on either side of
the caret is a letter or a digit (`/[\p{L}\p{N}]/u`): `don't` is prose and
`"id"` is a name, and a second quote in the middle of either is worse than no
pair at all. This is deliberately *not* `isWordChar`: `_` and `$` are word
characters for motions but not for prose, and `foo'` at a word boundary is an
identifier's quote, not an apostrophe.

`Enter` between `{}`/`[]` indents the new middle line by the current line's own
indent plus one level, and the level comes from `applyTab` — the KES-42 rule,
reused, not restated.

### 4. The keyboard's way out

An editor that swallows keys is a trap if nothing is said about leaving it, so
the exit is explicit and always available:

- Insert mode: `Tab` and `Shift+Tab` are the KES-42 indentation.
- Normal mode: `Tab` and `Shift+Tab` move the DOM focus to the next or the
  previous control in the document's own tab order (`src/lib/focusMove.ts` holds
  the index arithmetic, `CodeEditor.svelte` reads the order off the DOM). When
  no neighbour exists the key is left to the browser rather than swallowed.
- `Escape` never leaves the editor *and* never closes the workspace: it goes back
  to normal mode.

The shortcut line under the editor says which mode is active and what `Tab`
does, and the mode is written as a word (`INSERT`, `NORMAL`) — not signalled by
colour alone.

### 5. Reuse, not restatement

- Indentation: `applyTab` (`editorTab.ts`, KES-42).
- Word: `wordAt`/`isWordChar` (`editorLanguage.ts`).
- Language: none. The core transforms `(text, caret, key, mode)` into
  `(text, caret, mode)` and knows neither SQL nor Python, exactly like the
  component that hosts it.

### 6. Undo and redo

The history is the core's, one entry per command, capped at 100 entries. An
insert session is **one** step: the buffer the session started from is stored
when the session ends, not on every keystroke, so `u` after `10` lines of typing
undoes the typing and not one character of it. A `c` command stores its own
pre-deletion buffer as the session's base, so `cw` + typing + `Escape` undoes as
a single step, as vim does.

The unnamed register is the only register. `dd`/`yy` fill it as linewise and
`x`/`dw`/`cw` as characterwise, which is what `p` reads to decide whether it
pastes below the line or after the caret.

### 7. Out of v1

Visual mode, named registers, macros, `:` commands and `/` search are **not**
delivered and are not acceptance criteria. Two edges of what is delivered:

- A count of `0` is the motion `0`, not the start of a number: `05j` is not a
  thing, `10j` is.
- `Ctrl+d`/`Ctrl+u` move a fixed ten lines, because measuring the viewport from
  the core would make it depend on the DOM — and so does `g` other than `gg`.

## Consequences

- Both editors change behaviour at once, which is the intent and also the risk:
  the component tests in `src/lib/components/CodeEditor.test.ts` cover the wiring
  (mode badge, deletion, motion, pair, focus exit, popup) and `editorVim.test.ts`
  covers the rules per keystroke.
- The completion popup is gated on the core's `inserting(state)`: it cannot open
  in normal mode, and the popup keeps the first claim on `ArrowUp`/`ArrowDown`/
  `Enter`/`Tab` while it is showing. The editor's own shortcuts (`Ctrl/⌘+S`,
  `Ctrl/⌘+Enter`) are checked before the popup, so running the script is never
  swallowed by an open completion.
- Native paste (`Ctrl+V`) and the textarea's own `Ctrl+Z` run outside the core's
  history: they change the text the core is handed without an undo entry of their
  own. Mixing them with `u` can therefore return to a text the core never saw.
  Accepted for v1; the fix is a history fed by `oninput`, which is a ticket of
  its own.
- The core reads the textarea's value and selection on every keystroke and hands
  back the new caret, so a bug in the caret arithmetic shows as a caret in the
  wrong place, not as lost text.

## Manual verification pending

`happy-dom` has no layout and no display, so the following are checked by hand in
the real webview and are listed as pending in the ticket report:

- The caret's pixel position over the highlighted layer after each motion, and
  the overlay's alignment in general.
- The popup's position relative to the caret's line while inserting.
- The mode badge's rendering and the shortcut line's wrapping at the real
  window's width.
- Real focus traversal with `Tab`/`Shift+Tab` across the workspace's controls.
- `Ctrl+V`/`Ctrl+Z` interaction with the core's history (see Consequences).
- `Ctrl+d`/`Ctrl+u` against the visible viewport: the core moves ten lines, and
  whether that is "half a screen" depends on the window's height.
