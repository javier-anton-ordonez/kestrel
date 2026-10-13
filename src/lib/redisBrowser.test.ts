import { test } from "node:test";
import assert from "node:assert/strict";
import {
  buildScanRequest,
  nextCursor,
  hasMore,
  isMissing,
  ttlLabel,
  buildInspectRequest,
  viewKindLabel,
  isCollection,
  collectionTotal,
  collectionElements,
  formatScalar,
  formatScalarHex,
  formatScalarCli,
  hashFieldAnchor,
  viewNextCursor,
  viewHasMore,
  availableEditActions,
  actionRequiresConfirm,
  makeSetString,
  makeSetField,
  makeDeleteField,
  makeSetListItem,
  makeAppendItem,
  makeRemoveListItem,
  makeAddMember,
  makeRemoveMember,
  makeExpire,
  makePersist,
  makeDelete,
  editResultIsMissing,
  editResultTtl,
  parseCliCommand,
  cliRequiresConfirm,
  REDIS_PAGE_DEFAULT,
  REDIS_PAGE_MAX,
} from "./redisBrowser.ts";
import type {
  RedisScanKey,
  RedisScanPage,
  RedisInspectPage,
  RedisValueView,
  RedisScalar,
  RedisEditResult,
} from "./types.ts";

function scalarText(text: string): RedisScalar {
  return { kind: "text", text };
}

function scalarNil(): RedisScalar {
  return { kind: "nil" };
}

function scalarBinary(byteLength: number, hex: string, truncated: boolean): RedisScalar {
  return { kind: "binary", byteLength, hex, truncated };
}

function scanPage(keys: RedisScanKey[], nextCursor: string | null, done: boolean): RedisScanPage {
  return { keys, nextCursor, done };
}

function inspectPage(
  ttl: number,
  view: RedisValueView,
  nextCursor: string | null,
  done: boolean,
): RedisInspectPage {
  return { ttl, view, nextCursor, done };
}

function viewMissing(): RedisValueView {
  return { kind: "missing" };
}

function viewScalar(value: RedisScalar): RedisValueView {
  return { kind: "scalar", value };
}

function viewHash(entries: unknown[], total: number): RedisValueView {
  return { kind: "hash", entries: entries as any, total };
}

function viewList(items: unknown[], total: number): RedisValueView {
  return { kind: "list", items: items as any, total };
}

function viewSet(members: unknown[], total: number): RedisValueView {
  return { kind: "set", members: members as any, total };
}

function viewZSet(members: unknown[], total: number): RedisValueView {
  return { kind: "zset", members: members as any, total };
}

function viewStream(entries: unknown[], total: number): RedisValueView {
  return { kind: "stream", entries: entries as any, total };
}

function editResult(page: RedisInspectPage, affected: number): RedisEditResult {
  return { affected, page };
}

test("buildScanRequest uses defaults and clamps limit", () => {
  const req = buildScanRequest(null, REDIS_PAGE_DEFAULT, "", "");
  assert.deepEqual(req, {});

  const req2 = buildScanRequest("abc", 250, "user:*", "hash");
  assert.deepEqual(req2, { cursor: "abc", limit: 250, match: "user:*", type: "hash" });

  const req3 = buildScanRequest(null, 0, "", "");
  assert.equal(req3.limit, 1);

  const req4 = buildScanRequest(null, 1000, "", "");
  assert.equal(req4.limit, REDIS_PAGE_MAX);
});

test("nextCursor and hasMore reflect page state", () => {
  const pageDone = scanPage([], null, true);
  assert.equal(nextCursor(pageDone), null);
  assert.equal(hasMore(pageDone), false);

  const pageContinue = scanPage([], "cursor-123", false);
  assert.equal(nextCursor(pageContinue), "cursor-123");
  assert.equal(hasMore(pageContinue), true);
});

test("isMissing detects TTL -2", () => {
  const keyMissing: RedisScanKey = { key: scalarText("k"), type: "string", ttl: -2 };
  const keyNormal: RedisScanKey = { key: scalarText("k"), type: "string", ttl: 100 };
  const keyNoExpiry: RedisScanKey = { key: scalarText("k"), type: "string", ttl: -1 };
  assert.equal(isMissing(keyMissing), true);
  assert.equal(isMissing(keyNormal), false);
  assert.equal(isMissing(keyNoExpiry), false);
});

test("ttlLabel formats seconds, minutes, hours and special values", () => {
  assert.equal(ttlLabel(-1), "no expiry");
  assert.equal(ttlLabel(-2), "expired");
  assert.equal(ttlLabel(30), "30s");
  assert.equal(ttlLabel(90), "1m 30s");
  assert.equal(ttlLabel(3661), "1h 1m");
});

test("buildInspectRequest carries the key and optional cursor/limit", () => {
  const key: RedisScanKey = { key: scalarText("mykey"), type: "string", ttl: 100 };
  const req = buildInspectRequest(key, "cursor-abc", 50);
  assert.deepEqual(req, { key: scalarText("mykey"), cursor: "cursor-abc", limit: 50 });
});

test("viewKindLabel returns human-readable names", () => {
  assert.equal(viewKindLabel(viewMissing()), "missing");
  assert.equal(viewKindLabel(viewScalar(scalarText("x"))), "string");
  assert.equal(viewKindLabel(viewHash([], 0)), "hash");
  assert.equal(viewKindLabel(viewList([], 0)), "list");
  assert.equal(viewKindLabel(viewSet([], 0)), "set");
  assert.equal(viewKindLabel(viewZSet([], 0)), "sorted set");
  assert.equal(viewKindLabel(viewStream([], 0)), "stream");
});

test("isCollection distinguishes collections from scalars", () => {
  assert.equal(isCollection(viewMissing()), false);
  assert.equal(isCollection(viewScalar(scalarText("x"))), false);
  assert.equal(isCollection(viewHash([], 0)), true);
  assert.equal(isCollection(viewList([], 0)), true);
  assert.equal(isCollection(viewSet([], 0)), true);
  assert.equal(isCollection(viewZSet([], 0)), true);
  assert.equal(isCollection(viewStream([], 0)), true);
});

test("collectionTotal and collectionElements expose the right fields", () => {
  const hashView = viewHash([{ field: scalarText("f"), value: scalarText("v") }], 42);
  assert.equal(collectionTotal(hashView), 42);
  assert.equal(collectionElements(hashView).length, 1);

  const listView = viewList([{ index: 0, value: scalarText("a") }], 5);
  assert.equal(collectionTotal(listView), 5);
  assert.equal(collectionElements(listView).length, 1);
});

test("hashFieldAnchor returns the stored value when present and null otherwise", () => {
  const page = inspectPage(
    -1,
    viewHash(
      [
        { field: scalarText("foo"), value: scalarText("old-foo") },
        { field: scalarText("bar"), value: scalarBinary(2, "ff00", false) },
      ],
      2,
    ),
    null,
    true,
  );
  assert.deepEqual(hashFieldAnchor(page, "foo"), scalarText("old-foo"));
  assert.deepEqual(hashFieldAnchor(page, "bar"), scalarBinary(2, "ff00", false));
  assert.equal(hashFieldAnchor(page, "missing"), null);

  const notHash = inspectPage(-1, viewScalar(scalarText("x")), null, true);
  assert.equal(hashFieldAnchor(notHash, "foo"), null);
  assert.equal(hashFieldAnchor(null, "foo"), null);
});

test("formatScalar renders text, nil and binary", () => {
  assert.equal(formatScalar(scalarText("hello")), "hello");
  assert.equal(formatScalar(scalarNil()), "(nil)");
  assert.equal(formatScalar(scalarBinary(3, "ff00fe", false)), "<binary: 3 bytes>");
  assert.equal(formatScalar(scalarBinary(300, "abc", true)), "<binary: 300 bytes> (truncated)");
});

test("formatScalarCli renders for CLI output", () => {
  assert.equal(formatScalarCli(scalarText("hello")), "hello");
  assert.equal(formatScalarCli(scalarNil()), "(nil)");
  assert.equal(formatScalarCli(scalarBinary(3, "ff00fe", false)), "<binary 3 bytes ff00fe>");
  assert.equal(formatScalarCli(scalarBinary(300, "abc", true)), "<binary 300 bytes abc…>");
});

test("formatScalarHex renders hex for binary and empty otherwise", () => {
  assert.equal(formatScalarHex(scalarBinary(3, "ff00fe", false)), "ff00fe");
  assert.equal(formatScalarHex(scalarBinary(300, "abc", true)), "abc…");
  assert.equal(formatScalarHex(scalarText("hello")), "");
  assert.equal(formatScalarHex(scalarNil()), "");
});

test("viewNextCursor and viewHasMore reflect inspect page state", () => {
  const pageDone = inspectPage(-1, viewScalar(scalarText("x")), null, true);
  assert.equal(viewNextCursor(pageDone), null);
  assert.equal(viewHasMore(pageDone), false);

  const pageContinue = inspectPage(-1, viewHash([], 10), "h:5", false);
  assert.equal(viewNextCursor(pageContinue), "h:5");
  assert.equal(viewHasMore(pageContinue), true);
});

test("availableEditActions returns correct actions per type", () => {
  assert.deepEqual(availableEditActions("missing"), ["setString", "delete"]);
  assert.deepEqual(availableEditActions("scalar"), ["setString", "expire", "persist", "delete"]);
  assert.deepEqual(availableEditActions("hash"), ["setField", "deleteField", "expire", "persist", "delete"]);
  assert.deepEqual(availableEditActions("list"), ["setListItem", "appendItem", "removeListItem", "expire", "persist", "delete"]);
  assert.deepEqual(availableEditActions("set"), ["addMember", "removeMember", "expire", "persist", "delete"]);
  assert.deepEqual(availableEditActions("zset"), ["addMember", "removeMember", "expire", "persist", "delete"]);
  assert.deepEqual(availableEditActions("stream"), ["expire", "persist", "delete"]);
});

test("actionRequiresConfirm flags destructive actions", () => {
  assert.equal(actionRequiresConfirm("delete"), true);
  assert.equal(actionRequiresConfirm("expire"), true);
  assert.equal(actionRequiresConfirm("persist"), true);
  assert.equal(actionRequiresConfirm("setString"), false);
  assert.equal(actionRequiresConfirm("setField"), false);
  assert.equal(actionRequiresConfirm("addMember"), false);
});

test("make* functions build correctly tagged edit requests", () => {
  const key = scalarText("mykey");
  const field = scalarText("myfield");
  const anchor = scalarText("old");

  const setString = makeSetString(key, "newvalue", anchor);
  assert.equal(setString.action.action, "setString");
  assert.equal(setString.action.value, "newvalue");
  assert.deepEqual(setString.action.anchor, anchor);

  const setStringNoAnchor = makeSetString(key, "newvalue", null);
  assert.equal((setStringNoAnchor.action as { anchor?: unknown }).anchor, undefined);

  const setField = makeSetField(key, field, "v", anchor);
  assert.equal(setField.action.action, "setField");
  assert.deepEqual(setField.action.field, field);
  assert.equal(setField.action.value, "v");

  const deleteField = makeDeleteField(key, field, anchor);
  assert.equal(deleteField.action.action, "deleteField");
  assert.deepEqual(deleteField.action.anchor, anchor);

  const setListItem = makeSetListItem(key, 5, "v", anchor);
  assert.equal(setListItem.action.action, "setListItem");
  assert.equal(setListItem.action.index, 5);

  const appendItem = makeAppendItem(key, "v");
  assert.equal(appendItem.action.action, "appendItem");
  assert.equal(appendItem.action.value, "v");

  const removeListItem = makeRemoveListItem(key, 5, anchor);
  assert.equal(removeListItem.action.action, "removeListItem");
  assert.equal(removeListItem.action.index, 5);

  const addMemberZSet = makeAddMember(key, field, "1.5");
  assert.equal(addMemberZSet.action.action, "addMember");
  assert.equal(addMemberZSet.action.score, "1.5");

  const addMemberSet = makeAddMember(key, field, null);
  assert.equal(addMemberSet.action.action, "addMember");
  assert.equal(addMemberSet.action.score, undefined);

  const removeMember = makeRemoveMember(key, field, anchor);
  assert.equal(removeMember.action.action, "removeMember");
  assert.deepEqual(removeMember.action.anchor, anchor);

  const removeMemberNoAnchor = makeRemoveMember(key, field, null);
  assert.equal((removeMemberNoAnchor.action as { anchor?: unknown }).anchor, undefined);

  const expire = makeExpire(key, 60);
  assert.equal(expire.action.action, "expire");
  assert.equal(expire.action.seconds, 60);

  const persist = makePersist(key);
  assert.equal(persist.action.action, "persist");

  const del = makeDelete(key);
  assert.equal(del.action.action, "delete");
});

test("editResultIsMissing and editResultTtl read the page", () => {
  const missingPage = inspectPage(-2, viewMissing(), null, true);
  const stringPage = inspectPage(100, viewScalar(scalarText("x")), null, true);
  assert.equal(editResultIsMissing(editResult(missingPage, 1)), true);
  assert.equal(editResultIsMissing(editResult(stringPage, 1)), false);
  assert.equal(editResultTtl(editResult(missingPage, 1)), "expired");
  assert.equal(editResultTtl(editResult(stringPage, 1)), "1m 40s");
});

test("parseCliCommand splits on whitespace and handles quotes and escapes", () => {
  assert.deepEqual(parseCliCommand("SET key value"), ["SET", "key", "value"]);
  assert.deepEqual(parseCliCommand("  GET   key  "), ["GET", "key"]);
  assert.deepEqual(parseCliCommand("PING"), ["PING"]);

  assert.deepEqual(parseCliCommand('SET key "hello world"'), ["SET", "key", "hello world"]);
  assert.deepEqual(parseCliCommand('SET key "a\\"b"'), ["SET", "key", 'a"b']);
  assert.deepEqual(parseCliCommand('SET key "a\\\\b"'), ["SET", "key", "a\\b"]);

  assert.deepEqual(parseCliCommand("SET key 'hello world'"), ["SET", "key", "hello world"]);
  assert.deepEqual(parseCliCommand("SET key 'a\\'b'"), ["SET", "key", "a'b"]);

  assert.deepEqual(parseCliCommand("SET key 'a\\nb'"), ["SET", "key", "a\\nb"]);

  assert.deepEqual(parseCliCommand("SET my\\ key value"), ["SET", "my key", "value"]);
  assert.deepEqual(parseCliCommand('GET a\\"b'), ["GET", 'a"b']);

  assert.deepEqual(parseCliCommand('SET key ""'), ["SET", "key", ""]);
});

test("parseCliCommand rejects empty lines and malformed input", () => {
  for (const line of ["", "   ", "\t\n"]) {
    assert.equal(parseCliCommand(line).length, 0, `${JSON.stringify(line)} should be empty`);
  }
  for (const line of ['SET key "oops', "SET key 'oops", "SET key oops\\"]) {
    assert.throws(() => parseCliCommand(line), /Redis command/);
  }
});

test("cliRequiresConfirm only for FLUSHALL and FLUSHDB", () => {
  assert.equal(cliRequiresConfirm(["FLUSHALL"]), true);
  assert.equal(cliRequiresConfirm(["FLUSHDB"]), true);
  assert.equal(cliRequiresConfirm(["flushall"]), true);
  assert.equal(cliRequiresConfirm(["FLUSHALL", "ASYNC"]), true);
  assert.equal(cliRequiresConfirm(["SET", "k", "v"]), false);
  assert.equal(cliRequiresConfirm(["GET", "k"]), false);
  assert.equal(cliRequiresConfirm([]), false);
});