<!--
  The code editing surface: a textarea whose text is transparent over a coloured
  copy of itself, plus the completion popup and the gutter.

  The overlay is the only way to colour code inside a native textarea, and it
  only works if both layers have identical box metrics. That is why the textarea
  and the highlight layer share one class instead of each declaring their own
  font, padding and wrapping: two rule sets that only look the same are two rule
  sets that will stop looking the same the next time someone edits one of them.

  Nothing here knows SQL or Python: what colour a token gets, what the popup
  offers and where a word starts live behind the `language` prop, whose
  contract is `../editorLanguage` (`sqlLanguage` and `pythonLanguage` implement
  it), so what one layer draws and the other offers cannot drift apart.
-->
<script lang="ts">
  import { flushSync } from "svelte";
  import {
    lineColumnAt,
    replaceRange,
    wordAt,
    type Completion,
    type EditorLanguage,
  } from "../editorLanguage";
  import { applyTab } from "../editorTab";
  import type { SchemaTree } from "../types";

  /**
   * The height of one line, in pixels. The gutter and the popup are positioned by
   * multiplying a line index by this, and the editor's own `line-height` is set to
   * the same value below. Two numbers that must agree cannot both live in TS, so
   * this one is the copy CSS follows.
   */
  const LINE_HEIGHT = 20;
  const GUTTER_WIDTH = 44;
  const POPUP_MAX = 8;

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
  let dismissedAt = $state(-1);
  let input: HTMLTextAreaElement | undefined = $state();

  const tokens = $derived(language.tokenize(text));
  const lineCount = $derived(text.split("\n").length);
  const caretLine = $derived(lineColumnAt(text, caret).line);
  const hintId = $derived(
    `code-editor-hint-${label.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`,
  );

  /**
   * The popup asks for completions only while a word is being written. With
   * nothing under the caret the answer would be every keyword and every name of
   * the connection, which is a list nobody reads and a popup that opens on
   * every space; what belongs inside a literal is the language's call, not the
   * component's.
   */
  const offers = $derived<Completion[]>(
    caret === dismissedAt || (wordAt(text, caret)?.word ?? "") === ""
      ? []
      : language.completionAt(text, caret, schema).slice(0, POPUP_MAX),
  );

  /**
   * The popup follows the caret's line by arithmetic, not by measuring the DOM.
   * It sits on the text column's left edge because that edge is known without
   * measuring, and a bar under the line being written reads as belonging to it.
   */
  const popupTop = $derived(LINE_HEIGHT * (caretLine - 1) - scrollTop + 4);

  $effect(() => {
    if (active < offers.length) return;
    active = 0;
  });

  function edited() {
    if (input === undefined) return;
    caret = input.selectionStart;
    dismissedAt = -1;
    onText(input.value, caret);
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
    const found = wordAt(text, caret);
    if (found === null) return;
    const at = found.start + item.label.length;
    onText(replaceRange(text, found.start, caret, item.label), at);
    caret = at;
    dismissedAt = -1;
    restoreCaret(at, at);
  }

  function accepted() {
    const item = offers[active];
    if (item === undefined) return false;
    accept(item);
    return true;
  }

  /**
   * Tab indents and Shift+Tab outdents the selection (or inserts at the caret).
   * The tab is written through the same `onText` channel as typing, so the
   * highlight layer and the textarea never disagree about the text.
   */
  function indentAtCaret(outdent: boolean) {
    if (input === undefined) return;
    const edit = applyTab(input.value, input.selectionStart, input.selectionEnd, outdent);
    caret = edit.start;
    dismissedAt = -1;
    onText(edit.text, edit.start);
    restoreCaret(edit.start, edit.end);
  }

  function onKeydown(event: KeyboardEvent) {
    if ((event.ctrlKey || event.metaKey) && !event.shiftKey && event.key === "s") {
      if (onSave !== undefined) {
        event.preventDefault();
        onSave();
      }
      return;
    }
    if (event.key === "Escape") {
      // A first Escape closes the popup; with nothing to close it is the way
      // out of the editor, so Tab goes back to moving focus.
      if (offers.length > 0) {
        dismissedAt = caret;
        return;
      }
      input?.blur();
      return;
    }
    if (offers.length > 0) {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        active = (active + 1) % offers.length;
        return;
      }
      if (event.key === "ArrowUp") {
        event.preventDefault();
        active = (active - 1 + offers.length) % offers.length;
        return;
      }
      if (event.key === "Enter" || (event.key === "Tab" && !event.shiftKey)) {
        if (accepted()) event.preventDefault();
        return;
      }
    }
    if (event.key === "Tab") {
      event.preventDefault();
      indentAtCaret(event.shiftKey);
      return;
    }
    if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
      event.preventDefault();
      onRun(event.shiftKey ? lineColumnAt(text, caret).line : null);
    }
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

  <div class="code-editor__body">
    <pre class="code-editor__layer code-editor__layer--highlight" aria-hidden="true"
      ><span style:transform={`translate(${-scrollLeft}px, ${-scrollTop}px)`}>{#each tokens as token (token.start)}<span
          class={`code-token code-token--${token.kind}`}>{token.text}</span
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
        style:top={`${popupTop}px`}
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

<p id={hintId} class="code-editor__hint">{hint}</p>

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

  .code-editor__popup {
    position: absolute;
    left: 12px;
    z-index: 5;
    min-width: 220px;
    max-height: 200px;
    overflow-y: auto;
    background: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
  }

  .code-editor__offer {
    display: flex;
    gap: 8px;
    align-items: baseline;
    width: 100%;
    padding: 4px 10px;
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
</style>
