<script lang="ts">
  /* KES-12 — Python "serverless": panel overlay con editor de scripts,
     consola en tiempo real (eventos Tauri) y control Run/Stop. */

  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { onDestroy, onMount } from "svelte";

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

  let { open, onclose }: { open: boolean; onclose: () => void } = $props();

  const DEFAULT_SCRIPT = `# Kestrel · Python serverless (KES-12)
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

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && open) {
      onclose();
    }
  }

  onMount(() => {
    wireEvents();
    window.addEventListener("keydown", onKeydown);
  });

  onDestroy(() => {
    window.removeEventListener("keydown", onKeydown);
    for (const unlisten of unlisteners) {
      unlisten();
    }
  });

  // Auto-scroll de la consola al llegar líneas nuevas.
  $effect(() => {
    if (!open) return;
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

{#if open}
  <div class="pyp-backdrop" role="dialog" aria-modal="true" aria-label="Python scripts">
    <div class="pyp-panel">
      <header class="pyp-header">
        <div class="pyp-title">
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.5"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
          >
            <rect x="3" y="4" width="18" height="14" rx="2" />
            <path d="m8 9 3 2.5L8 14" />
            <path d="M12.5 14.5H16" />
          </svg>
          Python scripts
        </div>
        <div class="pyp-status" class:is-error={exitCode !== null && exitCode !== 0}>
          <span class="pyp-dot" class:is-running={running}></span>
          {statusText}
        </div>
        <button class="pyp-close" type="button" aria-label="Cerrar panel" title="Cerrar (Esc)" onclick={onclose}>
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.5"
            stroke-linecap="round"
            aria-hidden="true"
          >
            <path d="M6 6l12 12M18 6 6 18" />
          </svg>
        </button>
      </header>

      <textarea
        class="pyp-editor"
        spellcheck="false"
        placeholder="# Escribe aquí tu script Python…"
        aria-label="Editor de scripts Python"
        bind:value={script}
      ></textarea>

      <div class="pyp-toolbar">
        <button
          class="pyp-btn pyp-btn-primary"
          type="button"
          disabled={running}
          onclick={runScript}
        >
          <svg
            width="12"
            height="12"
            viewBox="0 0 24 24"
            fill="currentColor"
            aria-hidden="true"
          >
            <path d="M7 4.5v15l13-7.5-13-7.5Z" />
          </svg>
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
    </div>
  </div>
{/if}

<style>
  .pyp-backdrop {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: grid;
    place-items: center;
    padding: 24px;
    background: rgba(16, 17, 20, 0.6);
    backdrop-filter: blur(2px);
  }

  .pyp-panel {
    display: flex;
    flex-direction: column;
    width: min(780px, 100%);
    height: min(600px, 100%);
    background: var(--surface);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
    box-shadow: 0 18px 48px rgba(0, 0, 0, 0.45);
    overflow: hidden;
  }

  .pyp-header {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-shrink: 0;
    padding: 0 10px 0 14px;
    height: 38px;
    background: var(--bg-topbar);
    border-bottom: 1px solid var(--divider);
    user-select: none;
  }

  .pyp-title {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--text-primary);
  }

  .pyp-status {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-left: auto;
    font-family: var(--font-code);
    font-size: 11px;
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

  .pyp-close {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    padding: 0;
    border: none;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
    transition:
      background-color var(--transition),
      color var(--transition);
  }
  .pyp-close:hover {
    background: var(--surface-hover);
    color: var(--text-primary);
  }

  .pyp-editor {
    flex-shrink: 0;
    width: 100%;
    height: 170px;
    padding: 12px 14px;
    resize: none;
    border: none;
    border-bottom: 1px solid var(--divider);
    border-radius: 0;
    outline: none;
    background: var(--bg);
    color: var(--text-primary);
    font-family: var(--font-code);
    font-size: 12.5px;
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
    font-size: 12px;
    font-weight: 600;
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
    font-size: 12px;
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