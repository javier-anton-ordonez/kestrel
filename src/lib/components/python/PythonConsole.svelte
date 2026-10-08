<!--
  The output half of the Python workspace: a log of what the runner printed,
  wired to the Tauri events of KES-12.

  The lines and the running flag are bindable rather than owned, because the
  workspace is what starts and stops a run: it clears the console when it asks
  for one and marks the run failed when the invoke itself is refused, while
  this component is the only one that hears `python://start|output|exit`. One
  writer per fact, and the state ends up in one place either way.
-->
<script lang="ts">
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { onDestroy, onMount } from "svelte";
  import { appendLine, consoleStatus, type ConsoleLine } from "../../pythonConsole";

  interface OutputPayload {
    stream: "stdout" | "stderr";
    line: string;
  }
  interface StartPayload {
    pid: number;
  }
  interface ExitPayload {
    code: number;
  }

  let {
    lines = $bindable<ConsoleLine[]>([]),
    running = $bindable(false),
  }: {
    lines?: ConsoleLine[];
    running?: boolean;
  } = $props();

  let pid = $state<number | null>(null);
  let exitCode = $state<number | null>(null);
  let consoleEl = $state<HTMLDivElement | null>(null);
  let unlisteners: UnlistenFn[] = [];
  let disposed = false;

  async function wireEvents() {
    const [onOutput, onStart, onExit] = await Promise.all([
      listen<OutputPayload>("python://output", (event) => {
        lines = appendLine(lines, { stream: event.payload.stream, text: event.payload.line });
      }),
      listen<StartPayload>("python://start", (event) => {
        pid = event.payload.pid;
        exitCode = null;
        running = true;
      }),
      listen<ExitPayload>("python://exit", (event) => {
        pid = null;
        running = false;
        exitCode = event.payload.code;
        lines = appendLine(lines, {
          stream: "system",
          text: `Script exited with code ${event.payload.code}`,
        });
      }),
    ]);
    if (disposed) {
      onOutput();
      onStart();
      onExit();
      return;
    }
    unlisteners = [onOutput, onStart, onExit];
  }

  onMount(() => {
    void wireEvents();
  });

  onDestroy(() => {
    disposed = true;
    for (const unlisten of unlisteners) unlisten();
    unlisteners = [];
  });

  $effect(() => {
    if (consoleEl !== null) consoleEl.scrollTop = consoleEl.scrollHeight;
  });

  const status = $derived(consoleStatus(running, pid, exitCode));
</script>

<section class="py-console" aria-label="Script console">
  <header class="py-console__head">
    <span class="py-console__title">Console</span>
    <span class="py-console__status" class:is-error={status.failed}>{status.text}</span>
  </header>
  <div class="py-console__body" role="log" bind:this={consoleEl}>
    {#if lines.length === 0}
      <p class="py-console__empty">Script output will appear here.</p>
    {/if}
    {#each lines as line, index (index)}
      <div class="py-line py-line--{line.stream}">{line.text}</div>
    {/each}
  </div>
</section>

<style>
  .py-console {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    overflow: hidden;
  }

  .py-console__head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex: none;
    padding: 6px 10px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-sidebar);
    user-select: none;
  }

  .py-console__title {
    font-size: var(--font-size-body);
    font-weight: var(--font-weight-strong);
  }

  .py-console__status {
    color: var(--text-muted);
    font-family: var(--font-code);
    font-size: var(--font-size-body);
  }

  .py-console__status.is-error {
    color: var(--error-text);
  }

  .py-console__body {
    flex: 1;
    min-height: 0;
    padding: 8px 10px;
    overflow-y: auto;
    font-family: var(--font-code);
    font-size: var(--font-size-body);
    line-height: 1.5;
  }

  .py-console__empty {
    margin: 0;
    color: var(--text-muted);
    font-style: italic;
  }

  .py-line {
    padding: 1px 0;
    white-space: pre-wrap;
    word-break: break-word;
  }

  .py-line--stdout {
    color: var(--text-secondary);
  }

  .py-line--stderr {
    color: var(--error-text);
  }

  .py-line--system {
    color: var(--text-muted);
  }
</style>
