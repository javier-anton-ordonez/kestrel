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

  The box shows a fixed window of its list — eight rows, the height it has
  always had — while it holds up to fifty offers and scrolls the rest under
  them: the wheel moves the list without touching the selection, the arrows walk
  the whole of it and the row they land on is asked to stay in view, so the cap
  bounds the list and never what the reader can reach.

  The editor can also be one document of a language server, which is the `lsp`
  prop's decision and not this component's: the prop names the document, and what
  the component does with it is tell the server what the text and the caret are,
  paint the status line and the diagnostics it is handed, and merge the two
  completion sources in the popup. Where the positions, the merge and the
  underline come from is `../lspPositions`, `../lspCompletion`,
  `../lspDiagnostics` and `../lspStatus`; with no prop none of it runs and the
  editor stays the one it was.
-->
<script lang="ts">
  import { flushSync, onDestroy, onMount, untrack, type Snippet } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { lspClose, lspCompletion, lspOpen, lspStop, type LspStatus } from "../api";
  import type { HelpEntry } from "../editorHelp";
  import {
    lineColumnAt,
    opensCompletionAt,
    type Completion,
    type EditorLanguage,
  } from "../editorLanguage";
  import {
    GHOST_KIND,
    acceptsGhost,
    completionEdit,
    ghostText,
    layerPieces,
  } from "../editorGhost";
  import { popupOffers, serverCompletions } from "../lspCompletion";
  import { markUnderlined, underlineRanges } from "../lspDiagnostics";
  import { fromLspPosition, toLspPosition } from "../lspPositions";
  import { lspStatusDetail, lspStatusText } from "../lspStatus";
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

  /** The most offers the box holds: a bound on the list, never on what is reachable. */
  const POPUP_LIMIT = 50;

  /** How many rows of the list are on screen at once; the rest scroll under them. */
  const POPUP_VISIBLE_ROWS = 8;

  /**
   * How long the editor waits before telling the language server about the
   * document. A keystroke, a paste and a whole re-typed line all arrive as many
   * `text` changes, and only the last one describes the document that is there;
   * waiting collapses them into one message. It is also the wait before asking
   * for completions, so a burst of typing asks the server once.
   */
  const LSP_DELAY = 120;

  /** Everything the browser itself makes focusable, in document order. */
  const TABBABLE =
    'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]';

  let {
    text,
    language,
    schema,
    running,
    label,
    help,
    statusExtra,
    onText,
    onRun,
    onSave,
    lsp,
  }: {
    text: string;
    language: EditorLanguage;
    schema: SchemaTree | null;
    running: boolean;
    /** What the textarea is, for assistive tech: "SQL script", "Python script". */
    label: string;
    /** The controls the status line's `?` icon reveals, from `../editorHelp`. */
    help: HelpEntry[];
    /** Controls the workspace parks on the status line, right of the LSP zone. */
    statusExtra?: Snippet;
    onText: (next: string, caret: number) => void;
    onRun: (onlyLine: number | null) => void;
    /** Ctrl/⌘+S, offered by workspaces that own a file to write. */
    onSave?: () => void;
    /** The language-server document this editor owns, when it has one. Absent
     *  (or `null`) leaves the component on the language's own completions and
     *  off the IPC bridge entirely. */
    lsp?: { language: string; uri: string } | null;
  } = $props();

  let helpOpen = $state(false);

  let caret = $state(0);
  let focused = $state(false);
  let scrollTop = $state(0);
  let scrollLeft = $state(0);
  let active = $state(0);
  let input: HTMLTextAreaElement | undefined = $state();
  let frame: HTMLDivElement | undefined = $state();
  let popupBox: HTMLDivElement | undefined = $state();
  let vim = $state<VimState>(initialVimState());
  let lspStatusState = $state<LspStatus | null>(null);
  let lspServer = $state<Completion[]>([]);
  let lspOwn = $state<Completion[]>([]);
  let diagnostics = $state<unknown[]>([]);
  let unlisteners: UnlistenFn[] = [];
  let disposed = false;
  let generation = 0;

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
  const labelSlug = $derived(label.toLowerCase().replace(/[^a-z0-9]+/g, "-"));
  const hintId = $derived(`code-editor-hint-${labelSlug}`);
  const helpId = $derived(`code-editor-help-${labelSlug}`);

  /**
   * The popup asks for completions while a word is being written in insert mode
   * and the instant the caret sits on a dot — which is when Python answers with
   * the members of `db` or `kestrel` and SQL with the columns of a table, and
   * the caret has no word under it there. SQL adds three moments of its own,
   * which it states through `completionOpensAt`: right after a table keyword,
   * where only the tables of the connection are offered; the moment a
   * focused editor holds an empty buffer, where the common statement starts
   * are; and inside a SELECT's selection list, where the columns of the
   * statement's own tables lead. Anywhere else, on an ordinary space, the
   * answer would be every keyword and every name of the connection, a list
   * nobody reads and a box that opens on every keystroke; what belongs inside
   * a literal is the language's call, not the component's.
   */
  const opens = $derived(
    opensCompletionAt(text, caret) || language.completionOpensAt?.(text, caret, focused) === true,
  );

  const offers = $derived<Completion[]>(
    !inserting(vim) || !opens
      ? []
      : popupOffers(
          { alive: lspStatusState?.state === "running", server: lspServer, own: lspOwn },
          language.completionAt(text, caret, schema),
          POPUP_LIMIT,
        ),
  );

  const suggestion = $derived(offers[active]?.label ?? null);
  const ghost = $derived(ghostText(text, caret, suggestion));
  const pieces = $derived(
    markUnderlined(layerPieces(tokens, caret, ghost), underlineRanges(text, diagnostics)),
  );
  const lspDocument = $derived(lsp ?? null);
  const lspText = $derived(lspDocument === null ? null : lspStatusText(lspStatusState));
  const lspDetail = $derived(lspDocument === null ? null : lspStatusDetail(lspStatusState));
  const diagnosticLines = $derived(shownDiagnostics(text, diagnostics));
  const placement = $derived(
    placePopup({
      caretLine,
      scrollTop,
      rows: Math.min(offers.length, POPUP_VISIBLE_ROWS),
      viewportHeight: frameHeight(),
    }),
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

  /** One diagnostic as the list under the editor shows it. */
  interface DiagnosticLine {
    key: string;
    /** The 1-based line the complaint sits on. */
    line: number;
    message: string;
  }

  /**
   * The diagnostics the server sent, as lines a reader can act on.
   *
   * The payload is the server's own JSON, arriving over an event: a diagnostic
   * without a message or without a usable start position is dropped rather than
   * printed as a blank line or pointed at a line that does not exist.
   */
  function shownDiagnostics(text: string, diagnostics: unknown[]): DiagnosticLine[] {
    const shown: DiagnosticLine[] = [];
    diagnostics.forEach((diagnostic, index) => {
      if (typeof diagnostic !== "object" || diagnostic === null) return;
      const { message, range } = diagnostic as { message?: unknown; range?: unknown };
      if (typeof message !== "string" || message === "") return;
      if (typeof range !== "object" || range === null) return;
      const start = (range as { start?: unknown }).start;
      if (typeof start !== "object" || start === null) return;
      const { line, character } = start as { line?: unknown; character?: unknown };
      if (typeof line !== "number" || typeof character !== "number") return;
      shown.push({
        key: `${index}:${line}:${character}`,
        line: lineColumnAt(text, fromLspPosition(text, { line, character })).line,
        message,
      });
    });
    return shown;
  }

  /**
   * The status and diagnostics the bridge publishes while this editor is open.
   *
   * One listener serves every editor, so each payload is filtered down to the
   * language — and, for diagnostics, the document — this editor owns; without
   * that filter an SQL panel would paint a Python server's complaint.
   *
   * The document is the one the editor holds when the event arrives, not the one
   * it was wired with: a workspace swaps the query or the script inside a single
   * instance, and a listener that kept the document it was opened with would drop
   * every message about the document now on screen.
   */
  async function wireEvents() {
    const [onStatus, onDiagnostics] = await Promise.all([
      listen<{ language: string; status: LspStatus }>("lsp://status", (event) => {
        const target = lspDocument;
        if (target === null || event.payload.language !== target.language) return;
        lspStatusState = event.payload.status;
      }),
      listen<{ language: string; uri: string; diagnostics: unknown[] }>(
        "lsp://diagnostics",
        (event) => {
          const target = lspDocument;
          if (target === null || event.payload.language !== target.language) return;
          if (event.payload.uri !== target.uri) return;
          diagnostics = event.payload.diagnostics;
        },
      ),
    ]);
    if (disposed) {
      onStatus();
      onDiagnostics();
      return;
    }
    unlisteners = [onStatus, onDiagnostics];
  }

  /** Tell the server this document's text, and paint what it says about itself.
   *  A refused call is no server behind this editor: the line says so and the
   *  language's own completions keep the caret, which is the honest fallback. */
  async function openDocument(target: { language: string; uri: string }, content: string) {
    try {
      const reported = await lspOpen(target.language, target.uri, content);
      if (disposed) return;
      lspStatusState = reported;
    } catch {
      lspStatusState = { state: "noServer" };
    }
  }

  /**
   * Ask for completions at the caret and keep what came back.
   *
   * `wanted` is the generation the answer belongs to: several requests can be in
   * flight while the user types, and an answer to an older caret would move the
   * popup under a word it was not asked about. A refused request is not an error
   * to show — it drops the server's contribution and leaves the language's own
   * list under the caret, which is what the editor did before it had a server.
   */
  async function complete(
    target: { language: string; uri: string },
    content: string,
    at: number,
    wanted: number,
  ) {
    try {
      const position = toLspPosition(content, at);
      const reply = await lspCompletion(
        target.language,
        target.uri,
        content,
        position.line,
        position.character,
      );
      if (disposed || wanted !== generation) return;
      lspServer = serverCompletions(reply.server);
      lspOwn = serverCompletions(reply.own);
      lspStatusState = reply.status;
    } catch {
      lspServer = [];
      lspOwn = [];
    }
  }

  /** Close the document and end the server, in that order. Both are cleanup: a
   *  failure leaves the process to end with the app, so it is not reported. */
  async function releaseServer(target: { language: string; uri: string }) {
    await lspClose(target.language, target.uri).catch(() => undefined);
    await lspStop(target.language).catch(() => undefined);
  }

  /** The document the server holds from this editor, as opposed to the one the
   *  prop names now: the pair is what says which document a change has to hand
   *  back. */
  let opened: { language: string; uri: string } | null = null;

  /**
   * Hand the previous document's slot back — and end the session of a language
   * the editor has left — when the editor is pointed at another document.
   *
   * The server keeps every document it was told to open until it is told to close
   * it, so the one that just left the screen would otherwise sit there for the
   * life of the server. Its diagnostics go with it: they belong to that document,
   * and a complaint painted over the new one is a lie the reader cannot tell from
   * a real one. A genuine change of language also ends the server of the language
   * left behind, because that server is the one holding the document and a session
   * kept for a panel that no longer shows it is a process nobody asked for. The
   * close is cleanup, so a refusal is swallowed; and this body runs on a change of
   * document, never on a teardown, which is what keeps the unmount path's close
   * the only one for the document on screen. The two completion lists go with
   * it as well: an offer that belongs to the document that just left is not an
   * offer for the one now on screen, and while the server is alive its list is
   * the whole popup.
   */
  $effect(() => {
    const target = lspDocument;
    const previous = opened;
    opened = target;
    if (previous === null) return;
    if (target !== null && target.uri === previous.uri && target.language === previous.language) {
      return;
    }
    diagnostics = [];
    lspServer = [];
    lspOwn = [];
    void lspClose(previous.language, previous.uri).catch(() => undefined);
    if (target !== null && target.language !== previous.language) {
      void lspStop(previous.language).catch(() => undefined);
    }
  });

  $effect(() => {
    const target = lspDocument;
    if (target === null) return;
    const content = text;
    const timer = setTimeout(() => void openDocument(target, content), LSP_DELAY);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const target = lspDocument;
    if (target === null) return;
    const content = text;
    const at = caret;
    generation += 1;
    const wanted = generation;
    const timer = setTimeout(() => void complete(target, content, at, wanted), LSP_DELAY);
    return () => clearTimeout(timer);
  });

  onMount(() => {
    if (lspDocument === null) return;
    void wireEvents().catch(() => undefined);
  });

  onDestroy(() => {
    disposed = true;
    for (const unlisten of unlisteners) unlisten();
    unlisteners = [];
    diagnostics = [];
    const target = lspDocument;
    if (target === null) return;
    void releaseServer(target);
  });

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

  /**
   * The row the selection sits on stays inside the window: the arrows walk a
   * list longer than the box shows, and a selection scrolled out of sight is a
   * selection the reader cannot see. `nearest` leaves a row that is already
   * visible where it is, so opening the box never moves it.
   */
  $effect(() => {
    const box = popupBox;
    const index = active;
    if (box === undefined || index >= offers.length) return;
    const row = box.querySelector<HTMLElement>(".code-editor__offer.is-active");
    row?.scrollIntoView({ block: "nearest" });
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

  /** Replace the span under the caret with the chosen completion. */
  function accept(item: Completion) {
    const edit = completionEdit(text, caret, item.label);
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
    if (acceptsGhost({ key: event.key, code: event.code, shift: event.shiftKey }, ghost)) {
      event.preventDefault();
      accepted();
      return;
    }
    if (offers.length > 0 && popupKeydown(event)) return;
    const answer = vimKeydown(vim, buffer(), {
      key: event.key,
      code: event.code,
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
          class={`code-token code-token--${piece.kind}`}
          class:is-underlined={piece.underlined && piece.kind !== GHOST_KIND}>{piece.text}</span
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
      onfocus={() => (focused = true)}
      onblur={() => (focused = false)}
      onclick={() => (caret = input?.selectionStart ?? caret)}
    ></textarea>

    {#if offers.length > 0}
      <div
        class="code-editor__popup"
        bind:this={popupBox}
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

{#if diagnosticLines.length > 0}
  <p class="code-editor__diagnostics">
    {#each diagnosticLines as item (item.key)}
      <span class="code-editor__diagnostic">Line {item.line}: {item.message}</span>
    {/each}
  </p>
{/if}

<div class="code-editor__status">
  <p id={hintId} class="code-editor__hint">
    <span class="code-editor__mode" class:is-insert={inserting(vim)} role="status" aria-live="polite"
      >{status}</span
    >
    <span class="code-editor__aside">
      {#if lspText !== null}
        <span
          class="code-editor__lsp"
          class:is-error={lspStatusState?.state === "gone"}
          title={lspDetail}>{lspText}</span
        >
      {/if}
      {@render statusExtra?.()}
      {#if help.length > 0}
        <button
          class="code-editor__help"
          type="button"
          title="Editor shortcuts"
          aria-label="Editor shortcuts"
          aria-expanded={helpOpen}
          aria-controls={helpId}
          onclick={() => (helpOpen = !helpOpen)}
          onkeydown={(event) => {
            if (event.key === "Escape") helpOpen = false;
          }}>?</button
        >
      {/if}
    </span>
  </p>
  {#if helpOpen}
    <div id={helpId} class="code-editor__help-panel">
      {#each help as entry (entry.keys)}
        <span class="code-editor__help-row">
          <kbd class="code-editor__help-keys">{entry.keys}</kbd>
          <span class="code-editor__help-what">{entry.what}</span>
        </span>
      {/each}
    </div>
  {/if}
</div>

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
    background: var(--selection-background);
    color: transparent;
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

  .code-token.is-underlined {
    text-decoration: underline;
    text-decoration-style: wavy;
    text-decoration-color: var(--error-text);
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
    display: flex;
    flex-shrink: 0;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
    min-width: 0;
    margin: 6px 0 0;
    overflow: hidden;
    color: var(--text-muted);
    font-size: var(--font-size-body);
    white-space: nowrap;
  }

  .code-editor__status {
    position: relative;
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
  }

  .code-editor__aside {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
  }

  .code-editor__lsp {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 45%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--font-code);
  }

  .code-editor__lsp.is-error {
    color: var(--error-text);
  }

  .code-editor__diagnostics {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 6px 0 0;
    color: var(--error-text);
    font-size: var(--font-size-body);
  }

  .code-editor__diagnostic {
    font-family: var(--font-code);
  }

  .code-editor__mode {
    display: inline-block;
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

  .code-editor__help {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--surface-elevated);
    color: var(--text-secondary);
    font-size: var(--font-size-small);
    font-weight: var(--font-weight-strong);
    line-height: 1;
    cursor: pointer;
  }

  .code-editor__help:hover,
  .code-editor__help[aria-expanded="true"] {
    border-color: var(--accent);
    color: var(--text-primary);
  }

  .code-editor__help-panel {
    position: absolute;
    right: 0;
    top: calc(100% + 4px);
    z-index: 30;
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: max-content;
    max-width: 100%;
    padding: 10px 12px;
    background: var(--surface-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
    color: var(--text-secondary);
    font-size: var(--font-size-body);
  }

  .code-editor__help-row {
    display: flex;
    gap: 8px;
    align-items: baseline;
  }

  .code-editor__help-keys {
    flex: none;
    color: var(--text-primary);
    font-family: var(--font-code);
    font-weight: var(--font-weight-strong);
  }

  .code-editor__help-what {
    min-width: 0;
  }
</style>
