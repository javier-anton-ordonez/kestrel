// Tests for the filter domain, plus the guard that keeps its mirror of Rust
// honest: the type families and operator spellings below are read out of
// `src-tauri/src/db/type_family.rs` and `connector.rs` at test time, so the
// suite fails the day either side drifts instead of the two quietly disagreeing.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import {
  COLUMN_FAMILIES,
  DATE_TYPES,
  FILTER_OPERATORS,
  INTEGER_TYPES,
  MAX_TABLE_FILTER_CHARS,
  MAX_TABLE_FILTERS,
  REAL_TYPES,
  addFilter,
  baseTypeName,
  charCount,
  columnFamily,
  defaultOperator,
  filterLimitReached,
  filterOperators,
  filtersEqual,
  makeFilter,
  operatorTakesValue,
  removeFilterMatching,
  sortFilters,
} from "./gridFilters.ts";
import type { ColumnFilter } from "./types.ts";

const TYPE_FAMILY = readFileSync(
  new URL("../../src-tauri/src/db/type_family.rs", import.meta.url),
  "utf8",
);
const CONNECTOR = readFileSync(
  new URL("../../src-tauri/src/db/connector.rs", import.meta.url),
  "utf8",
);

function rustStringArray(source: string, name: string): string[] {
  const match = new RegExp(`${name}: &\\[&str\\] = &\\[([\\s\\S]*?)\\]`).exec(source);
  assert.ok(match, `${name} not found in the Rust source`);
  return [...match[1].matchAll(/"([^"]*)"/g)].map((entry) => entry[1]);
}

function rustEnumVariants(source: string, name: string): string[] {
  const match = new RegExp(`enum ${name}\\s*\\{([^}]*)\\}`).exec(source);
  assert.ok(match, `${name} enum not found in the Rust source`);
  return match[1]
    .split(",")
    .map((variant) => variant.trim())
    .filter((variant) => variant.length > 0);
}

function rustUsizeConst(source: string, name: string): number {
  const match = new RegExp(`${name}: usize = ([0-9_]+)`).exec(source);
  assert.ok(match, `${name} not found in the Rust source`);
  return Number(match[1].replace(/_/g, ""));
}

function rustMatchSet(source: string, fnName: string): string[] {
  const start = source.indexOf(`fn ${fnName}(`);
  assert.ok(start >= 0, `${fnName} not found in the Rust source`);
  const body = source.slice(start, source.indexOf("\n    }", start));
  const match = /matches!\(self,\s*([^)]*)\)/.exec(body);
  assert.ok(match, `matches! not found in ${fnName}`);
  return [...match[1].matchAll(/Self::(\w+)/g)].map((entry) => entry[1]);
}

function rustOperatorNames(source: string): Map<string, string> {
  const start = source.indexOf("fn name(self)");
  assert.ok(start >= 0, "FilterOperator::name not found");
  const body = source.slice(start, source.indexOf("\n    }", start));
  return new Map(
    [...body.matchAll(/Self::(\w+) => "(\w+)"/g)].map((entry) => [entry[1], entry[2]]),
  );
}

const camel = (variant: string) => variant[0].toLowerCase() + variant.slice(1);

const VARIANTS = rustEnumVariants(CONNECTOR, "FilterOperator");
const VARIANT_OF = new Map(VARIANTS.map((variant) => [camel(variant), variant]));

test("the type families and their base names mirror type_family.rs", () => {
  assert.deepEqual(INTEGER_TYPES, rustStringArray(TYPE_FAMILY, "INTEGER_TYPES"));
  assert.deepEqual(REAL_TYPES, rustStringArray(TYPE_FAMILY, "REAL_TYPES"));
  assert.deepEqual(DATE_TYPES, rustStringArray(TYPE_FAMILY, "DATE_TYPES"));
  assert.deepEqual(COLUMN_FAMILIES, rustEnumVariants(TYPE_FAMILY, "ColumnFamily"));
});

test("the operator list mirrors the IPC spellings of FilterOperator", () => {
  const names = rustOperatorNames(CONNECTOR);
  assert.deepEqual([...FILTER_OPERATORS], VARIANTS.map((variant) => names.get(variant)));
});

test("each family offers exactly the operators Rust allows", () => {
  const isOrdering = new Set(rustMatchSet(CONNECTOR, "is_ordering"));
  const isLike = new Set(rustMatchSet(CONNECTOR, "is_like"));
  const takesValue = new Set(rustMatchSet(CONNECTOR, "takes_value"));
  const variantOf = (operator: string) => VARIANT_OF.get(operator) ?? "";

  const rustText = FILTER_OPERATORS.filter((operator) => !isOrdering.has(variantOf(operator)));
  const rustOrdered = FILTER_OPERATORS.filter((operator) => !isLike.has(variantOf(operator)));

  assert.deepEqual(filterOperators("TEXT"), rustText);
  assert.deepEqual(filterOperators("INT"), rustOrdered);
  assert.deepEqual(filterOperators("DECIMAL(10,2)"), rustOrdered);
  assert.deepEqual(filterOperators("DATETIME"), rustOrdered);

  for (const operator of FILTER_OPERATORS) {
    assert.equal(
      operatorTakesValue(operator),
      !takesValue.has(variantOf(operator)),
      `${operator} takes-value drift`,
    );
  }
});

test("the filter limits mirror connector.rs", () => {
  assert.equal(MAX_TABLE_FILTERS, rustUsizeConst(CONNECTOR, "MAX_TABLE_FILTERS"));
  assert.equal(MAX_TABLE_FILTER_CHARS, rustUsizeConst(CONNECTOR, "MAX_TABLE_FILTER_CHARS"));
});

test("a declared type is classified by its base name, never as a substring", () => {
  assert.equal(baseTypeName("INT(11) UNSIGNED"), "int");
  assert.equal(baseTypeName("double precision"), "double");
  assert.equal(baseTypeName("  yeaR  "), "year");

  assert.equal(columnFamily("int(11) unsigned"), "Integer");
  assert.equal(columnFamily("YEAR"), "Integer", "a YEAR holds 2024, not a date string");
  assert.equal(columnFamily("DECIMAL(10,2)"), "Real");
  assert.equal(columnFamily("timestamptz"), "Date");
  assert.equal(columnFamily("POINT"), "Text", "a spatial column is not an integer");
  assert.equal(columnFamily("unsigned big int"), "Text");
  assert.equal(columnFamily(""), "Text");
});

test("an unknown type is text, so a column is never left without an operator", () => {
  for (const dataType of ["", "geometry", "uuid", "jsonb"]) {
    assert.equal(columnFamily(dataType), "Text");
    assert.ok(filterOperators(dataType).length > 0);
  }
  assert.deepEqual(filterOperators("text"), filterOperators("varchar(255)"));
  assert.equal(defaultOperator("text"), "contains");
  assert.equal(defaultOperator("int"), "eq");
});

test("makeFilter trims the value, drops a blank one and refuses an oversized one", () => {
  assert.equal(makeFilter("", "eq", "x"), null, "no column is no filter");
  assert.deepEqual(makeFilter("name", "contains", "  on  "), {
    column: "name",
    operator: "contains",
    value: "on",
  });
  assert.equal(makeFilter("name", "contains", "   "), null);
  assert.deepEqual(makeFilter("id", "isNull", "ignored"), { column: "id", operator: "isNull" });

  assert.deepEqual(makeFilter("name", "eq", "x".repeat(MAX_TABLE_FILTER_CHARS)), {
    column: "name",
    operator: "eq",
    value: "x".repeat(MAX_TABLE_FILTER_CHARS),
  });
  assert.equal(makeFilter("name", "eq", "x".repeat(MAX_TABLE_FILTER_CHARS + 1)), null);
  assert.equal(charCount("ñ😀"), 2, "the backend counts Unicode scalar values");
});

test("the chip list is kept in one canonical order and compared by condition", () => {
  const name: ColumnFilter = { column: "name", operator: "contains", value: "on" };
  const id: ColumnFilter = { column: "id", operator: "eq" };
  assert.deepEqual(sortFilters([name, id]), [id, name]);
  assert.equal(filtersEqual([id, name], sortFilters([name, id])), true);
  assert.equal(filtersEqual([id], [name]), false);
  assert.equal(filtersEqual([{ column: "id", operator: "isNull" }], [{ column: "id", operator: "isNotNull" }]), false);
});

test("a column's operators sort by their canonical index, not alphabetically", () => {
  const gt: ColumnFilter = { column: "id", operator: "gt", value: "3" };
  const lt: ColumnFilter = { column: "id", operator: "lt", value: "10" };
  const eq: ColumnFilter = { column: "id", operator: "eq", value: "4" };
  const isNull: ColumnFilter = { column: "id", operator: "isNull" };
  assert.deepEqual(sortFilters([isNull, lt, eq, gt]), [eq, gt, lt, isNull]);

  const left = sortFilters([gt, lt, eq, isNull]);
  const right = sortFilters([isNull, eq, lt, gt]);
  assert.deepEqual(left, right, "insertion order cannot change the list");
});

test("two filters on one column with different operators coexist as a range", () => {
  const range = addFilter(addFilter([], { column: "id", operator: "gt", value: "3" }), {
    column: "id",
    operator: "lt",
    value: "10",
  });
  assert.deepEqual(range, [
    { column: "id", operator: "gt", value: "3" },
    { column: "id", operator: "lt", value: "10" },
  ]);
});

test("the same column and operator replaces its chip, value included", () => {
  const first = addFilter([], { column: "name", operator: "contains", value: "on" });
  const replaced = addFilter(first, { column: "name", operator: "contains", value: "off" });
  assert.deepEqual(replaced, [{ column: "name", operator: "contains", value: "off" }]);
  assert.equal(
    addFilter(replaced, { column: "name", operator: "contains", value: "off" }),
    replaced,
    "a commit that changes nothing keeps the list reference",
  );
});

test("the maximum counts filters, not columns", () => {
  const operators: ColumnFilter["operator"][] = ["eq", "notEq", "gt", "gte", "lt"];
  let filters: ColumnFilter[] = [];
  for (const operator of operators) filters = addFilter(filters, { column: "id", operator, value: "1" });
  assert.equal(filters.length, MAX_TABLE_FILTERS);
  assert.equal(filterLimitReached(filters), true);

  const refused = addFilter(filters, { column: "id", operator: "lte", value: "1" });
  assert.equal(refused, filters, "a sixth condition is refused even on a used column");
  const refusedColumn = addFilter(filters, { column: "other", operator: "eq", value: "1" });
  assert.equal(refusedColumn, filters, "and a sixth on a fresh column too");

  const replaced = addFilter(filters, { column: "id", operator: "eq", value: "2" });
  assert.equal(replaced.length, MAX_TABLE_FILTERS, "replacing one identity is always offered");
  assert.equal(filterLimitReached(replaced), true);
});

test("removing by identity drops only that condition, not the column's others", () => {
  const filters: ColumnFilter[] = [
    { column: "id", operator: "gt", value: "3" },
    { column: "id", operator: "lt", value: "10" },
    { column: "name", operator: "contains", value: "on" },
  ];
  assert.deepEqual(removeFilterMatching(filters, "id", "gt"), [
    { column: "id", operator: "lt", value: "10" },
    { column: "name", operator: "contains", value: "on" },
  ]);
  assert.equal(
    removeFilterMatching(filters, "id", "eq"),
    filters,
    "an identity the list does not have is a no-op",
  );
});

test("the limit is reached at the backend maximum, not before", () => {
  const filters: ColumnFilter[] = Array.from({ length: MAX_TABLE_FILTERS }, (_, index) => ({
    column: `c${index}`,
    operator: "eq",
    value: "1",
  }));
  assert.equal(filterLimitReached(filters.slice(0, -1)), false);
  assert.equal(filterLimitReached(filters), true);
});