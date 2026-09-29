<script lang="ts">
  // Python "serverless": editor, real-time console (Tauri events) and the
  // Run/Stop control. It fills the Python workspace of the shell, so the rail
  // — not a modal — decides when it is on screen.

  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { onDestroy, onMount } from "svelte";
  import LineIcon from "../LineIcon.svelte";

  interface OutputPayload {
    stream: "stdout" | "stderr";
    line: string;
  }
  interface ExitPayload {
    code: number;
  }
  interface StartPayload {
    pid: number;
  }

  type ConsoleStream = "stdout" | "stderr" | "system";

  interface ConsoleLine {
    stream: ConsoleStream;
    text: string;
  }

  const DEFAULT_SCRIPT = `# Kestrel · Python serverless
# Accede a tus conexiones vía el helper 'kestrel' (ver docs/adr-003).
import kestrel

for conn in kestrel.connections():
    print(conn["name"], "→", conn["engine"])

# SQLite funciona siempre (driver stdlib):
# db = kestrel.sqlite("/ruta/a/mi.db")
# print(db.query("SELECT * FROM mi_tabla LIMIT 5"))
`;

  const MAX_CONSOLE_LINES = 5000;

  let script = $state(DEFAULT_SCRIPT);
  let lines = $state<ConsoleLine[]>([]);
  let running = $state(false);
  let exitCode = $state<number | null>(null);
  let pid = $state<number | null>(null);
  let consoleEl = $state<HTMLDivElement | null>(null);

  let unlisteners: UnlistenFn[] = [];

  function pushLine(stream: ConsoleStream, text: string) {
    lines = [...lines, { stream, text }];
    if (lines.length > MAX_CONSOLE_LINES) {
      lines = lines.slice(lines.length - MAX_CONSOLE_LINES);
    }
  }

  async function wireEvents() {
    const out = await listen<OutputPayload>("python://output", (e) => {
      pushLine(e.payload.stream, e.payload.line);
    });
    const start = await listen<StartPayload>("python://start", (e) => {
      pid = e.payload.pid;
      running = true;
    });
    const exit = await listen<ExitPayload>("python://exit", (e) => {
      pid = null;
      running = false;
      exitCode = e.payload.code;
      pushLine("system", `proceso terminado con código ${e.payload.code}`);
    });
    unlisteners = [out, start, exit];
  }

  async function runScript() {
    lines = [];
    exitCode = null;
    pid = null;
    running = true;
    try {
      await invoke("run_python_script", { script });
    } catch (err) {
      running = false;
      pushLine("system", String(err));
    }
  }

  async function stopScript() {
    try {
      const stopped = await invoke<boolean>("stop_python");
      if (!stopped) {
        pushLine("system", "no hay ningún script en ejecución");
      }
    } catch (err) {
      pushLine("system", String(err));
    }
  }

  onMount(() => {
    wireEvents();
  });

  onDestroy(() => {
    for (const unlisten of unlisteners) {
      unlisten();
    }
  });

  $effect(() => {
    if (consoleEl) {
      consoleEl.scrollTop = consoleEl.scrollHeight;
    }
  });

  const statusText = $derived(
    running
      ? pid !== null
        ? `en ejecución (PID ${pid})`
        : "en ejecución…"
      : exitCode !== null
        ? exitCode === 0
          ? "terminado · código 0"
          : `error · código ${exitCode}`
        : "listo",
  );
</script>

<section class="pyp-panel" aria-label="Python scripts">
  <header class="pyp-header">
    <div class="pyp-title">
      <LineIcon name="terminal" />
      Python scripts
    </div>
    <div class="pyp-status" class:is-error={exitCode !== null && exitCode !== 0}>
      <span class="pyp-dot" class:is-running={running}></span>
      {statusText}
    </div>
  </header>

  <textarea
    class="pyp-editor"
    spellcheck="false"
    placeholder="# Escribe aquí tu script Python…"
    aria-label="Editor de scripts Python"
    bind:value={script}
  ></textarea>

  <div class="pyp-toolbar">
    <button class="pyp-btn pyp-btn-primary" type="button" disabled={running} onclick={runScript}>
      <LineIcon name="play" />
      Run
    </button>
    <button class="pyp-btn pyp-btn-secondary" type="button" disabled={!running} onclick={stopScript}>
      <span class="pyp-stop-icon"></span>
      Stop
    </button>
  </div>

  <div class="pyp-console-wrap">
    <div class="pyp-console" bind:this={consoleEl}>
      {#if lines.length === 0}
        <div class="pyp-console-empty">La salida del script aparecerá aquí.</div>
      {/if}
      {#each lines as line, i (i)}
        <div class="pyp-line pyp-line-{line.stream}">{line.text}</div>
      {/each}
    </div>
  </div>
</section>

<style>
  .pyp-panel {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    background: var(--bg);
  }

  .pyp-header {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-shrink: 0;
    padding: 0 12px;
    height: 38px;
    background: var(--bg-sidebar);
    border-bottom: 1px solid var(--divider);
    user-select: none;
  }

  .pyp-title {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    color: var(--text-primary);
  }

  .pyp-status {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-left: auto;
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    color: var(--text-muted);
  }
  .pyp-status.is-error {
    color: var(--error);
  }

  .pyp-dot {
    width: 6px;
    height: 6px;
    border-radius: 999px;
    background: var(--text-disabled);
  }
  .pyp-dot.is-running {
    background: var(--success);
    box-shadow: 0 0 0 3px rgba(25, 184, 107, 0.18);
  }

  .pyp-editor {
    flex: 1;
    min-height: 160px;
    width: 100%;
    padding: 12px 14px;
    resize: none;
    border: none;
    border-bottom: 1px solid var(--divider);
    border-radius: 0;
    outline: none;
    background: var(--bg);
    color: var(--text-primary);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    line-height: 1.55;
    tab-size: 2;
    caret-color: var(--accent);
  }
  .pyp-editor:focus-visible {
    outline: none;
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .pyp-editor::placeholder {
    color: var(--text-disabled);
  }

  .pyp-toolbar {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
    padding: 10px 12px;
    border-bottom: 1px solid var(--divider);
  }

  .pyp-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    height: 28px;
    padding: 0 12px;
    border-radius: var(--radius-md);
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
    cursor: pointer;
    transition:
      background-color var(--transition),
      border-color var(--transition),
      color var(--transition);
  }
  .pyp-btn:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .pyp-btn-primary {
    background: var(--accent);
    border: 1px solid var(--accent);
    color: #ffffff;
  }
  .pyp-btn-primary:hover:not(:disabled) {
    background: var(--accent-hover);
    border-color: var(--accent-hover);
  }
  .pyp-btn-primary:active:not(:disabled) {
    background: var(--accent-pressed);
    border-color: var(--accent-pressed);
  }

  .pyp-btn-secondary {
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--text-secondary);
  }
  .pyp-btn-secondary:hover:not(:disabled) {
    background: var(--surface-hover);
    border-color: var(--border-strong);
    color: var(--text-primary);
  }

  .pyp-stop-icon {
    width: 9px;
    height: 9px;
    border-radius: 2px;
    background: currentColor;
  }

  .pyp-console-wrap {
    flex: 1;
    min-height: 0;
    padding: 10px 12px 12px;
  }

  .pyp-console {
    height: 100%;
    overflow-y: auto;
    padding: 10px 12px;
    background: var(--bg-topbar);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    line-height: 1.5;
  }

  .pyp-console-empty {
    color: var(--text-disabled);
    font-style: italic;
  }

  .pyp-line {
    white-space: pre-wrap;
    word-break: break-word;
    padding: 1px 0;
  }
  .pyp-line-stdout {
    color: var(--text-secondary);
  }
  .pyp-line-stderr {
    color: var(--error);
  }
  .pyp-line-system {
    color: var(--text-muted);
  }
</style>
