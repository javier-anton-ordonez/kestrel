#!/usr/bin/env python3
"""Stand-in language server for the Kestrel LSP client tests (KES-51).

It is not a language server: it is the smallest process that behaves like one on
the points the client has to get right, so the integration tests run without
pylsp, pyright or any other server installed.

Usage:

    python3 fake_lsp_server.py <mode> <pidfile> <reportfile>

Modes:

- ``normal``: answers ``initialize``; after ``initialized`` it asks the client
  three things a client must answer (``workspace/configuration``,
  ``client/registerCapability`` and an unknown method, which has to come back as
  JSON-RPC ``-32601``); answers ``textDocument/didOpen`` with one diagnostic and
  ``textDocument/completion`` with one item; and on ``exit`` writes its report and
  leaves. Exit code 0 when all three of its checks were ``ok``, 2 otherwise, and
  the report says which one was ``mal: <what arrived>``.
- ``descendant``: the same as ``normal``, and before it serves it starts a
  long-lived helper (``sleep``) that inherits its process group — what a real
  server does when it forks (``pylsp`` and its plugins). The pid file then carries
  two lines, its own pid first and the helper's after, because a server that forks
  is the only way to tell whether ending the child ends the group.
- ``orphan``: the same two pids in the pid file as ``descendant``, and then the
  server dies **on its own** — exit code 3 as soon as the client opens a document,
  with nobody having asked it to leave — while the helper keeps running. This is
  the state a forked helper is left in when the direct child is already reaped
  before any shutdown arrives.
- ``mute``: reads and never answers, so what ends it is the client's startup
  timeout.
- ``slow``: writes its pid file and only then sleeps the milliseconds given as its
  fourth argument before serving, so a handshake can be made to finish in a chosen
  order against another start of the same language — the schedule a start in
  flight needs if a test is to force which one wins instead of hoping for it.
- ``die``: writes one line on stderr and exits 3 at once.
- ``refuse``: the same as ``normal``, but it answers ``textDocument/completion``
  with a JSON-RPC ``error`` (code 0, the message ``sqls`` gives when its parser
  chokes on the statement) instead of items, while the session stays alive — the
  schedule of the KES-104 capture.

The pid file is written before any protocol work, so the test can always find the
process and check that it is really gone — in ``descendant`` and ``orphan`` it
carries two lines, the server's own pid first and the helper's after. Nothing is
written anywhere else: the process can be SIGKILLed at any point and leaves no
litter behind.
"""

import json
import os
import subprocess
import sys
import time

DIAGNOSTIC_MESSAGE = "fake-kes51-diagnostic"
COMPLETION_LABEL = "fake_kestrel_item"
DIAGNOSTIC_SOURCE = "fake-lsp"
STDERR_LINE = "fake-kes51-stderr: dying on purpose"
REFUSED_COMPLETION_MESSAGE = (
    'failed parse table info, unknown node type *ast.FunctionLiteral, '
    'value "LIMIT(1000)" in "users, LIMIT(1000)"'
)
DESCENDANT_SECONDS = 300
DIES_ALONE_CODE = 3

CHECKS = (
    (
        "configuration",
        "workspace/configuration",
        {"items": [{"section": "python"}, {"section": "editor"}]},
    ),
    ("registerCapability", "client/registerCapability", {"registrations": []}),
    ("unknownMethod", "kestrel/glitch", {}),
)


def read_message(stream):
    length = None
    while True:
        line = stream.readline()
        if not line:
            return None
        line = line.strip()
        if not line:
            break
        if line.lower().startswith(b"content-length:"):
            length = int(line.split(b":", 1)[1].strip())
    if length is None:
        return None
    body = stream.read(length)
    if body is None or len(body) < length:
        return None
    return json.loads(body.decode("utf-8"))


def write_message(stream, payload):
    body = json.dumps(payload).encode("utf-8")
    header = b"Content-Length: " + str(len(body)).encode("ascii") + b"\r\n\r\n"
    stream.write(header + body)
    stream.flush()


def check(key, message):
    if key == "configuration":
        ok = message.get("result") == [None, None]
    elif key == "registerCapability":
        ok = "result" in message and message["result"] is None and "error" not in message
    else:
        error = message.get("error")
        ok = isinstance(error, dict) and error.get("code") == -32601
    return "ok" if ok else "mal: " + json.dumps(message, sort_keys=True)


def write_report(reportfile, results):
    with open(reportfile, "w") as handle:
        json.dump(results, handle, sort_keys=True)
        handle.write("\n")


def serve(out, reportfile, dies_on=None, refuse_completion=False):
    results = {key: "sin respuesta" for key, _, _ in CHECKS}
    pending = {}
    counter = 0
    while True:
        message = read_message(sys.stdin.buffer)
        if message is None:
            break
        method = message.get("method")
        if dies_on is not None and method == dies_on:
            os._exit(DIES_ALONE_CODE)
        if method == "initialize":
            write_message(
                out,
                {
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": {
                        "capabilities": {
                            "textDocumentSync": {"openClose": True, "change": 1},
                            "completionProvider": {"triggerCharacters": ["."]},
                        },
                        "serverInfo": {"name": "fake-lsp", "version": "1.0"},
                    },
                },
            )
        elif method == "initialized":
            for key, request_method, params in CHECKS:
                counter += 1
                request_id = "kestrel-check-{}".format(counter)
                pending[request_id] = key
                write_message(
                    out,
                    {
                        "jsonrpc": "2.0",
                        "id": request_id,
                        "method": request_method,
                        "params": params,
                    },
                )
        elif method == "textDocument/didOpen":
            uri = message["params"]["textDocument"]["uri"]
            write_message(
                out,
                {
                    "jsonrpc": "2.0",
                    "method": "textDocument/publishDiagnostics",
                    "params": {
                        "uri": uri,
                        "diagnostics": [
                            {
                                "range": {
                                    "start": {"line": 0, "character": 0},
                                    "end": {"line": 0, "character": 9},
                                },
                                "severity": 2,
                                "message": DIAGNOSTIC_MESSAGE,
                                "source": DIAGNOSTIC_SOURCE,
                            }
                        ],
                    },
                },
            )
        elif method == "textDocument/completion":
            if refuse_completion:
                write_message(
                    out,
                    {
                        "jsonrpc": "2.0",
                        "id": message["id"],
                        "error": {"code": 0, "message": REFUSED_COMPLETION_MESSAGE},
                    },
                )
            else:
                write_message(
                    out,
                    {
                        "jsonrpc": "2.0",
                        "id": message["id"],
                        "result": {
                            "isIncomplete": False,
                            "items": [{"label": COMPLETION_LABEL, "kind": 3}],
                        },
                    },
                )
        elif method == "shutdown":
            write_message(out, {"jsonrpc": "2.0", "id": message["id"], "result": None})
        elif method == "exit":
            break
        elif method is None and "id" in message:
            key = pending.pop(message["id"], None)
            if key is not None:
                results[key] = check(key, message)
    write_report(reportfile, results)
    return 0 if all(value == "ok" for value in results.values()) else 2


def mute():
    while True:
        if read_message(sys.stdin.buffer) is None:
            time.sleep(0.05)


def descendant(pidfile, reportfile):
    helper = subprocess.Popen(["sleep", str(DESCENDANT_SECONDS)])
    with open(pidfile, "w") as handle:
        handle.write("{}\n{}\n".format(os.getpid(), helper.pid))
    return serve(sys.stdout.buffer, reportfile)


def orphan(pidfile, reportfile):
    helper = subprocess.Popen(["sleep", str(DESCENDANT_SECONDS)])
    with open(pidfile, "w") as handle:
        handle.write("{}\n{}\n".format(os.getpid(), helper.pid))
    return serve(sys.stdout.buffer, reportfile, dies_on="textDocument/didOpen")


def slow(pidfile, reportfile, delay_ms):
    with open(pidfile, "w") as handle:
        handle.write(str(os.getpid()))
    time.sleep(delay_ms / 1000.0)
    return serve(sys.stdout.buffer, reportfile)


def main(argv):
    mode, pidfile, reportfile = argv[1], argv[2], argv[3]
    if mode == "descendant":
        return descendant(pidfile, reportfile)
    if mode == "orphan":
        return orphan(pidfile, reportfile)
    if mode == "slow":
        return slow(pidfile, reportfile, int(argv[4]))
    with open(pidfile, "w") as handle:
        handle.write(str(os.getpid()))
    if mode == "die":
        sys.stderr.write(STDERR_LINE + "\n")
        sys.stderr.flush()
        return 3
    if mode == "mute":
        mute()
        return 0
    if mode == "refuse":
        return serve(sys.stdout.buffer, reportfile, refuse_completion=True)
    return serve(sys.stdout.buffer, reportfile)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
