/**
 * KES-96 spike — drive a real SQL language server over stdio and print its
 * completion answer twice: the raw LSP `result`, and the popup's own offer
 * shape translated by the production adapter (`src/lib/lspCompletion.ts`).
 *
 * Usage:
 *   node docs/spike-kes-96-evidence/probe.ts <exe> <args-json> <sql> <offset> <root-dir>
 * Example:
 *   node docs/spike-kes-96-evidence/probe.ts sql-language-server \
 *     '["up","--method","stdio"]' 'SELECT * FROM ' 14 /tmp/opencode/kes96-spike
 *
 * The child is spawned with `root-dir` as its working directory, so a project
 * `.sqllsrc.json` sitting there is picked up the way a real client would.
 */
import { spawn } from "node:child_process";
import { serverCompletions } from "../../src/lib/lspCompletion.ts";

const [exe, argsJson, sql, offsetArg, root] = process.argv.slice(2);
if (!exe || !argsJson || sql === undefined || !offsetArg || !root) {
  console.error(
    "usage: node probe.ts <exe> <args-json> <sql> <offset> <root-dir>",
  );
  process.exit(2);
}
const offset = Number(offsetArg);
const uri = `file://${root}/probe.sql`;

const child = spawn(exe, JSON.parse(argsJson) as string[], {
  cwd: root,
  stdio: ["pipe", "pipe", "pipe"],
});
child.stderr!.on("data", (chunk: Buffer) => {
  process.stderr.write(`[server stderr] ${chunk.toString()}`);
});

let buffer = Buffer.alloc(0);
const pending = new Map<number, (value: unknown) => void>();

function send(message: unknown): void {
  const body = Buffer.from(JSON.stringify(message), "utf8");
  child.stdin!.write(`Content-Length: ${body.length}\r\n\r\n`);
  child.stdin!.write(body);
}

function nextId(): number {
  return nextId.counter++;
}
nextId.counter = 1;

function request(method: string, params: unknown): Promise<unknown> {
  const id = nextId();
  const promise = new Promise<unknown>((resolve) => pending.set(id, resolve));
  send({ jsonrpc: "2.0", id, method, params });
  return promise;
}

function notify(method: string, params: unknown): void {
  send({ jsonrpc: "2.0", method, params });
}

function pump(): void {
  for (;;) {
    const headerEnd = buffer.indexOf("\r\n\r\n");
    if (headerEnd === -1) return;
    const header = buffer.subarray(0, headerEnd).toString("utf8");
    const match = /Content-Length: (\d+)/i.exec(header);
    if (match === null) {
      buffer = buffer.subarray(headerEnd + 4);
      continue;
    }
    const length = Number(match[1]);
    const start = headerEnd + 4;
    if (buffer.length < start + length) return;
    const body = buffer.subarray(start, start + length).toString("utf8");
    buffer = buffer.subarray(start + length);
    handle(JSON.parse(body));
  }
}

function handle(message: Record<string, unknown>): void {
  const id = message.id;
  if (id === undefined || message.method !== undefined) {
    if (id !== undefined && id !== null && message.method !== undefined) {
      send({ jsonrpc: "2.0", id, result: null });
    }
    return;
  }
  const resolve = pending.get(Number(id));
  if (resolve !== undefined) {
    pending.delete(Number(id));
    resolve(message.result);
  }
}

child.stdout!.on("data", (chunk: Buffer) => {
  buffer = Buffer.concat([buffer, chunk]);
  pump();
});

function positionOf(text: string, offset: number): { line: number; character: number } {
  const before = text.slice(0, offset);
  const lines = before.split("\n");
  return { line: lines.length - 1, character: lines[lines.length - 1].length };
}

function describe(label: string, result: unknown): void {
  const raw = JSON.stringify(result) ?? "null";
  const offers = serverCompletions(result);
  console.log(`== ${label}`);
  console.log(`raw result: ${raw.slice(0, 900)}${raw.length > 900 ? " …" : ""}`);
  console.log(`popup offers (${offers.length}):`);
  for (const offer of offers.slice(0, 25)) {
    console.log(`  - ${offer.label} [${offer.kind}]${offer.detail ? ` — ${offer.detail}` : ""}`);
  }
  console.log("");
}

async function main(): Promise<void> {
  const init = (await request("initialize", {
    processId: process.pid,
    clientInfo: { name: "kestrel-spike-probe", version: "0" },
    rootUri: `file://${root}`,
    rootPath: root,
    capabilities: {
      textDocument: {
        completion: { completionItem: { snippetSupport: false } },
      },
    },
  })) as Record<string, unknown>;
  console.log(`initialize: capabilities = ${JSON.stringify(init.capabilities)}`);
  notify("initialized", {});

  const text = sql;
  const position = positionOf(text, offset);
  notify("textDocument/didOpen", {
    textDocument: { uri, languageId: "sql", version: 1, text },
  });
  await new Promise((resolve) => setTimeout(resolve, 1500));

  const afterSelect = await request("textDocument/completion", {
    textDocument: { uri },
    position,
    context: { triggerKind: 1 },
  });
  describe(`completion at offset ${offset} of ${JSON.stringify(text)}`, afterSelect);

  await request("shutdown", null);
  notify("exit", null);
  setTimeout(() => child.kill(), 300).unref();
}

const watchdog = setTimeout(() => {
  console.error("TIMEOUT: no answer from the server within 30s");
  child.kill();
  process.exit(1);
}, 30_000);

main()
  .catch((error) => {
    console.error(error);
    process.exitCode = 1;
  })
  .finally(() => clearTimeout(watchdog));
