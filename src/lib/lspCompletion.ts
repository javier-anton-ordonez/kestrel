/**
 * What the server offers, in the shape the popup already speaks.
 *
 * `completionAt` answers in `Completion`s and the server answers in
 * `CompletionItem`s, the protocol's own shape, which the editor has no reason
 * to learn. This is the seam: the raw `result` of a `textDocument/completion`
 * response becomes the editor's list, and the three sources that can fill that
 * list — what the server knows about this document, what the language knows in
 * general, and the static names kept as a floor — are fused into one, in that
 * order of authority.
 *
 * The vocabulary is the editor's, so the translation is lossy on purpose: a
 * kind the popup cannot tell apart collapses into the closest one it has, and
 * an item nobody classified is offered rather than dropped.
 *
 * Whether the three sources that can fill the list — what the server knows
 * about this document, what Kestrel knows about the connection, and the static
 * names kept as a floor — are fused at all is `popupOffers`' decision: the
 * server speaks alone while it is alive, and the other two are the fallback.
 */
import type { Completion } from "./editorLanguage.ts";

/**
 * The LSP `CompletionItemKind` numbers the popup paints as members.
 *
 * `Field`, `Variable`, `Property`, `EnumMember`, `Constant`, `Struct` and
 * `Event` are all a name hanging off something else, which is the one thing the
 * popup's `member` says.
 */
const MEMBER_KINDS = new Set([5, 6, 10, 20, 21, 22, 23]);

/**
 * The editor's kind for an LSP `CompletionItemKind`.
 *
 * Only two outcomes are worth naming: `Keyword` (14) is a keyword, and the
 * member kinds above are members. `Method` / `Function` / `Constructor`
 * (2, 3, 4) and `Class` / `Module` / `Enum` (7, 9, 13) fall in with everything
 * else the popup cannot tell apart: a helper. An absent or unknown kind is a
 * helper too, which is the safe colour for an item the server did not classify.
 */
function editorKind(kind: unknown): Completion["kind"] {
  if (kind === 14) return "keyword";
  if (typeof kind === "number" && MEMBER_KINDS.has(kind)) return "member";
  return "helper";
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function itemsOf(result: unknown): unknown[] {
  if (Array.isArray(result)) return result;
  if (isRecord(result) && Array.isArray(result.items)) return result.items;
  return [];
}

function completionOf(item: unknown): Completion | null {
  if (!isRecord(item)) return null;
  const { label, kind, detail } = item;
  if (typeof label !== "string" || label === "") return null;
  const completion: Completion = { label, kind: editorKind(kind) };
  if (typeof detail === "string") completion.detail = detail;
  return completion;
}

/**
 * The server's `result` as the popup's own completions.
 *
 * `result` is whatever came over the wire, so it is read defensively: a plain
 * array of items and a `CompletionList` are both LSP, and anything else offers
 * nothing. An item without a label offers nothing either — the label is what
 * gets inserted, so an item without one has nothing to insert.
 */
export function serverCompletions(result: unknown): Completion[] {
  const completions: Completion[] = [];
  for (const item of itemsOf(result)) {
    const completion = completionOf(item);
    if (completion !== null) completions.push(completion);
  }
  return completions;
}

/**
 * One list out of three sources, in the order they deserve: the server's, the
 * language's own and the static floor.
 *
 * The first label wins, and that is why the server goes first — what it knows
 * about the open document is more than what the language knows in general.
 * Labels are compared without case, so the server's `SELECT` keeps the floor's
 * `select` out: the popup would otherwise show the same name twice. `max` caps
 * the list, and a cap of zero or less means nothing to show.
 */
export function mergeCompletions(
  server: Completion[],
  own: Completion[],
  floor: Completion[],
  max: number,
): Completion[] {
  if (max <= 0) return [];
  const merged: Completion[] = [];
  const labels = new Set<string>();
  for (const source of [server, own, floor]) {
    for (const completion of source) {
      const label = completion.label.toLowerCase();
      if (labels.has(label)) continue;
      labels.add(label);
      merged.push(completion);
      if (merged.length >= max) return merged;
    }
  }
  return merged;
}

/**
 * The box's list out of the status the backend reports and the sources it
 * carries: the popup is a thin layer over the language server (the nvim model).
 *
 * While the server is alive and answered with items, its list *is* the offer —
 * in its order, capped by the box, with neither Kestrel's own source nor the
 * language floor mixed in — because a server that is connected to the database
 * knows better than either. The moment it is not alive, or its own database
 * connection leaves it answering nothing, the two sources that were the whole
 * list before it existed take over: that is the fallback, not an error.
 */
export function popupOffers(
  sources: { alive: boolean; server: Completion[]; own: Completion[] },
  floor: Completion[],
  max: number,
): Completion[] {
  if (sources.alive && sources.server.length > 0) {
    return mergeCompletions(sources.server, [], [], max);
  }
  return mergeCompletions([], sources.own, floor, max);
}
