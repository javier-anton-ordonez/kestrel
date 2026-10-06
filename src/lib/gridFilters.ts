// Filter domain for the data grid — pure, so `node --test` checks it without a
// webview.
//
// This module holds the classification of a column type into a family and the
// operators each family accepts. It is a *mirror* of Rust, not a second source
// of truth: `gridFilters.test.ts` reads `src-tauri/src/db/type_family.rs` and
// `src-tauri/src/db/connector.rs` from disk and fails the suite the day either
// side drifts.
import {
  FILTER_OPERATORS,
  type ColumnFilter,
  type FilterOperator,
} from "./types.ts";

/** Mirrors `MAX_TABLE_FILTERS` in `connector.rs`; the UI stops adding there. */
export const MAX_TABLE_FILTERS = 5;

/** Mirrors `MAX_TABLE_FILTER_CHARS` in `connector.rs`. */
export const MAX_TABLE_FILTER_CHARS = 1_024;

/** The families of `ColumnFamily` in `type_family.rs`. */
export type ColumnFamily = "Integer" | "Real" | "Date" | "Text";

/** The family names, in the order the Rust enum declares them. */
export const COLUMN_FAMILIES: ColumnFamily[] = ["Integer", "Real", "Date", "Text"];

/** Base type names that store a whole number, copied from `type_family.rs`. */
export const INTEGER_TYPES: string[] = [
  "bigint",
  "bigserial",
  "int",
  "int1",
  "int2",
  "int3",
  "int4",
  "int8",
  "integer",
  "mediumint",
  "serial",
  "serial2",
  "serial4",
  "serial8",
  "smallint",
  "smallserial",
  "tinyint",
  "year",
];

/** Base type names that store a fraction. */
export const REAL_TYPES: string[] = [
  "dec",
  "decimal",
  "double",
  "fixed",
  "float",
  "float4",
  "float8",
  "numeric",
  "real",
];

/** Base type names that store a date and/or a clock time. */
export const DATE_TYPES: string[] = ["date", "datetime", "timestamp", "timestamptz", "time"];

const TEXT_OPERATORS: FilterOperator[] = ["eq", "notEq", "contains", "startsWith"];
const ORDERED_OPERATORS: FilterOperator[] = ["eq", "notEq", "gt", "gte", "lt", "lte"];
const NULL_OPERATORS: FilterOperator[] = ["isNull", "isNotNull"];

/** The filter being composed: a column, an operator and a raw value. */
export interface FilterDraft {
  column: string;
  operator: FilterOperator;
  value: string;
}

/**
 * The declared type without its modifier: `int(11) unsigned` is `int`.
 *
 * Mirrors `base_type_name` in `type_family.rs`: cut at the first `(` and at the
 * first whitespace, so a whole-word match cannot read `POINT` as an int.
 */
export function baseTypeName(dataType: string): string {
  const lowered = dataType.trim().toLowerCase();
  const head = lowered.split("(", 1)[0];
  return head.trim().split(/\s+/, 1)[0] ?? "";
}

/** The family a declared type belongs to, mirroring `column_family` in Rust. */
export function columnFamily(dataType: string): ColumnFamily {
  const base = baseTypeName(dataType);
  if (INTEGER_TYPES.includes(base)) return "Integer";
  if (REAL_TYPES.includes(base)) return "Real";
  if (DATE_TYPES.includes(base)) return "Date";
  return "Text";
}

/**
 * The operators offered for a column of this declared type, in the order the
 * picker lists them. An unknown type is text, the safe reading the backend uses
 * too, so a column is never left without a single operator.
 */
export function filterOperators(dataType: string): FilterOperator[] {
  const ordered = columnFamily(dataType) === "Text" ? TEXT_OPERATORS : ORDERED_OPERATORS;
  return [...ordered, ...NULL_OPERATORS];
}

/** The operator a freshly pointed column starts on: text keeps `contains`. */
export function defaultOperator(dataType: string): FilterOperator {
  return columnFamily(dataType) === "Text" ? "contains" : "eq";
}

/** Whether an operator compares a value (`isNull`/`isNotNull` compare none). */
export function operatorTakesValue(operator: FilterOperator): boolean {
  return operator !== "isNull" && operator !== "isNotNull";
}

/** A short human label for an operator, for the picker and the chips. */
export function operatorLabel(operator: FilterOperator): string {
  switch (operator) {
    case "eq":
      return "=";
    case "notEq":
      return "≠";
    case "contains":
      return "contains";
    case "startsWith":
      return "starts with";
    case "gt":
      return ">";
    case "gte":
      return "≥";
    case "lt":
      return "<";
    case "lte":
      return "≤";
    case "isNull":
      return "is null";
    case "isNotNull":
      return "is not null";
  }
}

/** The one-line spelling of a chip: `column operator value`. */
export function filterSummary(filter: ColumnFilter): string {
  const operator = operatorLabel(filter.operator);
  return operatorTakesValue(filter.operator)
    ? `${filter.column} ${operator} ${filter.value ?? ""}`.trimEnd()
    : `${filter.column} ${operator}`;
}

/** Keep only the filters an operator list still allows, if any were dropped. */
export function reconcileFilterDraft(
  draft: FilterDraft,
  dataType: string,
): FilterDraft {
  if (filterOperators(dataType).includes(draft.operator)) return draft;
  return { ...draft, operator: defaultOperator(dataType) };
}

/**
 * The filter a draft describes, or `null` when it describes none.
 *
 * A value-taking operator with a blank value is "no filter", not an empty
 * comparison: the value is trimmed (what the backend compares) and a value
 * longer than the limit is refused before it is sent, though the backend keeps
 * the final say. A null operator ignores the value entirely.
 */
export function makeFilter(
  column: string,
  operator: FilterOperator,
  value: string,
): ColumnFilter | null {
  if (column === "") return null;
  if (!operatorTakesValue(operator)) return { column, operator };
  const trimmed = value.trim();
  if (trimmed === "" || charCount(trimmed) > MAX_TABLE_FILTER_CHARS) return null;
  return { column, operator, value: trimmed };
}

/** Whether two filters name the same condition: the same column and operator. */
function sameIdentity(left: ColumnFilter, right: ColumnFilter): boolean {
  return left.column === right.column && left.operator === right.operator;
}

/**
 * Put one filter in the list, replacing the filter that shares its
 * `(column, operator)` identity and keeping the list in its canonical order. Two
 * filters on one column with different operators are two conditions (a range), so
 * they coexist. A new identity at the limit leaves the list untouched — the UI
 * must not offer the add that this refuses.
 */
export function addFilter(
  filters: ColumnFilter[],
  filter: ColumnFilter,
): ColumnFilter[] {
  const existing = filters.some((candidate) => sameIdentity(candidate, filter));
  if (!existing && filters.length >= MAX_TABLE_FILTERS) return filters;
  const next = sortFilters([
    ...filters.filter((candidate) => !sameIdentity(candidate, filter)),
    filter,
  ]);
  return filtersEqual(next, filters) ? filters : next;
}

/**
 * Drop the filter with this `(column, operator)` identity; a list without it is
 * left as is. Other filters on the same column are other conditions and stay.
 */
export function removeFilterMatching(
  filters: ColumnFilter[],
  column: string,
  operator: FilterOperator,
): ColumnFilter[] {
  const kept = filters.filter(
    (candidate) => candidate.column !== column || candidate.operator !== operator,
  );
  return kept.length === filters.length ? filters : kept;
}

/** Drop the filter at one chip position. */
export function removeFilterAt(
  filters: ColumnFilter[],
  index: number,
): ColumnFilter[] {
  if (index < 0 || index >= filters.length) return filters;
  return [...filters.slice(0, index), ...filters.slice(index + 1)];
}

/**
 * The canonical order: by column and, within a column, by the operator's index
 * in {@link FILTER_OPERATORS}, so insertion order cannot change the list. The
 * pair is a filter's identity, so the order is total: no two entries compare
 * equal unless they are the same condition.
 */
export function sortFilters(filters: ColumnFilter[]): ColumnFilter[] {
  return [...filters].sort((left, right) => {
    const byColumn = left.column.localeCompare(right.column);
    if (byColumn !== 0) return byColumn;
    return (
      FILTER_OPERATORS.indexOf(left.operator) - FILTER_OPERATORS.indexOf(right.operator)
    );
  });
}

/** Whether two filter lists ask the backend for the same conditions. */
export function filtersEqual(
  left: ColumnFilter[],
  right: ColumnFilter[],
): boolean {
  if (left.length !== right.length) return false;
  return left.every((filter, index) => {
    const other = right[index];
    return (
      other !== undefined &&
      filter.column === other.column &&
      filter.operator === other.operator &&
      (filter.value ?? null) === (other.value ?? null)
    );
  });
}

/** Drop filters whose column the loaded page does not have. */
export function reconcileFilters(
  filters: ColumnFilter[],
  columns: string[],
): ColumnFilter[] {
  const kept = filters.filter((filter) => columns.includes(filter.column));
  return kept.length === filters.length ? filters : kept;
}

/**
 * Whether the list is at the maximum a new filter identity would exceed. This
 * counts filters, not columns: five conditions on one column are as valid as
 * five on five.
 */
export function filterLimitReached(filters: ColumnFilter[]): boolean {
  return filters.length >= MAX_TABLE_FILTERS;
}

/** Unicode scalar values, the unit the backend counts (`chars().count()`). */
export function charCount(value: string): number {
  return [...value].length;
}

export { FILTER_OPERATORS };