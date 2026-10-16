<!--
  The code editing surface: a textarea whose text is transparent over a coloured
  copy of itself, plus the completion popup and the gutter.

  The overlay is the only way to colour code inside a native textarea, and it
  only works if both layers have identical box metrics. That is why the textarea
  and the highlight layer share one class instead of each declaring their own
  font, padding and wrapping: two rule sets that only look the same are two rule
  sets that will stop looking the same the next time someone edits one of them.

  The suggestion the popup is offering is also drawn in the overlay, right after
  the caret, as text that is not in the textarea: it is a suggestion until a key
  or a click takes it, so the overlay shows text this component never reports
  outwards and the engine never sees, and the box keeps out of the way of the line
  being written. Where the box goes and what the ghost says are the decisions of
  `../editorPopup` and `../editorGhost`; what is left here is reading the caret,
  the scroll and the visible area, and painting their answer.

  Nothing here knows SQL or Python: what colour a token gets, what the popup
  offers and where a word starts live behind the `language` prop, whose
  contract is `../editorLanguage` (`sqlLanguage` and `pythonLanguage` implement
  it), so what one layer draws and the other offers cannot drift apart.

  Nothing here knows what a keystroke means either. This component reads the
  text and the selection it is showing, asks the vim core (`../editorVim`) what
  the key does to them, and applies the answer: which mode is
  active, what a motion lands on, which pair a bracket writes and what the
  status line calls the mode are all decisions of that module, so both surfaces
  that mount this editor inherit the same behaviour without a line of their own.
  The rules behind the key table and the keyboard's way out are in
  `docs/adr-013-editor-vim-core.md`.
-->
<script lang="ts">
  import { flushSync, untrack } from "svelte";
  import {
    lineColumnAt,
    wordAt,
    type Completion,
    type EditorLanguage,
  } from "../editorLanguage";
  import { acceptsGhost, completionEdit, ghostText, layerPieces } from "../editorGhost";
  import { placePopup } from "../editorPopup";
  import {
    initialVimState,
    inserting,
    vimKeydown,
    vimStatus,
    type VimBuffer,
    type VimState,
  } from "../editorVim";
  import { focusTarget, type FocusStep } from "../focusMove";
  import type { SchemaTree } from "../types";

  const GUTTER_WIDTH = 44;
  const POPUP_MAX = 8;

  /** Everything the browser itself makes focusable, in document order. */
  const TABBABLE =
    'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]';

  let {
    text,
    language,
    schema,
    running,
    label,
    hint,
    onText,
    onRun,
    onSave,
  }: {
    text: string;
    language: EditorLanguage;
    schema: SchemaTree | null;
    running: boolean;
    /** What the textarea is, for assistive tech: "SQL script", "Python script". */
    label: string;
    /** The shortcut line drawn under the editor. */
    hint: string;
    onText: (next: string, caret: number) => void;
    onRun: (onlyLine: number | null) => void;
    /** Ctrl/⌘+S, offered by workspaces that own a file to write. */
    onSave?: () => void;
  } = $props();

  let caret = $state(0);
  let scrollTop = $state(0);
  let scrollLeft = $state(0);
  let active = $state(0);
  let input: HTMLTextAreaElement | undefined = $state();
  let frame: HTMLDivElement | undefined = $state();
  let vim = $state<VimState>(initialVimState());

  /**
   * The last text this component produced itself, as opposed to one arriving in
   * `text`. A baseline, not a subscription: a new document arrives through `text`,
   * which the reset below already depends on, so this value never has to trigger
   * anything — no `$state`, which would re-run the reset check on every text the
   * component reports. `untrack` says the first read is that deliberate capture,
   * and is also what keeps `state_referenced_locally` away.
   */
  let ownText = untrack(() => text);

  /**
   * The height the box falls back to when the frame reports none of its own — a
   * DOM with no layout, a panel that has not been laid out yet. `Infinity` reads
   * as unbounded, so the box goes below the caret line rather than nowhere, and
   * the window resize that updates it is also what makes the placement recompute.
   */
  let viewportHeight = $state(Infinity);

  const tokens = $derived(language.tokenize(text));
  const lineCount = $derived(text.split("\n").length);
  const caretLine = $derived(lineColumnAt(text, caret).line);
  const status = $derived(vimStatus(vim));
  const hintId = $derived(
    `code-editor-hint-${label.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`,
  );

  /**
   * The popup asks for completions only while a word is being written in insert
   * mode. With nothing under the caret the answer would be every keyword and
   * every name of the connection, which is a list nobody reads and a popup that
   * opens on every space; what belongs inside a literal is the language's call,
   * not the component's.
   */
  const offers = $derived<Completion[]>(
    !inserting(vim) || (wordAt(text, caret)?.word ?? "") === ""
      ? []
      : language.completionAt(text, caret, schema).slice(0, POPUP_MAX),
  );

  const suggestion = $derived(offers[active]?.label ?? null);
  const ghost = $derived(ghostText(text, caret, suggestion));
  const pieces = $derived(layerPieces(tokens, caret, ghost));
  const placement = $derived(
    placePopup({ caretLine, scrollTop, rows: offers.length, viewportHeight: frameHeight() }),
  );

  /**
   * The height the box has to fit into, read off the editor frame every time the
   * box is placed: opening a panel in the shell shrinks the frame without a window
   * resize, so a height measured once would place the box against a layout that is
   * no longer there.
   */
  function frameHeight(): number {
    const height = frame?.clientHeight ?? 0;
    return height > 0 ? height : viewportHeight;
  }

  /**
   * Another document arriving through `text` clears the core, because the
   * workspaces swap the query or the script inside one instance: a history, a
   * register or an `insertBase` left over from the document before would write
   * that document's text into this one on the next `u`, `p` or `Escape`. Only a
   * change the component did not produce resets it — its own edits travel outwards
   * as `onText` and come back through this same prop.
   */
  $effect(() => {
    if (text === ownText) return;
    ownText = text;
    vim = initialVimState();
    caret = 0;
    scrollTop = input?.scrollTop ?? 0;
    scrollLeft = input?.scrollLeft ?? 0;
    input?.setSelectionRange(0, 0);
  });

  $effect(() => {
    const body = frame;
    if (body === undefined) return;
    const measure = () => {
      const height = body.clientHeight;
      if (height > 0) viewportHeight = height;
    };
    measure();
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  });

  $effect(() => {
    if (active < offers.length) return;
    active = 0;
  });

  function edited() {
    if (input === undefined) return;
    caret = input.selectionStart;
    report(input.value, caret);
  }

  /**
   * Hands outwards a text this component produced, and keeps it, so the reset
   * above can tell the component's own edits from another document arriving in
   * `text`.
   */
  function report(next: string, at: number) {
    ownText = next;
    onText(next, at);
  }

  function scrolled() {
    if (input === undefined) return;
    scrollTop = input.scrollTop;
    scrollLeft = input.scrollLeft;
  }

  /**
   * Puts the DOM selection back after a programmatic edit. The `value` setter
   * of a textarea moves the caret to the end of the control whenever the value
   * it assigns differs from the current one, so the selection has to be
   * restored — and only once the flush has applied the new text, or
   * `setSelectionRange` runs over the old value.
   */
  function restoreCaret(start: number, end: number) {
    if (input === undefined) return;
    flushSync();
    input.focus();
    input.setSelectionRange(start, end);
  }

  /** Replace the word under the caret with the chosen completion. */
  function accept(item: Completion) {
    const edit = completionEdit(text, caret, item.label);
    if (edit === null) return;
    report(edit.text, edit.caret);
    caret = edit.caret;
    restoreCaret(edit.caret, edit.caret);
  }

  function accepted() {
    const item = offers[active];
    if (item === undefined) return false;
    accept(item);
    return true;
  }

  /**
   * The popup's own keys: it has first claim on them while it is showing, except
   * Tab, which belongs to the ghost and to `applyTab` — a box that is merely
   * offering a word must not take the indent away.
   */
  function popupKeydown(event: KeyboardEvent): boolean {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      active = (active + 1) % offers.length;
      return true;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      active = (active - 1 + offers.length) % offers.length;
      return true;
    }
    if (event.key === "Enter" && accepted()) {
      event.preventDefault();
      return true;
    }
    return false;
  }

  function buffer(): VimBuffer {
    if (input === undefined) return { text, start: caret, end: caret };
    return { text: input.value, start: input.selectionStart, end: input.selectionEnd };
  }

  function apply(next: string, start: number, end: number) {
    if (next !== text) report(next, start);
    caret = start;
    restoreCaret(start, end);
  }

  /**
   * Normal mode's Tab has to leave the editor: a control that keeps the key and
   * cannot be left moves the trap one step further in. The focus goes to the
   * neighbour in the document's own tab order among the controls the browser is
   * actually rendering — a control inside a hidden workspace slot cannot take it
   * and `focus()` on one fails silently — and the key is taken only when the focus
   * really moved, so Tab is never a keystroke the editor swallows without leaving.
   */
  function leaveEditor(step: FocusStep): boolean {
    if (input === undefined) return false;
    const controls = [...document.querySelectorAll<HTMLElement>(TABBABLE)].filter(
      (element) => element.tabIndex >= 0 && element.closest("[hidden]") === null,
    );
    const target = focusTarget(controls.indexOf(input), controls.length, step);
    const next = target === null ? undefined : controls[target];
    if (next === undefined) return false;
    next.focus();
    return document.activeElement === next;
  }

  function onKeydown(event: KeyboardEvent) {
    if ((event.ctrlKey || event.metaKey) && !event.shiftKey && event.key === "s") {
      if (onSave !== undefined) {
        event.preventDefault();
        onSave();
      }
      return;
    }
    if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
      event.preventDefault();
      onRun(event.shiftKey ? lineColumnAt(text, caret).line : null);
      return;
    }
    if (acceptsGhost({ key: event.key, shift: event.shiftKey }, ghost)) {
      event.preventDefault();
      accepted();
      return;
    }
    if (offers.length > 0 && popupKeydown(event)) return;
    const answer = vimKeydown(vim, buffer(), {
      key: event.key,
      ctrl: event.ctrlKey,
      meta: event.metaKey,
      shift: event.shiftKey,
      alt: event.altKey,
    });
    vim = answer.state;
    if (answer.focus !== null) {
      if (leaveEditor(answer.focus)) event.preventDefault();
      return;
    }
    if (!answer.handled) return;
    event.preventDefault();
    apply(answer.text, answer.start, answer.end);
  }
</script>

<div class="code-editor" class:is-running={running} aria-busy={running}>
  <div class="code-editor__gutter" style:width={`${GUTTER_WIDTH}px`} aria-hidden="true">
    <div class="code-editor__gutter-inner" style:transform={`translateY(${-scrollTop}px)`}>
      {#each Array.from({ length: lineCount }, (_, index) => index + 1) as number (number)}
        <div class="code-editor__line-number" class:is-active={number === caretLine}>
          {number}
        </div>
      {/each}
    </div>
  </div>

  <div class="code-editor__body" bind:this={frame}>
    <pre class="code-editor__layer code-editor__layer--highlight" aria-hidden="true"
      ><span style:transform={`translate(${-scrollLeft}px, ${-scrollTop}px)`}>{#each pieces as piece (piece.key)}<span
          class={`code-token code-token--${piece.kind}`}>{piece.text}</span
        >{/each}</span
      ></pre
    >

    <textarea
      bind:this={input}
      class="code-editor__layer code-editor__layer--input"
      spellcheck="false"
      autocomplete="off"
      autocapitalize="off"
      aria-label={label}
      aria-describedby={hintId}
      value={text}
      oninput={edited}
      onscroll={scrolled}
      onkeydown={onKeydown}
      onclick={() => (caret = input?.selectionStart ?? caret)}
    ></textarea>

    {#if offers.length > 0}
      <div
        class="code-editor__popup"
        style:top={`${placement.top}px`}
        style:max-height={`${placement.maxHeight}px`}
        role="listbox"
        aria-label="Completions"
      >
        {#each offers as item, index (item.label)}
          <button
            class="code-editor__offer"
            class:is-active={index === active}
            role="option"
            aria-selected={index === active}
            type="button"
            tabindex="-1"
            onmousedown={(event) => {
              event.preventDefault();
              accept(item);
            }}
          >
            <span class="code-editor__offer-label">{item.label}</span>
            {#if item.detail !== undefined}
              <span class="code-editor__offer-detail">{item.detail}</span>
            {/if}
          </button>
        {/each}
      </div>
    {/if}
  </div>
</div>

<p id={hintId} class="code-editor__hint">
  <span class="code-editor__mode" class:is-insert={inserting(vim)} role="status" aria-live="polite"
    >{status}</span
  >
  {hint}
</p>

<style>
  .code-editor {
    display: flex;
    min-height: 0;
    height: 100%;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    overflow: hidden;
  }

  .code-editor.is-running {
    border-color: var(--accent);
  }

  .code-editor__gutter {
    flex: none;
    padding: 10px 8px 10px 0;
    border-right: 1px solid var(--border);
    background: var(--bg-sidebar);
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    overflow: hidden;
    text-align: right;
    user-select: none;
  }

  .code-editor__gutter-inner {
    line-height: 20px;
  }

  .code-editor__line-number {
    height: 20px;
  }

  .code-editor__line-number.is-active {
    color: var(--text-secondary);
  }

  .code-editor__body {
    position: relative;
    flex: 1;
    min-width: 0;
  }

  /* The two layers must agree on every metric that moves a glyph, so they share
     one class and neither may add a font, padding or wrapping of its own. */
  .code-editor__layer {
    margin: 0;
    padding: 10px 12px;
    border: 0;
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    line-height: 20px;
    letter-spacing: normal;
    tab-size: 2;
    /* One visual row per logical line, and never a soft wrap: the gutter counts
       lines by newline, and the popup's vertical position is a multiple of the
       line height. A wrapped line would make both of them wrong. */
    white-space: pre;
  }

  .code-editor__layer--highlight {
    position: absolute;
    inset: 0;
    overflow: hidden;
    color: var(--code-identifier);
    pointer-events: none;
  }

  .code-editor__layer--input {
    position: relative;
    display: block;
    width: 100%;
    height: 100%;
    min-height: 120px;
    resize: none;
    overflow: auto;
    background: transparent;
    color: transparent;
    caret-color: var(--accent);
  }

  .code-editor__layer--input::selection {
    background: var(--accent-pressed);
  }

  .code-token--keyword {
    color: var(--code-keyword);
  }

  .code-token--string {
    color: var(--code-string);
  }

  .code-token--number {
    color: var(--code-number);
  }

  .code-token--comment {
    color: var(--code-comment);
    font-style: italic;
  }

  .code-token--punctuation {
    color: var(--code-punctuation);
  }

  .code-token--builtin {
    color: var(--code-function);
  }

  .code-token--ghost {
    color: var(--text-muted);
  }

  .code-editor__popup {
    position: absolute;
    left: 12px;
    z-index: 5;
    min-width: 220px;
    overflow-y: auto;
    background: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
  }

  .code-editor__offer {
    display: flex;
    gap: 8px;
    align-items: center;
    height: 26px;
    width: 100%;
    padding: 0 10px;
    border: 0;
    background: transparent;
    color: var(--text-primary);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    text-align: left;
    cursor: pointer;
  }

  .code-editor__offer.is-active {
    background: var(--surface-selected);
  }

  .code-editor__offer-label {
    flex: none;
  }

  .code-editor__offer-detail {
    color: var(--text-muted);
    font-family: var(--font-ui);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .code-editor__hint {
    margin: 6px 0 0;
    color: var(--text-muted);
    font-size: var(--font-size-body);
  }

  .code-editor__mode {
    display: inline-block;
    margin-right: 6px;
    padding: 0 6px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--surface-elevated);
    color: var(--text-secondary);
    font-family: var(--font-code);
    font-weight: var(--font-weight-strong);
    letter-spacing: 0.04em;
  }

  .code-editor__mode.is-insert {
    border-color: var(--accent);
    color: var(--text-primary);
  }
</style>
