/**
 * The order the completion popup shows its offers in: what matches what is
 * typed best, first.
 *
 * The box only has a few rows, so the order *is* the feature — a name the user
 * half-remembers has to be reachable without reading the whole list. Three
 * ranks, best first: the label starts with what is typed; it starts a word of
 * the label (`settings` inside `user_settings`, `id` after the dot of
 * `orders.id`); or it merely contains it. Inside one rank the shorter label
 * wins, then the alphabet, which keeps the familiar shortest-first order of a
 * list where every offer ties.
 *
 * A match that is not a prefix has to be at least `MIN_NON_PREFIX` characters
 * long: two letters matching anywhere in a name is noise, not a hint.
 *
 * With nothing typed there is no match to rank by, so `starters` — the common
 * ways a statement begins — come first, in the order the language lists them,
 * and everything else follows the ordinary ranks. A starter is only boosted by
 * the empty prefix: type a letter and match quality alone decides.
 *
 * The filter lives here too, next to the order it feeds: an offer that matches
 * nothing is dropped rather than trusted to the bottom, and so is the label
 * typed in full — a box with one entry that changes nothing when accepted is a
 * box nobody reads. `matchesTyped` is that filter on its own, for a list that
 * has to keep an order of its own while still dropping what does not match:
 * the SQL selection list, alphabetical columns first.
 */
import type { Completion } from "./editorLanguage.ts";

/** How short a typed string may be and still match a label anywhere, not only at its start. */
const MIN_NON_PREFIX = 3;

/** The rank of an offer that does not match what is typed at all. */
const NO_MATCH = 3;

function startsWord(label: string, typed: string): boolean {
  for (let index = 1; index + typed.length <= label.length; index += 1) {
    if (!label.startsWith(typed, index)) continue;
    if (!/[\p{L}\p{N}]/u.test(label[index - 1])) return true;
  }
  return false;
}

function tierOf(label: string, typed: string): number {
  if (label.startsWith(typed)) return 0;
  if (typed.length < MIN_NON_PREFIX) return NO_MATCH;
  if (startsWord(label, typed)) return 1;
  if (label.includes(typed)) return 2;
  return NO_MATCH;
}

interface Ranked {
  offer: Completion;
  label: string;
  starter: number;
  tier: number;
}

function compare(left: Ranked, right: Ranked): number {
  if (left.starter !== right.starter) return left.starter - right.starter;
  if (left.tier !== right.tier) return left.tier - right.tier;
  if (left.offer.label.length !== right.offer.label.length) {
    return left.offer.label.length - right.offer.label.length;
  }
  return left.offer.label.localeCompare(right.offer.label);
}

/**
 * Whether `label` is worth showing for what is typed: the same match rule
 * `rankCompletions` filters with, for a list whose own order must stand —
 * an offer that matches nothing never shows, and neither does the label
 * already typed in full.
 */
export function matchesTyped(label: string, typed: string): boolean {
  const lower = label.toLowerCase();
  const want = typed.toLowerCase();
  return tierOf(lower, want) !== NO_MATCH && lower !== want;
}

/**
 * The offers of `offers` that match `prefix`, best match first, in a new array.
 *
 * `starters` lead only while `prefix` is empty; see the module doc for the
 * ranks and the tie-breaks.
 */
export function rankCompletions(
  offers: readonly Completion[],
  prefix: string,
  starters: readonly string[],
): Completion[] {
  const typed = prefix.toLowerCase();
  const ranks = new Map(starters.map((label, index) => [label.toLowerCase(), index]));
  const useStarters = typed === "";
  return offers
    .map((offer) => {
      const label = offer.label.toLowerCase();
      return {
        offer,
        label,
        tier: tierOf(label, typed),
        starter: useStarters ? (ranks.get(label) ?? Infinity) : Infinity,
      };
    })
    .filter((ranked) => matchesTyped(ranked.label, typed))
    .sort(compare)
    .map((ranked) => ranked.offer);
}
